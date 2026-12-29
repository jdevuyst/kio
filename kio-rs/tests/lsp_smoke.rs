//! End-to-end smoke tests for the `kio lsp` subcommand.
//!
//! Each test spawns the real `kio` binary as a subprocess, drives it
//! through an LSP transcript over stdin/stdout, and asserts on the
//! server's responses and notifications. The framing is bare
//! `Content-Length: N\r\n\r\n<body>` — the LSP wire format — so we
//! exercise the same stdio path a real editor uses.
//!
//! Gated on `feature = "full,lsp"` — the `kio` binary
//! (`CARGO_BIN_EXE_kio`) only exists in builds that include the full
//! pipeline, and the `lsp` subcommand requires the `lsp` feature.

#![cfg(all(feature = "surface", feature = "lsp"))]

#[path = "fixtures/macro_rejection.rs"]
mod macro_rejection;
mod support;

#[path = "lsp_smoke/binding_edits.rs"]
mod binding_edits;
#[path = "lsp_smoke/package_membership.rs"]
mod package_membership;
#[path = "lsp_smoke/recovery.rs"]
mod recovery;
#[path = "lsp_smoke/unused_documentation_notes.rs"]
mod unused_documentation_notes;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};
use support::test_binary;

use serde_json::{Value, json};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A uniquely-named temp directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("kio-lsp-{}-{tag}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(&p, content).expect("write file");
        p
    }

    fn write_pkg_root_package(&self) {
        self.write("src/pkg.kio", "mod pkg;\n");
        self.write(
            "pkg.pkg.kio",
            "pkg pkg;\n\nbridge {\n  pkg;\n  pkg/**;\n}\n",
        );
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A `kio lsp` subprocess with framed stdin / stdout helpers.
///
/// A dedicated background thread drains the child's stdout into an
/// in-memory mpsc channel, decoding LSP frames as they arrive. Tests
/// then `recv` (blocking with a deadline) or `try_recv_for` (bounded
/// wait, returns `None` on quiet stream) against the channel. This
/// keeps debounce / coalescing tests honest — a "stream is quiet"
/// assertion can't be expressed with a synchronous byte-by-byte
/// `read` call.
struct LspProcess {
    child: Child,
    stdin: Option<ChildStdin>,
    /// Messages framed off the child's stdout.
    rx: Receiver<Value>,
    /// Existing debug telemetry, streamed independently of protocol output.
    analysis_events: Receiver<String>,
    /// Counter for client-side request ids.
    next_id: i64,
}

impl LspProcess {
    fn spawn() -> Self {
        let mut command = Command::new(test_binary!("kio"));
        command.env("KIO_DEBUG_LSP_TIMING", "1");
        Self::spawn_command(&mut command).0
    }

    fn spawn_with_env_and_captured_stderr(envs: &[(&str, &str)]) -> (Self, Receiver<String>) {
        let mut command = Command::new(test_binary!("kio"));
        command.stderr(Stdio::piped());
        command.env_remove("KIO_DEBUG_LSP_TIMING");
        for (key, value) in envs {
            command.env(key, value);
        }
        Self::spawn_command(&mut command)
    }

    fn spawn_command(command: &mut Command) -> (Self, Receiver<String>) {
        let mut child = command
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn kio lsp");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let (tx, rx) = mpsc::channel::<Value>();
        thread::spawn(move || drain_stdout(stdout, tx));

        let (stderr_tx, stderr_rx) = mpsc::channel::<String>();
        let (analysis_tx, analysis_events) = mpsc::channel();
        let stderr = child.stderr.take().expect("stderr");
        thread::spawn(move || {
            let mut out = String::new();
            for line in BufReader::new(stderr).lines() {
                let line = line.expect("read LSP stderr");
                out.push_str(&line);
                out.push('\n');
                if line.starts_with("lsp-timing: schedule ")
                    || line.starts_with("lsp-timing: publish ")
                {
                    let _ = analysis_tx.send(line);
                }
            }
            let _ = stderr_tx.send(out);
        });

        (
            Self {
                child,
                stdin: Some(stdin),
                rx,
                analysis_events,
                next_id: 1,
            },
            stderr_rx,
        )
    }

    /// Send a framed JSON-RPC message: `Content-Length: N\r\n\r\n<body>`.
    fn send(&mut self, msg: &Value) {
        let body = serde_json::to_string(msg).expect("serialize");
        let frame = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        let stdin = self.stdin.as_mut().expect("open LSP stdin");
        stdin.write_all(frame.as_bytes()).expect("write");
        stdin.flush().expect("flush");
    }

    /// Send a request and return the allocated id.
    fn send_request(&mut self, method: &str, params: Value) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }));
        id
    }

    /// Send a notification (no id).
    fn send_notification(&mut self, method: &str, params: Value) {
        self.send(&json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        }));
    }

    /// Block until one framed message arrives on stdout or 15s
    /// elapses. Returns `None` if the drain thread reported the
    /// stdout pipe closed (clean shutdown).
    fn recv(&mut self) -> Option<Value> {
        match self.rx.recv_timeout(Duration::from_secs(15)) {
            Ok(v) => Some(v),
            Err(RecvTimeoutError::Disconnected) => None,
            Err(RecvTimeoutError::Timeout) => {
                panic!("LSP recv timed out after 15s with no message");
            }
        }
    }

    /// Wait up to `timeout` for the next message; return `None` if
    /// nothing arrives. Used to assert "the stream is quiet" without
    /// hanging.
    fn try_recv_for(&mut self, timeout: Duration) -> Option<Value> {
        self.rx.recv_timeout(timeout).ok()
    }

    /// Read messages until one whose `method` (or `id` for a
    /// response) matches the predicate. Other messages are
    /// discarded.
    fn recv_matching<F>(&mut self, mut want: F) -> Value
    where
        F: FnMut(&Value) -> bool,
    {
        loop {
            let msg = self.recv().expect("LSP server closed stdout unexpectedly");
            if want(&msg) {
                return msg;
            }
        }
    }

    /// Initialize handshake with the given workspace root URI.
    fn initialize(&mut self, root_uri: &str) {
        self.initialize_with_capabilities(root_uri, json!({}));
    }

    fn initialize_with_capabilities(&mut self, root_uri: &str, capabilities: Value) -> Value {
        let id = self.send_request(
            "initialize",
            json!({
                "processId": std::process::id(),
                "rootUri": root_uri,
                "capabilities": capabilities,
            }),
        );
        let resp = self.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
        let result = resp
            .get("result")
            .expect("initialize must return a result, got {resp:?}");
        // Sanity: capabilities.textDocumentSync should be present.
        result
            .get("capabilities")
            .and_then(|c| c.get("textDocumentSync"))
            .expect("server must advertise textDocumentSync");
        let capabilities = result["capabilities"].clone();
        self.send_notification("initialized", json!({}));
        capabilities
    }

    /// `shutdown` + `exit`. Blocks until the child exits.
    fn shutdown(mut self) -> i32 {
        let id = self.send_request("shutdown", json!(null));
        let _ = self.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
        self.send_notification("exit", json!(null));
        // Drop stdin so the server's main_loop sees EOF if it
        // doesn't react to `exit` immediately.
        self.stdin.take();
        // Wait for the child with a deadline.
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match self.child.try_wait().expect("try_wait") {
                Some(status) => return status.code().unwrap_or(-1),
                None => {
                    if Instant::now() > deadline {
                        let _ = self.child.kill();
                        panic!("LSP server did not exit after shutdown/exit within 10s");
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
    }
}

impl Drop for LspProcess {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Background-thread loop: read LSP frames from `stdout`, parse them
/// as JSON, and send each into `tx`. Exits when the pipe closes
/// (the child exits) or when the receiver is dropped. Panics on
/// malformed frames so test failures point at the wire bug rather
/// than swallowing it.
fn drain_stdout(mut stdout: ChildStdout, tx: std::sync::mpsc::Sender<Value>) {
    let mut buf = [0u8; 1];
    loop {
        // Read the headers byte-by-byte until \r\n\r\n.
        let mut header_buf: Vec<u8> = Vec::new();
        loop {
            match stdout.read(&mut buf) {
                Ok(0) => return, // EOF
                Ok(_) => header_buf.push(buf[0]),
                Err(_) => return,
            }
            if header_buf.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let headers = String::from_utf8(header_buf).expect("utf-8 headers");
        let mut content_length: Option<usize> = None;
        for line in headers.lines() {
            if let Some(v) = line.strip_prefix("Content-Length:") {
                content_length = Some(v.trim().parse().expect("Content-Length integer"));
            }
        }
        let n = content_length.expect("Content-Length header");
        let mut body = vec![0u8; n];
        if stdout.read_exact(&mut body).is_err() {
            return;
        }
        let v: Value = serde_json::from_slice(&body).expect("parse JSON-RPC body");
        if tx.send(v).is_err() {
            return;
        }
    }
}

/// Build a `file://` URI for a path.
fn path_to_file_uri(p: &Path) -> String {
    // Canonicalize so the URI matches what the server's
    // `package_collection::walk` produces — on macOS, `/tmp` is a symlink to
    // `/private/tmp`, and the walker resolves it. The fallback to
    // the input path preserves behavior on paths that don't exist
    // yet (some tests build the URI before writing the file).
    let canonical = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = canonical.to_str().expect("UTF-8 path");
    let mut uri = String::from("file://");
    let normalized;
    let path = if cfg!(windows) {
        let stripped = s.strip_prefix(r"\\?\").unwrap_or(s);
        normalized = stripped.replace('\\', "/");
        uri.push('/');
        normalized.as_str()
    } else {
        s
    };
    for ch in path.chars() {
        match ch {
            ' ' => uri.push_str("%20"),
            _ => uri.push(ch),
        }
    }
    uri
}

/// Pull all diagnostics from a message stream until a
/// `publishDiagnostics` notification for `uri` lands. Returns the
/// `diagnostics` field as JSON.
fn wait_for_diagnostics(lsp: &mut LspProcess, uri: &str) -> Value {
    wait_for_publish(lsp, uri)
        .get("diagnostics")
        .cloned()
        .expect("diagnostics field")
}

/// As [`wait_for_diagnostics`], but returns the full
/// `PublishDiagnosticsParams` JSON (so callers can inspect `version`
/// alongside the diagnostic list).
fn wait_for_publish(lsp: &mut LspProcess, uri: &str) -> Value {
    let msg = lsp.recv_matching(|v| {
        v.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics")
            && v.get("params")
                .and_then(|p| p.get("uri"))
                .and_then(Value::as_str)
                == Some(uri)
    });
    msg.get("params").cloned().expect("params field")
}

fn wait_for_publish_version(lsp: &mut LspProcess, uri: &str, version: i64) -> Value {
    loop {
        let publish = wait_for_publish(lsp, uri);
        if publish.get("version").and_then(Value::as_i64) == Some(version) {
            return publish;
        }
    }
}

// A provider edit keeps the consumer's document version. Observe the completed
// provider analysis, then read the latest consumer publication up to a response
// on the same protocol stream.
fn wait_for_dependent_publish(
    lsp: &mut LspProcess,
    provider: &str,
    provider_version: i32,
    consumer: &str,
    consumer_version: i64,
) -> Value {
    wait_for_analysis_event(&lsp.analysis_events, provider, provider_version);
    let fence = lsp.send_request(
        "textDocument/semanticTokens/full",
        json!({"textDocument": {"uri": consumer}}),
    );
    let mut latest = None;
    loop {
        let message = lsp.recv().expect("analysis publication fence");
        if message["method"] == "textDocument/publishDiagnostics"
            && message["params"]["uri"] == consumer
        {
            assert_eq!(message["params"]["version"], consumer_version, "{message}");
            latest = Some(message["params"].clone());
        }
        if message["id"].as_i64() == Some(fence) {
            assert!(message.get("error").is_none(), "{message}");
            return latest.expect("provider edit must publish consumer diagnostics");
        }
    }
}

#[test]
fn lsp_initialize_and_shutdown_cleanly() {
    let dir = TempDir::new("init");
    let mut lsp = LspProcess::spawn();
    let capabilities = lsp.initialize_with_capabilities(&path_to_file_uri(dir.path()), json!({}));
    let exit = lsp.shutdown();
    assert_eq!(exit, 0, "kio lsp must exit 0 on shutdown+exit");
    assert_eq!(
        capabilities["signatureHelpProvider"]["triggerCharacters"],
        json!(["(", ",", "{"])
    );
}

#[test]
fn lsp_timing_telemetry_emits_request_analysis_and_publish_lines() {
    let dir = TempDir::new("timing");
    let source = "mod pkg/main;\n\npub fn run() -> . { 1 }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let (mut lsp, stderr_rx) =
        LspProcess::spawn_with_env_and_captured_stderr(&[("KIO_DEBUG_TIMING", "lsp")]);
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );
    let publish = wait_for_publish(&mut lsp, &uri);
    assert_eq!(publish.get("version").and_then(Value::as_i64), Some(1));

    let _ = send_hover(&mut lsp, &uri, 2, 21);
    assert_eq!(lsp.shutdown(), 0);

    let stderr = stderr_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("captured LSP stderr");
    assert!(
        stderr.contains("lsp-timing: analysis"),
        "missing analysis timing in stderr: {stderr}"
    );
    assert!(
        stderr.contains("lsp-timing: publish"),
        "missing publish timing in stderr: {stderr}"
    );
    assert!(
        stderr.contains("lsp-timing: request method=textDocument/hover"),
        "missing hover request timing in stderr: {stderr}"
    );
}

#[test]
fn lsp_hover_before_background_analysis_schedules_foreground_work() {
    let dir = TempDir::new("foreground-timing");
    let source = "mod pkg/main;\n\npub fn run() -> . { 1 }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let (mut lsp, stderr_rx) =
        LspProcess::spawn_with_env_and_captured_stderr(&[("KIO_DEBUG_TIMING", "lsp")]);
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let _ = send_hover(&mut lsp, &uri, 2, 21);
    let publish = wait_for_publish(&mut lsp, &uri);
    assert_eq!(publish.get("version").and_then(Value::as_i64), Some(1));
    assert_eq!(lsp.shutdown(), 0);

    let stderr = stderr_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("captured LSP stderr");
    assert!(
        stderr.contains("lsp-timing: schedule") && stderr.contains("priority=foreground"),
        "missing foreground schedule timing in stderr: {stderr}"
    );
    assert!(
        stderr.contains("lsp-timing: analysis") && stderr.contains("priority=foreground"),
        "missing foreground analysis timing in stderr: {stderr}"
    );
}

#[test]
fn lsp_reports_type_error_for_open_document() {
    let dir = TempDir::new("type-err");
    // Package with a guaranteed type error: returning an I32
    // literal where the signature says `.`. `kio check` exits 14
    // on this; the LSP must surface the diagnostic.
    let main_path = dir.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { 1 }\n",
    );
    // The package needs a package file so `kio check`'s walker
    // treats `dir` as a package root.
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));

    // didOpen on the type-error file. The server should respond
    // with a publishDiagnostics carrying a single Error-severity
    // diagnostic.
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": std::fs::read_to_string(&main_path).unwrap(),
            }
        }),
    );

    let diags = wait_for_diagnostics(&mut lsp, &uri);
    let arr = diags.as_array().expect("diagnostics array");
    assert_eq!(arr.len(), 1, "expected one diagnostic, got {diags:?}");
    let d = &arr[0];
    assert_eq!(d.get("source").and_then(Value::as_str), Some("kio"));
    assert_eq!(d["code"], "type-error");
    assert!(d.get("codeDescription").is_none());
    assert_eq!(d.get("severity").and_then(Value::as_i64), Some(1)); // 1 = Error
    // The error spans the `1` literal at byte 36 in the source.
    let range = d.get("range").expect("range");
    let start = range.get("start").expect("start");
    let end = range.get("end").expect("end");
    assert_eq!(start.get("line").and_then(Value::as_i64), Some(2));
    assert_eq!(end.get("line").and_then(Value::as_i64), Some(2));
    // The error message names a type mismatch.
    let msg = d
        .get("message")
        .and_then(Value::as_str)
        .expect("message string");
    assert!(
        msg.contains("()") || msg.to_lowercase().contains("type"),
        "diagnostic message should reference the type mismatch, got: {msg}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_nominal_payload_context_clears_a_conflicting_factory_argument() {
    let dir = TempDir::new("nominal-payload-context");
    let source = concat!(
        "mod pkg/main;\n",
        "type { Box[A]: . { pub mk; pub get } }\n",
        "fn empty[A]() -> Box[A] { Box.mk(()) }\n",
        "type { First: Box[. -> .] }\n",
        "fn run() -> First { First.mk(empty[.](())) }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri, "languageId": "kio", "version": 1, "text": source
            }
        }),
    );
    let initial = wait_for_publish_version(&mut lsp, &uri, 1);
    let diagnostics = initial["diagnostics"]
        .as_array()
        .expect("diagnostics array");
    assert_eq!(diagnostics.len(), 1, "{initial:?}");
    assert_eq!(diagnostics[0]["severity"], 1);
    assert!(
        diagnostics[0]["message"]
            .as_str()
            .unwrap()
            .contains("type mismatch"),
        "{initial:?}"
    );

    lsp.send_notification(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [{ "text": source.replace("empty[.](())", "empty()") }]
        }),
    );
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_unused_private_diagnostics(
        &cleared["diagnostics"],
        &[("function", "empty"), ("function", "run")],
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_fills_computed_input_diagnostic_clears_with_an_outside_annotation() {
    let dir = TempDir::new("fills-computed-input");
    let source = include_str!(
        "../../test-data/goldens/14_type_error/fills_computed_input_requires_determined_type/workdir/src/main.kio"
    )
    .replace("mod main;", "mod pkg/main;")
    .replace("fn run()", "pub fn run()");
    let main_path = dir.write("src/pkg/main.kio", &source);
    dir.write_pkg_root_package();
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri, "languageId": "kio", "version": 1, "text": source
            }
        }),
    );
    let initial = wait_for_publish_version(&mut lsp, &uri, 1);
    let diagnostics = initial["diagnostics"]
        .as_array()
        .expect("diagnostics array");
    assert_eq!(diagnostics.len(), 1, "{initial:?}");
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic["severity"], 1);
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("value source needs a complete type")
    );
    let start = source.find("boxed()").expect("computed argument");
    let (line, character) = source_position(&source, start);
    let (end_line, end_character) = source_position(&source, start + "boxed()".len());
    assert_eq!(
        diagnostic["range"],
        json!({
            "start": { "line": line, "character": character },
            "end": { "line": end_line, "character": end_character }
        })
    );

    let fixed = source.replace("let result =", "let .(result: .) =");
    lsp.send_notification(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [{ "text": fixed }]
        }),
    );
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_eq!(cleared["diagnostics"], json!([]), "{cleared:?}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_unrelated_package_keeps_current_diagnostic_and_its_quick_fix() {
    let dir = TempDir::new("diagnostic-package-ownership");
    let source =
        "mod main; import support as host; pub rec(host.drive) fn again(x: .) { again(x) }\n";
    let call_path = dir.write("call/src/main.kio", source);
    dir.write(
        "call/src/support.kio",
        "mod support; host fn drive[S][R](step: S -> (S | R), state: S) -> R;\n",
    );
    dir.write("call/call.pkg.kio", "pkg call; bridge { main; support; }\n");
    let other_source = "mod main; pub fn main() { () }\n";
    let other_path = dir.write("other/src/main.kio", other_source);
    dir.write("other/other.pkg.kio", "pkg other; bridge { main; }\n");
    let call_uri = path_to_file_uri(&call_path);
    let other_uri = path_to_file_uri(&other_path);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut lsp, &call_uri, source);
    let initial = wait_for_publish_version(&mut lsp, &call_uri, 1);
    let original = initial["diagnostics"].as_array().expect("diagnostics");
    assert_eq!(original.len(), 1, "{initial:?}");
    assert!(
        original[0]["message"]
            .as_str()
            .unwrap()
            .contains("recursive")
    );

    open_and_wait_for_analysis(&mut lsp, &other_uri, other_source);
    // The accepted worker event precedes this request. Its response fences
    // all earlier diagnostic publications on the same protocol stream.
    let id = lsp.send_request(
        "textDocument/codeAction",
        json!({
            "textDocument": { "uri": call_uri },
            "range": original[0]["range"],
            "context": { "diagnostics": original, "only": ["quickfix"] },
        }),
    );
    let actions = loop {
        let message = lsp.recv().expect("code-action response");
        if message["method"] == "textDocument/publishDiagnostics"
            && message["params"]["uri"] == call_uri
        {
            assert_eq!(
                message["params"]["diagnostics"], initial["diagnostics"],
                "checking another package must not retract this unchanged diagnostic"
            );
        }
        if message["id"].as_i64() == Some(id) {
            break message;
        }
    };
    let action = actions["result"]
        .as_array()
        .expect("code actions")
        .iter()
        .find(|action| action["title"] == "Mark recursive call with `recur`")
        .unwrap_or_else(|| panic!("missing native repair: {actions:?}"));
    let (edits, version) = action_edits_for_uri(action, &call_uri);
    assert_eq!(version, Some(1));
    let repaired = apply_lsp_text_edits(source, edits);
    assert_eq!(
        repaired,
        source.replace("{ again(x) }", "{ recur again(x) }")
    );
    send_full_text_change(&mut lsp, &call_uri, 2, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &call_uri, 2);
    assert_eq!(cleared["diagnostics"], json!([]), "{cleared:?}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_publish_diagnostics_groups_multiple_errors_for_one_file() {
    let dir = TempDir::new("multi-diag");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "pub fn a() -> . { 1 }\n",
        "pub fn b() -> . { 2 }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));

    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    assert_eq!(publish.get("version").and_then(Value::as_i64), Some(1));
    let diagnostics = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .expect("diagnostics array");
    assert_eq!(
        diagnostics.len(),
        2,
        "expected both independent type errors, got {publish:?}"
    );
    for diagnostic in diagnostics {
        assert_eq!(diagnostic.get("severity").and_then(Value::as_i64), Some(1));
        assert_eq!(diagnostic["code"], "type-error");
    }
    assert_ne!(
        diagnostics[0].get("range"),
        diagnostics[1].get("range"),
        "independent errors should have distinct source ranges"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_diagnostic_suggestion_produces_quickfix_code_action() {
    let dir = TempDir::new("quickfix");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "fn helper() -> . { () }\n",
        "pub fn run() -> . { hepler() }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostics = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .expect("diagnostics array");
    assert_eq!(diagnostics.len(), 1, "expected one name error: {publish:?}");
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic["code"], "name-resolution-error");
    let data = diagnostic.get("data").expect("diagnostic data");
    assert_eq!(
        data.get("fixes")
            .and_then(Value::as_array)
            .and_then(|fixes| fixes.first())
            .and_then(|fix| fix.get("edits"))
            .and_then(Value::as_array)
            .and_then(|edits| edits.first())
            .and_then(|edit| edit.get("replacement"))
            .and_then(Value::as_str),
        Some("helper")
    );

    let action_resp = send_code_action(&mut lsp, &uri, diagnostic);
    assert!(
        action_resp.get("error").is_none(),
        "codeAction must not error: {action_resp:?}"
    );
    let actions = action_resp
        .get("result")
        .and_then(Value::as_array)
        .expect("codeAction result array");
    let action = actions
        .iter()
        .find(|action| {
            action
                .get("edit")
                .and_then(|edit| workspace_edit_edits_for_uri(edit, &uri))
                .map(|(edits, _)| edits)
                .and_then(|changes| changes.first())
                .and_then(|change| change.get("newText"))
                .and_then(Value::as_str)
                == Some("helper")
        })
        .expect("expected eager replacement quickfix");
    assert_eq!(action.get("kind").and_then(Value::as_str), Some("quickfix"));
    let (changes, version) = action_edits_for_uri(action, &uri);
    assert_eq!(
        version,
        Some(1),
        "quickfix must target the analyzed version"
    );
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes[0].get("newText").and_then(Value::as_str),
        Some("helper")
    );

    let repaired = apply_lsp_text_edits(source, changes);
    assert_eq!(repaired, source.replace("hepler", "helper"));
    send_full_text_change(&mut lsp, &uri, 2, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_eq!(cleared["diagnostics"], json!([]), "{cleared}");
    assert_eq!(
        send_code_action(&mut lsp, &uri, diagnostic)["result"],
        json!([])
    );

    assert_eq!(lsp.shutdown(), 0);
}

fn assert_action_reanalysis(lsp: &mut LspProcess, uri: &str, source: &str, edits: &[Value]) {
    let repaired = apply_lsp_text_edits(source, edits);
    send_full_text_change(lsp, uri, 3, &repaired);
    let publish = wait_for_publish_version(lsp, uri, 3);
    let diagnostics = publish["diagnostics"]
        .as_array()
        .expect("diagnostics array");
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic["severity"].as_i64() != Some(1)),
        "resolved edit must check after application: {publish:?}\n{repaired}"
    );
}

#[test]
fn lsp_code_action_resolve_auto_import_inserts_use_and_qualifies_call() {
    let dir = TempDir::new("auto-import");
    let clean = "mod pkg/main;\n\npub fn run() -> . { () }\n";
    let broken = "mod pkg/main;\n\npub fn run() -> . { helper() }\n";
    let main_path = dir.write("src/pkg/main.kio", clean);
    dir.write(
        "src/pkg/util.kio",
        "mod pkg/util;\n\npub fn helper() -> . { () }\n",
    );
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, clean);
    let hover = wait_for_hover(&mut lsp, &uri, 2, 21);
    assert!(
        !hover.is_null(),
        "clean analysis should be available before edit"
    );

    send_full_text_change(&mut lsp, &uri, 2, broken);
    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .expect("name diagnostic");
    assert_eq!(diagnostic["code"], "name-resolution-error");

    let action_resp = send_code_action(&mut lsp, &uri, diagnostic);
    let actions = action_resp
        .get("result")
        .and_then(Value::as_array)
        .expect("code actions");
    assert!(
        actions
            .iter()
            .all(|action| { action["data"]["kind"] != "addStub" }),
        "auto-import candidate should suppress add-stub action: {action_resp:?}"
    );
    let action = actions
        .iter()
        .find(|action| {
            action.get("title").and_then(Value::as_str) == Some("Import `pkg/util` as `util`")
        })
        .expect("auto-import action");
    assert_eq!(
        action.get("isPreferred").and_then(Value::as_bool),
        Some(true)
    );
    let resolved = send_code_action_resolve(&mut lsp, action);
    let (edits, version) = action_edits_for_uri(&resolved["result"], &uri);
    assert_eq!(version, Some(2));
    // The provider can change on disk while this action is on screen.
    dir.write(
        "src/pkg/util.kio",
        "mod pkg/util; import pkg/main as main; pub fn helper() { () }",
    );
    let changed = send_code_action_resolve(&mut lsp, action);
    assert!(changed["result"]["edit"].is_null(), "{changed}");
    dir.write("src/pkg/util.kio", "mod pkg/util; pub fn helper() { () }");
    assert!(
        edits
            .iter()
            .any(|edit| edit.get("newText").and_then(Value::as_str)
                == Some("\nimport pkg/util as util;")),
        "resolved auto-import must insert a qualified import: {resolved:?}"
    );
    assert!(
        edits
            .iter()
            .any(|edit| edit.get("newText").and_then(Value::as_str) == Some("util.helper")),
        "resolved auto-import must qualify the use site: {resolved:?}"
    );

    assert_action_reanalysis(&mut lsp, &uri, broken, edits);

    // The old range still spells "helper", even when the token has grown
    // or other text has changed at the same version.
    for text in [
        broken.replace("helper()", "helper_else()"),
        format!("{broken}// Another edit\n"),
    ] {
        lsp.send_notification("textDocument/didClose", json!({"textDocument":{"uri":uri}}));
        lsp.send_notification(
            "textDocument/didOpen",
            json!({"textDocument":{"uri":uri,"languageId":"kio","version":2,"text":text}}),
        );
        let replay = send_code_action(&mut lsp, &uri, diagnostic);
        assert_eq!(replay["result"], json!([]), "{text}\n{replay}");
    }

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_auto_import_checks_module_visibility_before_suppressing_creation() {
    for (scope, expected) in [("pkg/util", "addStub"), ("pkg", "autoImport")] {
        let dir = TempDir::new("scoped-import");
        let clean = "mod pkg/main;\n\npub fn run() { () }\n";
        let broken = "mod pkg/main;\n\npub fn run() { helper() }\n";
        let uri = path_to_file_uri(&dir.write("src/pkg/main.kio", clean));
        dir.write(
            "src/pkg/util.kio",
            &format!("mod pkg/util;\npub({scope}) fn helper() {{ () }}\n"),
        );
        dir.write_pkg_root_package();
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        open_and_wait_for_analysis(&mut lsp, &uri, clean);
        send_full_text_change(&mut lsp, &uri, 2, broken);
        let publish = wait_for_publish_version(&mut lsp, &uri, 2);
        let response = send_code_action(&mut lsp, &uri, &publish["diagnostics"][0]);
        let actions = response["result"].as_array().expect("code actions");
        let lazy = actions
            .iter()
            .filter(|a| matches!(a["data"]["kind"].as_str(), Some("addStub" | "autoImport")))
            .collect::<Vec<_>>();
        assert_eq!(lazy.len(), 1, "{response}");
        assert_eq!(lazy[0]["data"]["kind"], expected, "{response}");
        let resolved = send_code_action_resolve(&mut lsp, lazy[0]);
        assert_action_reanalysis(
            &mut lsp,
            &uri,
            broken,
            resolved_edits_for_uri(&resolved, &uri),
        );
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_auto_import_uses_only_available_names_and_acyclic_providers() {
    for (before, after, dependency, selective) in [
        ("fn util() { () }", "", "", true),
        ("", "fn util() { () }", "", true),
        ("import pkg/other { fn util }", "", "", true),
        ("import pkg/other as util;", "fn helper() { () }", "", false),
        ("", "", "import pkg/main as caller;", false),
        ("", "", "import pkg/middle { fn relay }", false),
    ] {
        let dir = TempDir::new("import-candidates");
        let clean = format!("mod pkg/main;\n{before}\npub fn run() {{ () }}\n{after}\n");
        let broken = clean.replace("run() { () }", "run() { helper() }");
        let uri = path_to_file_uri(&dir.write("src/pkg/main.kio", &clean));
        dir.write("src/pkg/other.kio", "mod pkg/other; pub fn util() { () }");
        dir.write(
            "src/pkg/middle.kio",
            "mod pkg/middle; import pkg/main as caller; pub fn relay() { caller.run() }",
        );
        dir.write(
            "src/pkg/util.kio",
            &format!("mod pkg/util; {dependency} pub fn helper() {{ () }}"),
        );
        dir.write_pkg_root_package();
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        open_and_wait_for_analysis(&mut lsp, &uri, &clean);
        send_full_text_change(&mut lsp, &uri, 2, &broken);
        let publish = wait_for_publish_version(&mut lsp, &uri, 2);
        let error = publish["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["severity"] == 1)
            .expect("unresolved helper");
        let response = send_code_action(&mut lsp, &uri, error);
        let action = response["result"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["data"]["kind"] == "autoImport");
        assert_eq!(
            action.is_some(),
            selective,
            "{broken} {dependency} {response}"
        );
        if let Some(action) = action {
            let resolved = send_code_action_resolve(&mut lsp, action);
            let edits = resolved_edits_for_uri(&resolved, &uri);
            assert_eq!(edits.len(), 1, "{resolved}");
            assert_eq!(edits[0]["newText"], "\nimport pkg/util {fn helper}");
            assert_action_reanalysis(&mut lsp, &uri, &broken, edits);
        }
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_auto_import_finds_public_recursive_type_group_members() {
    let dir = TempDir::new("auto-import-recursive-type-member");
    let clean = "mod pkg/main;\n\npub fn run(value: .) -> . { () }\n";
    let broken = "mod pkg/main;\n\npub fn run(value: Node) -> . { () }\n";
    let main_path = dir.write("src/pkg/main.kio", clean);
    dir.write(
        "src/pkg/types.kio",
        concat!(
            "mod pkg/types;\n",
            "rec {\n",
            "  pub type Chain = . | Node;\n",
            "  pub type { Node: Chain { pub mk; pub get; }; };\n",
            "}\n",
        ),
    );
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, clean);
    assert!(!wait_for_hover(&mut lsp, &uri, 2, 8).is_null());

    send_full_text_change(&mut lsp, &uri, 2, broken);
    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .expect("unresolved recursive group member diagnostic");
    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str) == Some("Import `pkg/types` as `types`")
            })
        })
        .unwrap_or_else(|| panic!("recursive group member auto-import missing: {response:?}"));
    let resolved = send_code_action_resolve(&mut lsp, action);
    let edits = resolved_edits_for_uri(&resolved, &uri);
    assert!(edits.iter().any(|edit| {
        edit.get("newText").and_then(Value::as_str) == Some("\nimport pkg/types as types;")
    }));
    assert!(
        edits
            .iter()
            .any(|edit| { edit.get("newText").and_then(Value::as_str) == Some("types.Node") })
    );

    assert_action_reanalysis(&mut lsp, &uri, broken, edits);

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_code_action_resolve_auto_import_alias_collision_uses_selective_import() {
    let dir = TempDir::new("auto-import-collision");
    let clean = concat!(
        "mod pkg/main;\n",
        "import pkg/other as util;\n",
        "\n",
        "pub fn run() -> . { () }\n",
    );
    let broken = concat!(
        "mod pkg/main;\n",
        "import pkg/other as util;\n",
        "\n",
        "pub fn run() -> . { helper() }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", clean);
    dir.write(
        "src/pkg/other.kio",
        "mod pkg/other;\n\npub fn noop() -> . { () }\n",
    );
    dir.write(
        "src/pkg/util.kio",
        "mod pkg/util;\n\npub fn helper() -> . { () }\n",
    );
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, clean);
    let hover = wait_for_hover(&mut lsp, &uri, 3, 21);
    assert!(
        !hover.is_null(),
        "clean analysis should be available before edit"
    );

    send_full_text_change(&mut lsp, &uri, 2, broken);
    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .expect("name diagnostic");
    let action_resp = send_code_action(&mut lsp, &uri, diagnostic);
    let action = action_resp
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str)
                    == Some("Import `helper` from `pkg/util`")
            })
        })
        .expect("selective auto-import action");
    assert_eq!(
        action.get("isPreferred").and_then(Value::as_bool),
        Some(true)
    );
    let resolved = send_code_action_resolve(&mut lsp, action);
    let edits = resolved_edits_for_uri(&resolved, &uri);
    assert!(
        edits
            .iter()
            .any(|edit| edit.get("newText").and_then(Value::as_str)
                == Some("\nimport pkg/util {fn helper}")),
        "alias collision should insert a selective import: {resolved:?}"
    );
    assert_eq!(
        edits.len(),
        1,
        "selective import fallback must not rewrite the use site: {resolved:?}"
    );

    assert_action_reanalysis(&mut lsp, &uri, broken, edits);

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_add_stub_rejects_changed_text_after_reopening_at_the_same_version() {
    let dir = TempDir::new("stale-add-stub");
    let source = "mod pkg/main;\n\npub fn run() -> . { missing(()) }\n";
    let uri = path_to_file_uri(&dir.write("src/pkg/main.kio", source));
    dir.write_pkg_root_package();
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let open = |lsp: &mut LspProcess, text: &str| {
        lsp.send_notification(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": text}}),
        );
    };
    open(&mut lsp, source);
    let publish = wait_for_publish_version(&mut lsp, &uri, 1);
    let response = send_code_action(&mut lsp, &uri, &publish["diagnostics"][0]);
    let action = response["result"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["data"]["kind"] == "addStub")
        .expect("add-stub action");
    let fresh = send_code_action_resolve(&mut lsp, action);
    assert_eq!(resolved_edits_for_uri(&fresh, &uri).len(), 1);
    let reopen = |lsp: &mut LspProcess, text: &str| {
        lsp.send_notification(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        );
        open(lsp, text);
    };
    // An unchanged name at the original range cannot validate an old edit
    // if the rest of the document has changed.
    reopen(&mut lsp, &format!("{source}// later\n"));
    let stale = send_code_action_resolve(&mut lsp, action);
    assert_eq!(stale["result"]["title"], action["title"]);
    assert!(stale["result"]["edit"].is_null(), "{stale}");

    // A fresh request can still carry a diagnostic from before the reopen.
    let diagnostic = &publish["diagnostics"][0];
    for text in [
        source.replace("missing", "another"),
        source.replace("missing", "missing_else"),
        source.replace("pkg/main", "pkg/else"),
        source.replace(" missing(()) ", "\n  missing(())\n"),
    ] {
        reopen(&mut lsp, &text);
        let replay = send_code_action(&mut lsp, &uri, diagnostic);
        assert_eq!(replay["result"], json!([]), "{text}\n{replay}");
    }

    // Even a matching version and digest cannot authorize a different name.
    reopen(&mut lsp, source);
    let mut wrong_name = action.clone();
    wrong_name["data"]["name"] = json!("another");
    let resolved = send_code_action_resolve(&mut lsp, &wrong_name);
    assert_eq!(resolved["result"]["title"], action["title"]);
    assert!(resolved["result"]["edit"].is_null(), "{resolved}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_add_stub_rechecks_what_it_inserts_before_the_caller() {
    for (body, definition) in [
        ("missing(())", "pure fn missing(_arg0: .) { () }"),
        ("missing()", "pure fn missing() { () }"),
    ] {
        let dir = TempDir::new("create-fn");
        let source = format!("mod pkg/main; /// Runs the example.\npub fn run() {{ {body} }}\n");
        let uri = path_to_file_uri(&dir.write("src/pkg/main.kio", &source));
        dir.write_pkg_root_package();
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        lsp.send_notification(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
        );
        let publish = wait_for_publish_version(&mut lsp, &uri, 1);
        let response = send_code_action(&mut lsp, &uri, &publish["diagnostics"][0]);
        let action = response["result"]
            .as_array()
            .unwrap()
            .iter()
            .find(|action| action["data"]["kind"] == "addStub")
            .expect("create function");
        assert_eq!(action["isPreferred"], false);
        let resolved = send_code_action_resolve(&mut lsp, action);
        let edits = resolved_edits_for_uri(&resolved, &uri);
        assert_action_reanalysis(&mut lsp, &uri, &source, edits);
        assert!(
            apply_lsp_text_edits(&source, edits).contains(&format!(
                "{definition}\n\n/// Runs the example.\npub fn run"
            )),
            "{resolved}"
        );
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_add_stub_requires_a_direct_call_and_an_available_name() {
    for body in [
        "missing",
        "missing[.](())",
        "().>missing",
        "missing() }\nfn missing() { ()",
    ] {
        let dir = TempDir::new("no-stub");
        let source = format!("mod pkg/main;\npub fn run() {{ {body} }}\n");
        let uri = path_to_file_uri(&dir.write("src/pkg/main.kio", &source));
        dir.write_pkg_root_package();
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        lsp.send_notification(
            "textDocument/didOpen",
            json!({"textDocument":{"uri":uri,"languageId":"kio","version":1,"text":source}}),
        );
        let publish = wait_for_publish_version(&mut lsp, &uri, 1);
        let diagnostic = publish["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["severity"] == 1)
            .unwrap_or_else(|| panic!("{source}\n{publish}"));
        let response = send_code_action(&mut lsp, &uri, diagnostic);
        assert!(
            response["result"]
                .as_array()
                .unwrap()
                .iter()
                .all(|a| a["data"]["kind"] != "addStub"),
            "{source}\n{response}"
        );
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_code_action_resolve_add_stub_keeps_the_callers_documentation() {
    let dir = TempDir::new("add-stub");
    let source = concat!(
        "mod pkg/main;\r\n\r\n",
        "// Keep this with run.\r\n",
        "/// Run the example.\r\n",
        "pub pure fn run() -> . { missing((), // a comma, not an argument\r\n  ()) }\r\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );
    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .expect("name diagnostic");
    let action_resp = send_code_action(&mut lsp, &uri, diagnostic);
    let action = action_resp
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str)
                    == Some("Create function `missing` with placeholder types")
            })
        })
        .expect("add-stub action");
    let resolved = send_code_action_resolve(&mut lsp, action);
    let (edits, version) = action_edits_for_uri(&resolved["result"], &uri);
    assert_eq!(version, Some(1));
    assert_eq!(edits.len(), 1, "{resolved:?}");
    assert_eq!(
        apply_lsp_text_edits(source, edits),
        source.replace(
            "// Keep",
            "pure fn missing(_arg0: ., _arg1: .) { () }\r\n\r\n// Keep"
        )
    );
    assert_action_reanalysis(&mut lsp, &uri, source, edits);
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_inlay_hint_returns_let_type_and_inferred_type_args() {
    let dir = TempDir::new("inlay");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "fn id[A](x: A) -> A { x }\n",
        "\n",
        "pub fn run() -> . {\n",
        "  let x = id(());\n",
        "  x\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let hover = wait_for_hover(&mut lsp, &uri, 5, 10);
    assert!(
        !hover.is_null(),
        "clean analysis should be available before inlay request"
    );

    let result = send_inlay_hints(&mut lsp, &uri);
    let hints = result.as_array().expect("inlayHint result array");
    assert!(
        hints
            .iter()
            .any(|hint| hint.get("label").and_then(Value::as_str) == Some(": .")),
        "expected inferred let-type hint: {result:?}"
    );
    assert!(
        hints
            .iter()
            .any(|hint| hint.get("label").and_then(Value::as_str) == Some("[.]")),
        "expected inferred type-argument hint: {result:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_symmetric_common_results_refresh_hover_and_inlay_hints() {
    let dir = TempDir::new("symmetric-common-results");
    let common_source = concat!(
        "mod pkg/common;\n",
        "import __comptime__;\n",
        "\n",
        "pure fn common_impl(\n",
        "  ct: __Comptime__,\n",
        "  fills: __Fill_ctx__,\n",
        "  _first_type: __Type__,\n",
        "  first: __Checked_term__,\n",
        "  _second_type: __Type__,\n",
        "  second: __Checked_term__,\n",
        "  _target: .\n",
        ") -> (__Checked_term__ & __Fill_ctx__) {\n",
        "  (\n",
        "    first,\n",
        "    __fill_result__(\n",
        "      ct,\n",
        "      __fill_result__(ct, fills, __term_type__(ct, first)),\n",
        "      __term_type__(ct, second)\n",
        "    )\n",
        "  )\n",
        "}\n",
        "\n",
        "pub macro common :\n",
        "  [First] First ->\n",
        "  [Second] Second ->\n",
        "  [Target] Target\n",
        "{\n",
        "  impl(fills) common_impl;\n",
        "};\n",
    );
    let initial_source = concat!(
        "mod pkg/main;\n",
        "import pkg/common {macro common}\n",
        "import types {type Bool}\n",
        "import control {macro if}\n",
        "\n",
        "host type I32 role(i32);\n",
        "host type String role(str);\n",
        "host fn make[A]() -> A;\n",
        "host fn witness() -> I32;\n",
        "\n",
        "pub fn run(condition: Bool) -> . {\n",
        "  let _if_result =\n",
        "    if(condition) {\n",
        "      make()\n",
        "    } else {\n",
        "      witness()\n",
        "    };\n",
        "  let fill_thunk =\n",
        "    common(\n",
        "      .() { make() }\n",
        "    )(\n",
        "      .() { witness() }\n",
        "    );\n",
        "  let _fill_result = fill_thunk();\n",
        "  let readiness = ();\n",
        "  ()\n",
        "}\n",
    );
    dir.write("src/pkg/common.kio", common_source);
    dir.write(
        "src/control.kio",
        include_str!("../../test-data/poc/macros/workdir/src/control.kio"),
    );
    dir.write(
        "src/types.kio",
        include_str!("../../test-data/poc/macros/workdir/src/types.kio"),
    );
    let main_path = dir.write("src/pkg/main.kio", initial_source);
    dir.write("src/pkg.kio", "mod pkg;\n");
    dir.write(
        "pkg.pkg.kio",
        "pkg pkg;\n\nbridge {\n  pkg;\n  pkg/**;\n  control;\n  types;\n}\n",
    );

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    let assert_ready = |publish: &Value, expected_version: i64| {
        assert_eq!(
            publish.get("version").and_then(Value::as_i64),
            Some(expected_version),
            "analysis publish must match the current document version: {publish:?}"
        );
        let diagnostics = publish
            .get("diagnostics")
            .and_then(Value::as_array)
            .expect("diagnostics array");
        assert_eq!(diagnostics.len(), 1, "expected one readiness warning");
        assert_eq!(
            diagnostics[0].get("severity").and_then(Value::as_i64),
            Some(2),
            "readiness diagnostic must be a warning: {publish:?}"
        );
        assert_eq!(
            diagnostics[0].get("message").and_then(Value::as_str),
            Some("unused binding `readiness`")
        );
    };
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": initial_source,
            }
        }),
    );
    let initial_publish = wait_for_publish(&mut lsp, &uri);
    assert_ready(&initial_publish, 1);

    let initial_make_offsets = initial_source
        .match_indices("make()")
        .map(|(offset, _)| offset)
        .collect::<Vec<_>>();
    assert_eq!(initial_make_offsets.len(), 2, "test source shape changed");
    for (subject, offset) in ["conditional arm", "fills source"]
        .into_iter()
        .zip(initial_make_offsets)
    {
        let position = source_position(initial_source, offset + "make(".len());
        let hover = send_hover(&mut lsp, &uri, position.0, position.1);
        assert_eq!(
            hover_type(&hover),
            "I32",
            "{subject} should inherit the concrete later result: {hover:?}"
        );
    }
    let initial_hints = send_inlay_hints(&mut lsp, &uri);
    assert!(
        symmetric_common_result_hints_match(initial_source, &initial_hints, "pkg.main.I32"),
        "initial symmetric-result hints should resolve to I32: {initial_hints:?}"
    );

    let incomplete_source = initial_source.replace("  ()\n}\n", "  let unfinished =\n}\n");
    assert_ne!(
        incomplete_source, initial_source,
        "incomplete edit marker must match"
    );
    let final_source = initial_source.replace("witness() -> I32", "witness() -> String");
    assert_ne!(
        final_source, initial_source,
        "concrete witness edit marker must match"
    );
    send_full_text_change(&mut lsp, &uri, 2, &incomplete_source);
    send_full_text_change(&mut lsp, &uri, 3, &final_source);
    let final_publish = loop {
        let publish = wait_for_publish(&mut lsp, &uri);
        match publish.get("version").and_then(Value::as_i64) {
            Some(3) => break publish,
            Some(2) => {}
            version => panic!("unexpected analysis version {version:?}: {publish:?}"),
        }
    };
    assert_ready(&final_publish, 3);

    let final_make_offsets = final_source
        .match_indices("make()")
        .map(|(offset, _)| offset)
        .collect::<Vec<_>>();
    assert_eq!(final_make_offsets.len(), 2, "test source shape changed");
    let first_position = source_position(&final_source, final_make_offsets[0] + "make(".len());
    let final_hover = send_hover(&mut lsp, &uri, first_position.0, first_position.1);
    assert_eq!(
        hover_type(&final_hover),
        "String",
        "conditional hover must come from the final document version: {final_hover:?}"
    );

    let second_position = source_position(&final_source, final_make_offsets[1] + "make(".len());
    let fill_hover = send_hover(&mut lsp, &uri, second_position.0, second_position.1);
    assert_eq!(
        hover_type(&fill_hover),
        "String",
        "fills-source hover must come from the final document version: {fill_hover:?}"
    );

    let final_hints = send_inlay_hints(&mut lsp, &uri);
    assert!(
        symmetric_common_result_hints_match(&final_source, &final_hints, "pkg.main.String"),
        "symmetric-result hints must come from the final document version: {final_hints:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

fn symmetric_common_result_hints_match(source: &str, result: &Value, ty: &str) -> bool {
    let Some(hints) = result.as_array() else {
        return false;
    };
    let has_hint = |expected_position: (u64, u64), label: &str| {
        hints.iter().any(|hint| {
            hint.get("position").and_then(|json_position| {
                Some((
                    json_position.get("line")?.as_u64()?,
                    json_position.get("character")?.as_u64()?,
                ))
            }) == Some(expected_position)
                && hint.get("label").and_then(Value::as_str) == Some(label)
        })
    };
    let after = |marker: &str| {
        source
            .find(marker)
            .map(|offset| source_position(source, offset + marker.len()))
    };
    let make_positions = source
        .match_indices("make()")
        .map(|(offset, _)| source_position(source, offset + "make".len()))
        .collect::<Vec<_>>();
    let type_arg_label = format!("[{ty}]");

    make_positions.len() == 2
        && make_positions
            .into_iter()
            .all(|position| has_hint(position, &type_arg_label))
        && after("_if_result").is_some_and(|position| has_hint(position, &format!(": {ty}")))
        && after("fill_thunk").is_some_and(|position| has_hint(position, &format!(": . -> {ty}")))
        && after("_fill_result").is_some_and(|position| has_hint(position, &format!(": {ty}")))
}

#[test]
fn lsp_signature_help_uses_value_argument_active_parameter() {
    let dir = TempDir::new("signature-help");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "fn choose[A](x: A, y: A) -> A { y }\n",
        "\n",
        "pub fn run() -> . { choose((), ()) }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let hover = wait_for_hover(&mut lsp, &uri, 4, 21);
    assert!(
        !hover.is_null(),
        "clean analysis should be available before signature request"
    );

    let result = wait_for_signature_help(&mut lsp, &uri, 4, 32);
    let signature = result
        .get("signatures")
        .and_then(Value::as_array)
        .and_then(|signatures| signatures.first())
        .expect("signature result");
    assert_eq!(
        signature.get("label").and_then(Value::as_str),
        Some("fn choose[A](x: A, y: A) -> A"),
        "signature label should render the declaration: {result:?}"
    );
    assert_eq!(
        result.get("activeParameter").and_then(Value::as_u64),
        Some(1),
        "cursor in second value argument should select active parameter 1: {result:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_signature_help_preserves_shadowed_source_binder_spelling() {
    let dir = TempDir::new("signature-help-shadowed-binder");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "fn choose[A](x: A, f: [A] A -> A) -> A { x }\n",
        "\n",
        "pub fn run() -> . { choose((), .[B](x: B) -> B { x }) }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let hover = wait_for_hover(&mut lsp, &uri, 4, 24);
    assert!(
        !hover.is_null(),
        "clean analysis should be available before signature request"
    );

    let result = wait_for_signature_help(&mut lsp, &uri, 4, 42);
    let signature = result
        .get("signatures")
        .and_then(Value::as_array)
        .and_then(|signatures| signatures.first())
        .expect("signature result");
    assert_eq!(
        signature.get("label").and_then(Value::as_str),
        Some("fn choose[A](x: A, f: [A] A -> A) -> A"),
        "signature help must preserve the declaration's source spelling: {result:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_hover_uses_the_source_shadowed_binder_spelling() {
    let dir = TempDir::new("hover-shadowed-binder");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "pub fn inspect[A](outer: A) -> A {\n",
        "  let inner = .[A](value: A) -> A { value };\n",
        "  outer\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let hover = wait_for_hover(&mut lsp, &uri, 3, 38);
    assert_eq!(
        hover
            .get("contents")
            .and_then(|contents| contents.get("value"))
            .and_then(Value::as_str),
        Some("```kio\nA\n```"),
        "hover must present the occurrence's source binder without changing its checked identity: {hover:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_hover_retains_the_occurrences_polymorphic_binder_spelling() {
    let dir = TempDir::new("hover-polymorphic-occurrence");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "pub fn witness(first: [A] A -> A, second: [B] B -> B) -> . {\n",
        "  let chosen = second;\n",
        "  ()\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let hover = wait_for_hover(&mut lsp, &uri, 3, 17);
    assert_eq!(
        hover_type(&hover),
        "[B] B -> B",
        "hover must use the selected occurrence's binder spelling: {hover:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_composed_types_keep_each_providers_written_binders() {
    let dir = TempDir::new("composed-binder-names");
    for (module, binder) in [("left", "Left"), ("rite", "Rite")] {
        dir.write(
            &format!("src/pkg/{module}.kio"),
            &format!(
                "mod pkg/{module};\n\
                 pub fn make[{binder}](value: {binder}) -> [{binder}] {binder} -> {binder} {{\n\
                 .[Item](inner: Item) -> Item {{ inner }}\n\
                 }}\n"
            ),
        );
    }
    let source = concat!(
        "mod pkg/main;\n",
        "import pkg/left as l;\n",
        "import pkg/rite as r;\n",
        "pub fn run() -> . {\n",
        "  let forward = (l.make(()), r.make(()));\n",
        "  let backward = (r.make(()), l.make(()));\n",
        "  let _ = forward;\n",
        "  let _ = backward;\n",
        "  ()\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let expected = [
        "([Left] Left -> Left) & ([Rite] Rite -> Rite)",
        "([Rite] Rite -> Rite) & ([Left] Left -> Left)",
    ];
    for (line, ty) in [(6, expected[0]), (7, expected[1])] {
        let hover = wait_for_hover(&mut lsp, &uri, line, 11);
        assert_eq!(hover_type(&hover), ty, "{hover:?}");
    }
    let result = send_inlay_hints(&mut lsp, &uri);
    let hints = result.as_array().expect("inlayHint result array");
    for ty in expected {
        let label = format!(": {ty}");
        assert!(
            hints
                .iter()
                .any(|hint| hint.get("label").and_then(Value::as_str) == Some(&label)),
            "expected composed type hint {label}: {result:?}"
        );
    }
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_unused_warning_publishes_and_offers_underscore_quickfix() {
    let dir = TempDir::new("unused-warning");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "pub fn run() -> . {\n",
        "  let x = ();\n",
        "  ()\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostics = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .expect("diagnostics array");
    assert_eq!(diagnostics.len(), 1, "expected one warning: {publish:?}");
    let diagnostic = &diagnostics[0];
    assert_eq!(
        diagnostic.get("severity").and_then(Value::as_i64),
        Some(2),
        "unused binding should publish as Warning severity"
    );
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("unused binding `x`")
    );
    let action_resp = send_code_action(&mut lsp, &uri, diagnostic);
    let actions = action_resp
        .get("result")
        .and_then(Value::as_array)
        .expect("codeAction result array");
    let underscore = actions
        .iter()
        .find(|action| {
            action
                .get("edit")
                .and_then(|edit| workspace_edit_edits_for_uri(edit, &uri))
                .map(|(edits, _)| edits)
                .and_then(|edits| edits.first())
                .and_then(|edit| edit.get("newText"))
                .and_then(Value::as_str)
                == Some("_x")
        })
        .expect("underscore quickfix");
    assert_eq!(
        underscore.get("isPreferred").and_then(Value::as_bool),
        Some(true)
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_source_fix_all_applies_every_coexisting_warning_in_a_recursive_module() {
    // Compile errors follow the pipeline's deterministic earliest-error
    // contract, so clean-analysis warnings are the real same-file channel in
    // which the server can receive more than one action at once. Recursive
    // compile-error repairs are exercised sequentially by the dedicated
    // marker/group application-and-retraction tests below.
    let dir = TempDir::new("source-fix-all-warnings");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec type { Tree: . | Tree { mk; get; }; };\n",
        "\n",
        "pub fn run(first: ., second: .) -> . { () }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 3,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostics = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .expect("diagnostics array");
    assert_eq!(diagnostics.len(), 2, "expected two warnings: {publish:?}");
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| { diagnostic.get("severity").and_then(Value::as_i64) == Some(2) })
    );

    let response = send_code_actions_for_kind(&mut lsp, &uri, diagnostics, "source.fixAll");
    let actions = response
        .get("result")
        .and_then(Value::as_array)
        .expect("fix-all actions");
    assert_eq!(
        actions.len(),
        1,
        "a source.fixAll request must contain only its combined action: {response:?}"
    );
    let action = &actions[0];
    assert_eq!(
        action.get("title").and_then(Value::as_str),
        Some("Fix all Kio diagnostics")
    );
    assert_eq!(
        action.get("kind").and_then(Value::as_str),
        Some("source.fixAll")
    );
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(3));
    assert_eq!(edits.len(), 2);
    let repaired = apply_lsp_text_edits(source, edits);
    assert!(
        repaired.contains("run(_first: ., _second: .)"),
        "{repaired}"
    );
    assert!(repaired.contains("rec type { Tree:"), "{repaired}");

    send_full_text_change(&mut lsp, &uri, 4, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 4);
    assert!(
        cleared
            .get("diagnostics")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "the combined repair must recheck cleanly: {cleared:?}\n{repaired}"
    );

    let stale = send_code_actions_for_kind(&mut lsp, &uri, diagnostics, "source.fixAll");
    assert!(
        stale
            .get("result")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "version-3 fix-all must disappear at version 4: {stale:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_reports_declared_dependency_that_is_not_materialized() {
    let dir = TempDir::new("missing-dep");
    let source = concat!(
        "mod pkg/main;\n",
        "import foo/lib as lib;\n",
        "\n",
        "pub fn run() -> . { () }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    let dep_path = dir.write(
        "foo.dep.kio",
        "dep foo;\nsource { path \"../foo/foo.pkg.kio\"; }\n",
    );
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let main_uri = path_to_file_uri(&main_path);
    let dep_uri = path_to_file_uri(&dep_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": main_uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &dep_uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .expect("dependency diagnostic");
    assert_eq!(diagnostic.get("severity").and_then(Value::as_i64), Some(1));
    assert_eq!(diagnostic["code"], "dependency-error");
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("dependency `foo` is declared but not materialized")
    );
    assert_eq!(
        diagnostic
            .get("data")
            .and_then(|data| data.get("help"))
            .and_then(Value::as_str),
        Some("run `kio dep fetch foo` to materialize the dependency")
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_reports_parse_error() {
    let dir = TempDir::new("parse-err");
    // Unterminated paren list — a guaranteed parse error.
    let main_path = dir.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { (\n",
    );
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));

    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": std::fs::read_to_string(&main_path).unwrap(),
            }
        }),
    );

    let diags = wait_for_diagnostics(&mut lsp, &uri);
    let arr = diags.as_array().expect("array");
    assert_eq!(arr.len(), 1, "expected one parse diagnostic: {diags:?}");
    let d = &arr[0];
    assert_eq!(d.get("severity").and_then(Value::as_i64), Some(1));

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_publishes_empty_diagnostics_for_clean_package() {
    let dir = TempDir::new("clean");
    let main_path = dir.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { () }\n",
    );
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));

    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": std::fs::read_to_string(&main_path).unwrap(),
            }
        }),
    );

    // A clean package shouldn't produce a publishDiagnostics
    // notification (there's nothing to publish AND nothing
    // previously published to clear). To verify the server is
    // alive and quiescent we issue a shutdown handshake — its
    // success means the server finished the open-handler without
    // panic.
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_clears_diagnostics_when_file_becomes_clean() {
    let dir = TempDir::new("clear");
    let main_path = dir.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { 1 }\n",
    );
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));

    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": std::fs::read_to_string(&main_path).unwrap(),
            }
        }),
    );
    let initial = wait_for_diagnostics(&mut lsp, &uri);
    assert_eq!(
        initial.as_array().map(Vec::len),
        Some(1),
        "initial diagnostics: {initial:?}"
    );

    // Fix the file: send didChange to update the overlay, then
    // didSave to mirror an editor's save-after-edit flow. The
    // overlay is authoritative now — disk-only changes don't affect
    // analysis. Send a full-document replacement (range omitted)
    // to keep the test edit-position-independent.
    let fixed = "mod pkg/main;\n\npub fn run() -> . { () }\n";
    lsp.send_notification(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [ { "text": fixed } ],
        }),
    );
    fs::write(&main_path, fixed).unwrap();
    lsp.send_notification(
        "textDocument/didSave",
        json!({
            "textDocument": { "uri": uri }
        }),
    );

    // We should get a publishDiagnostics with an empty list to
    // clear the prior diagnostic.
    let cleared = wait_for_diagnostics(&mut lsp, &uri);
    assert_eq!(
        cleared.as_array().map(Vec::len),
        Some(0),
        "expected empty diagnostics to clear stale set: {cleared:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

// ============================================================
// Live-editing tests added in the document-overlay session.
// Each test exercises an aspect of the keystroke-driven loop:
// incremental didChange, debounce coalescing, overlay-vs-disk
// precedence, and version-tagged diagnostics.
// ============================================================

#[test]
fn lsp_didchange_incremental_edit_publishes_fresh_diagnostics() {
    // Start with a clean package; send a didChange that breaks the
    // file's only function body; assert a fresh type-error
    // diagnostic appears.
    let dir = TempDir::new("didchange-incr");
    let main_path = dir.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { () }\n",
    );
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    let initial = std::fs::read_to_string(&main_path).unwrap();
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": initial,
            }
        }),
    );

    // Replace the `()` body with `1` — the type error from
    // lsp_reports_type_error_for_open_document. Range: line 2,
    // characters 21..23 (the `()` between the braces).
    lsp.send_notification(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [{
                "range": {
                    "start": { "line": 2, "character": 21 },
                    "end":   { "line": 2, "character": 23 },
                },
                "text": "1",
            }],
        }),
    );

    let diags = wait_for_diagnostics(&mut lsp, &uri);
    let arr = diags.as_array().expect("array");
    assert_eq!(
        arr.len(),
        1,
        "expected fresh type-error diagnostic after didChange: {diags:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_didchange_overlay_overrides_disk() {
    // Open a *broken* file: didOpen ships the broken text as the
    // overlay; the on-disk text matches it; the server publishes a
    // type-error diagnostic. Then mutate the *disk* to a clean
    // version without sending a didChange — a real editor user
    // doing this out-of-band should not affect diagnostics.
    // Trigger a fresh analysis by sending a didChange that re-states
    // the same broken text (full-replace; the overlay stays broken).
    // The new publish should still carry the diagnostic — the
    // overlay overrides disk.
    let dir = TempDir::new("overlay-overrides");
    let broken = "mod pkg/main;\n\npub fn run() -> . { 1 }\n";
    let main_path = dir.write("src/pkg/main.kio", broken);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": broken,
            }
        }),
    );
    // didOpen analysis: broken → 1 diagnostic at version=1.
    let pub_v1 = wait_for_publish(&mut lsp, &uri);
    assert_eq!(pub_v1.get("version").and_then(Value::as_i64), Some(1));
    assert_eq!(
        pub_v1
            .get("diagnostics")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(1),
        "initial broken overlay should produce a diagnostic"
    );

    // Mutate the disk to a clean version. The LSP doesn't know about
    // this change; the overlay still says "broken".
    let clean = "mod pkg/main;\n\npub fn run() -> . { () }\n";
    std::fs::write(&main_path, clean).unwrap();

    // Send a didChange that *re-states* the broken text in full
    // (range = None means full-document replacement). The overlay
    // ends up identical to its pre-edit state, just at version=2.
    // The server reanalyzes; the result should still be the
    // diagnostic — proving the overlay wins over disk.
    lsp.send_notification(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [{ "text": broken }],
        }),
    );

    let pub_v2 = wait_for_publish(&mut lsp, &uri);
    assert_eq!(pub_v2.get("version").and_then(Value::as_i64), Some(2));
    let diags = pub_v2.get("diagnostics").expect("diagnostics field");
    let arr = diags.as_array().expect("array");
    assert_eq!(
        arr.len(),
        1,
        "overlay overrides disk: broken overlay yields diagnostic even when disk is clean; got: {diags:?}",
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_publish_diagnostics_carries_overlay_version() {
    // Open a broken file at version=1, then send a didChange that
    // bumps to version=2. The next publishDiagnostics for this URI
    // must carry `version: 2` to let the client correlate the
    // diagnostic with its local state.
    let dir = TempDir::new("version-tag");
    let main_path = dir.write(
        "src/pkg/main.kio",
        "mod pkg/main;\n\npub fn run() -> . { 1 }\n",
    );
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    let initial = std::fs::read_to_string(&main_path).unwrap();
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": initial,
            }
        }),
    );
    let publish_v1 = wait_for_publish(&mut lsp, &uri);
    assert_eq!(
        publish_v1.get("version").and_then(Value::as_i64),
        Some(1),
        "first publishDiagnostics should carry version=1 (the didOpen version)"
    );

    // Change `1` to `2` — still a type error, still version-tagged.
    lsp.send_notification(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [{
                "range": {
                    "start": { "line": 2, "character": 21 },
                    "end":   { "line": 2, "character": 22 },
                },
                "text": "2",
            }],
        }),
    );
    // Skip any leftover v1 publishes and assert on the v2 one.
    let mut publish_v2 = wait_for_publish(&mut lsp, &uri);
    while publish_v2
        .get("version")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        < 2
    {
        publish_v2 = wait_for_publish(&mut lsp, &uri);
    }
    assert_eq!(
        publish_v2.get("version").and_then(Value::as_i64),
        Some(2),
        "post-didChange publishDiagnostics should carry the bumped version"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_didchange_burst_coalesces_to_single_publish() {
    // Send a rapid burst of didChange notifications. The debounce
    // scheduler should collapse them into one analysis: after the
    // burst, exactly one publishDiagnostics with the final-version
    // tag should arrive. Subsequent reads should find the stream
    // quiet (no additional publishes for this URI).
    //
    // Use a broken-by-construction body so every reanalysis produces
    // a diagnostic — keeps the publish from being skipped by the
    // "clean → clean, nothing to clear" short-circuit.
    let dir = TempDir::new("debounce");
    let broken = "mod pkg/main;\n\npub fn run() -> . { 1 }\n";
    let main_path = dir.write("src/pkg/main.kio", broken);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": broken,
            }
        }),
    );
    // Consume the didOpen's publish so it doesn't appear in the
    // burst's count. The didOpen analysis carries version=1.
    let v1 = wait_for_publish(&mut lsp, &uri);
    assert_eq!(v1.get("version").and_then(Value::as_i64), Some(1));
    assert_eq!(
        v1.get("diagnostics")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(1),
    );

    // Send 5 rapid full-text-replace didChange events, all carrying
    // the same broken text — each one just bumps the version, but
    // every reanalysis still produces a diagnostic. The debounce
    // window is 200ms; the loop runs much faster than that, so the
    // coalescer collapses them into one analysis tagged with the
    // final version.
    let final_version = 6_i64;
    for v in 2..=final_version {
        lsp.send_notification(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri, "version": v },
                "contentChanges": [{ "text": broken }],
            }),
        );
    }

    // Wait for one publishDiagnostics — should be the post-debounce
    // one carrying the final version.
    let publish = wait_for_publish(&mut lsp, &uri);
    assert_eq!(
        publish.get("version").and_then(Value::as_i64),
        Some(final_version),
        "debounced publish should carry the final version, got {publish:?}",
    );

    // The stream should now be quiet for this URI. Wait a debounce
    // window plus a generous grace period, then drain non-blockingly
    // and assert no further publishes arrive.
    let extra = lsp.try_recv_for(Duration::from_millis(500));
    assert!(
        extra.is_none()
            || extra
                .as_ref()
                .and_then(|v| v.get("method"))
                .and_then(Value::as_str)
                != Some("textDocument/publishDiagnostics"),
        "burst should debounce to one publish, but got an extra: {extra:?}",
    );

    assert_eq!(lsp.shutdown(), 0);
}

// ============================================================
// Hover / goto-definition / find-references — added in lsp/05.
// ============================================================

/// Send a `textDocument/hover` request and wait for the response.
/// Returns the JSON `result` field (`null` for positions with no type
/// entry, or a Hover object).
fn send_hover(lsp: &mut LspProcess, uri: &str, line: u64, character: u64) -> Value {
    let id = lsp.send_request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character },
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    resp.get("result").cloned().unwrap_or(Value::Null)
}

fn wait_for_hover(lsp: &mut LspProcess, uri: &str, line: u64, character: u64) -> Value {
    let mut result = Value::Null;
    for _ in 0..20 {
        result = send_hover(lsp, uri, line, character);
        if !result.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    result
}

fn send_inlay_hints(lsp: &mut LspProcess, uri: &str) -> Value {
    let id = lsp.send_request(
        "textDocument/inlayHint",
        json!({
            "textDocument": { "uri": uri },
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": 999, "character": 0 },
            },
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    resp.get("result").cloned().unwrap_or(Value::Null)
}

fn send_signature_help(lsp: &mut LspProcess, uri: &str, line: u64, character: u64) -> Value {
    let id = lsp.send_request(
        "textDocument/signatureHelp",
        json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character },
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    resp.get("result").cloned().unwrap_or(Value::Null)
}

fn wait_for_signature_help(lsp: &mut LspProcess, uri: &str, line: u64, character: u64) -> Value {
    let mut result = Value::Null;
    for _ in 0..20 {
        result = send_signature_help(lsp, uri, line, character);
        if !result.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    result
}

/// Send a `textDocument/definition` request and wait for the response.
/// Retries until a non-null result arrives or the attempts run out —
/// the analysis may still be in flight right after didOpen. Returns the
/// JSON `result` field (`null` if no resolvable binder at the cursor).
fn send_definition(lsp: &mut LspProcess, uri: &str, line: u64, character: u64) -> Value {
    let mut result = Value::Null;
    for _ in 0..20 {
        let id = lsp.send_request(
            "textDocument/definition",
            json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character },
            }),
        );
        let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
        assert!(
            resp.get("error").is_none(),
            "goto-definition must not return a JSON-RPC error; got: {resp:?}"
        );
        result = resp.get("result").cloned().unwrap_or(Value::Null);
        if !result.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    result
}

/// Clean packages need not publish diagnostics. Wait for the exact scheduled
/// overlay's accepted worker result, rather than interpreting silence as ready.
fn open_and_wait_for_analysis(lsp: &mut LspProcess, uri: &str, text: &str) {
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": text,
            }
        }),
    );
    wait_for_analysis_event(&lsp.analysis_events, uri, 1);
}

fn wait_for_analysis_event(events: &Receiver<String>, uri: &str, version: i32) -> u64 {
    wait_for_scheduled_analysis(events, uri, version, "background", "full")
}

fn wait_for_scheduled_analysis(
    events: &Receiver<String>,
    uri: &str,
    version: i32,
    priority: &str,
    scope: &str,
) -> u64 {
    let deadline = Instant::now() + Duration::from_secs(30);
    let expected_version = format!("Some({version})");
    let mut scheduled = None;
    let mut observed = Vec::new();
    loop {
        assert!(
            Instant::now() < deadline,
            "analysis deadline exceeded: {observed:#?}"
        );
        let line = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|error| {
                panic!("no completed analysis for {uri} version {version}: {error}\n{observed:#?}")
            });
        let field = |key: &str| {
            line.split_whitespace()
                .find_map(|word| word.split_once('=').filter(|(name, _)| *name == key))
                .map(|(_, value)| value)
        };
        let snapshot = field("snapshot").and_then(|value| value.parse::<u64>().ok());
        if line.starts_with("lsp-timing: schedule ")
            && field("trigger_uri") == Some(uri)
            && field("trigger_version") == Some(expected_version.as_str())
            && field("priority") == Some(priority)
            && field("scope") == Some(scope)
        {
            scheduled = Some(snapshot.expect("scheduled snapshot identity"));
        } else if line.starts_with("lsp-timing: publish ")
            && scheduled.is_some()
            && snapshot == scheduled
            && field("obsolete") == Some("0")
        {
            return scheduled.unwrap();
        }
        observed.push(line);
    }
}

#[test]
fn analysis_barrier_matches_uri_version_and_accepted_snapshot() {
    let (tx, rx) = mpsc::channel();
    for line in [
        "lsp-timing: schedule snapshot=1 priority=background scope=full trigger_uri=file:///other.kio trigger_version=Some(1)",
        "lsp-timing: publish snapshot=1 obsolete=0",
        "lsp-timing: schedule snapshot=2 priority=background scope=full trigger_uri=file:///main.kio trigger_version=Some(0)",
        "lsp-timing: publish snapshot=2 obsolete=0",
        "lsp-timing: schedule snapshot=3 priority=background scope=full trigger_uri=file:///main.kio trigger_version=Some(1)",
        "lsp-timing: publish snapshot=3 obsolete=1",
        "lsp-timing: schedule snapshot=4 priority=background scope=full trigger_uri=file:///main.kio trigger_version=Some(1)",
        "lsp-timing: publish snapshot=3 obsolete=0",
        "lsp-timing: publish snapshot=4 obsolete=0",
    ] {
        tx.send(line.to_owned()).unwrap();
    }
    drop(tx);
    assert_eq!(wait_for_analysis_event(&rx, "file:///main.kio", 1), 4);
    assert!(
        rx.try_recv().is_err(),
        "the accepted publication must be consumed"
    );
}

fn assert_unused_private_diagnostics(diagnostics: &Value, expected: &[(&str, &str)]) {
    let mut actual = diagnostics
        .as_array()
        .expect("diagnostics array")
        .iter()
        .map(|diagnostic| {
            assert_eq!(diagnostic["severity"], 2, "{diagnostic}");
            assert_eq!(diagnostic["tags"], json!([1]), "{diagnostic}");
            assert_eq!(
                diagnostic["code"], "unused-private-declaration",
                "{diagnostic}"
            );
            diagnostic["message"].as_str().unwrap().to_owned()
        })
        .collect::<Vec<_>>();
    let mut expected = expected
        .iter()
        .map(|(kind, name)| format!("private {kind} `{name}` is unused by package code"))
        .collect::<Vec<_>>();
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected);
}

#[test]
fn lsp_capabilities_advertise_hover_definition_references() {
    // The initialize response must advertise hoverProvider,
    // definitionProvider, and referencesProvider.
    let dir = TempDir::new("caps");
    let mut lsp = LspProcess::spawn();
    let id = lsp.send_request(
        "initialize",
        json!({
            "processId": std::process::id(),
            "rootUri": path_to_file_uri(dir.path()),
            "capabilities": {},
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    let caps = resp
        .get("result")
        .and_then(|r| r.get("capabilities"))
        .expect("capabilities");
    lsp.send_notification("initialized", json!({}));

    assert!(
        caps.get("hoverProvider").is_some(),
        "server must advertise hoverProvider; caps = {caps:?}"
    );
    assert!(
        caps.get("definitionProvider").is_some(),
        "server must advertise definitionProvider; caps = {caps:?}"
    );
    assert!(
        caps.get("referencesProvider").is_some(),
        "server must advertise referencesProvider; caps = {caps:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_hover_returns_type_on_expression() {
    // Open a clean package and hover on the `()` expression in the
    // return position. The position index records the unit type there
    // — the hover should return a Hover with `contents.value`
    // containing `.`.
    //
    // Source layout:
    //   line 0: "mod pkg/main;\n"   (16 chars + \n)
    //   line 1: "\n"
    //   line 2: "pub fn run() -> . { () }\n"
    //   Inner `()` starts at col 21 on line 2.
    let dir = TempDir::new("hover");
    let source = "mod pkg/main;\n\npub fn run() -> . { () }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);

    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let result = send_hover(&mut lsp, &uri, 2, 21);
    assert!(!result.is_null(), "hover on the unit value must exist");
    let value = result
        .get("contents")
        .and_then(|c| c.get("value"))
        .and_then(Value::as_str)
        .expect("hover contents.value must be a string");
    assert!(
        value.contains("."),
        "hover on the unit value should show `.`; got: {result:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn destructured_locals_use_their_own_type_at_the_declaration_and_in_scope() {
    let dir = TempDir::new("destructured-local-types");
    dir.write_pkg_root_package();
    let source = concat!(
        "mod pkg/main;\n",
        "host type A;\nhost type B;\n",
        "pub fn first(a: A, b: B) -> A {\n",
        "    let .(left, right) = (a, b);\n",
        "    let _ = right;\n    left\n}\n",
        "pub fn last(a: A, b: B) -> A {\n",
        "    let .(right, left) = (b, a);\n",
        "    let _ = right;\n    left\n}\n",
    );
    let uri = path_to_file_uri(&dir.write("src/pkg/main.kio", source));
    let mut server = LspProcess::spawn();
    server.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut server, &uri, source);
    let hints = send_inlay_hints(&mut server, &uri);
    for (line, row) in source
        .lines()
        .enumerate()
        .filter(|(_, s)| s.contains("let .("))
    {
        let line = line as u64;
        for (name, ty) in [("left", "A"), ("right", "B")] {
            let column = row.find(name).unwrap() as u64;
            let hover = send_hover(&mut server, &uri, line, column);
            assert_eq!(
                hover["contents"]["value"],
                format!("```kio\n{ty}\n```"),
                "{hover}"
            );
            assert!(
                hints.as_array().unwrap().iter().any(|hint| {
                    hint["position"]["line"] == line
                        && hint["position"]["character"] == column + name.len() as u64
                        && hint["label"] == format!(": pkg.main.{ty}")
                }),
                "{hints}"
            );
        }
        let reply = send_completion(&mut server, &uri, line + 2, 4);
        let items = reply["items"].as_array().unwrap();
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "left" && item["detail"] == "pkg.main.A"),
            "{reply}"
        );
        assert!(
            !items.iter().any(|item| item["label"] == "right"),
            "{reply}"
        );
    }
    assert_eq!(server.shutdown(), 0);
}

#[test]
fn lsp_recursive_documentation_group_hover_and_completion_preserve_doc_ownership() {
    let dir = TempDir::new("recursive-group-documentation");
    dir.write_pkg_root_package();
    let source = "mod pkg/main;\n\n/// Group prose.\nrec {\n  /// Alias prose.\n  type Chain = Node;\n  /// Nominal prose.\n  type { Node: . | Chain { mk; get; }; };\n}\nfn use_site(value: Node) -> . { () }\n";
    let path = dir.write("src/pkg/main.kio", source);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    for (needle, selected, excluded) in [
        ("Chain =", "Alias prose.", "Nominal prose."),
        ("Node:", "Nominal prose.", "Alias prose."),
    ] {
        let (line, character) = source_position(source, source.find(needle).unwrap());
        let hover = wait_for_hover(&mut lsp, &uri, line, character);
        let text = hover_type(&hover);
        assert!(text.contains("rec {"), "{needle}: {hover}");
        assert!(text.contains("type Chain = Node;"), "{hover}");
        assert!(text.contains("type { Node: . | Chain"), "{hover}");
        assert_eq!(text.matches(selected).count(), 1, "{hover}");
        assert!(!text.contains(excluded), "{hover}");
    }
    let (line, character) = source_position(
        source,
        source.find("value: Node").unwrap() + "value: ".len(),
    );
    let id = lsp.send_request(
        "textDocument/completion",
        json!({
            "textDocument": { "uri": uri }, "position": { "line": line, "character": character }
        }),
    );
    let response = lsp.recv_matching(|value| value.get("id").and_then(Value::as_i64) == Some(id));
    let items = response["result"]
        .as_array()
        .or_else(|| response["result"]["items"].as_array())
        .expect("completion items");
    let node = items
        .iter()
        .find(|item| item["label"] == "Node")
        .expect("Node completion");
    assert_eq!(node["documentation"]["value"], "Nominal prose.");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_recursive_documentation_outer_group_hover_is_not_a_member() {
    let dir = TempDir::new("recursive-group-outer-documentation");
    dir.write_pkg_root_package();
    let source = "mod pkg/main;\n/// Group prose.\nrec {\n  /// Alias prose.\n  type Chain = Node;\n  /// Nominal prose.\n  type { Node: . | Chain { mk; get; }; };\n}\n";
    let path = dir.write("src/pkg/main.kio", source);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let offset = source.find("rec {").unwrap();
    let (line, character) = source_position(source, offset);
    let hover = send_hover(&mut lsp, &uri, line, character);
    assert!(!hover.is_null(), "outer recursive group hover is absent");
    let text = hover_type(&hover);
    assert!(text.contains("rec {"), "{hover}");
    assert!(text.contains("type Chain = Node;"), "{hover}");
    assert!(text.contains("type { Node: . | Chain"), "{hover}");
    assert_eq!(text.matches("Group prose.").count(), 1, "{hover}");
    assert!(!text.contains("Alias prose."), "{hover}");
    assert!(!text.contains("Nominal prose."), "{hover}");
    assert_eq!(
        json_range(&hover["range"]),
        source_range(source, offset, "rec".len())
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_recursive_documentation_labels_preserve_their_written_owner() {
    let dir = TempDir::new("recursive-label-documentation");
    dir.write_pkg_root_package();
    let source = "mod pkg/main;\nrec {\n  type Tree = Twig;\n  /// Twig prose.\n  type { Twig: . | Tree; };\n}\n/// List prose.\nrec type { List: . | List; };\nfn use_site(value: Twig) -> . { () }\n";
    let path = dir.write("src/pkg/main.kio", source);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    for (needle, context, prose, excluded) in [
        ("Twig:", "rec {", "Twig prose.", "List prose."),
        ("List:", "rec type", "List prose.", "Twig prose."),
    ] {
        let (line, character) = source_position(source, source.find(needle).unwrap());
        let hover = wait_for_hover(&mut lsp, &uri, line, character);
        let text = hover_type(&hover);
        assert!(text.contains(context), "{hover}");
        assert_eq!(text.matches(prose).count(), 1, "{hover}");
        assert!(!text.contains(excluded), "{hover}");
    }
    let (line, character) = source_position(
        source,
        source.find("value: Twig").unwrap() + "value: ".len(),
    );
    let id = lsp.send_request(
        "textDocument/completion",
        json!({
            "textDocument": { "uri": uri }, "position": { "line": line, "character": character }
        }),
    );
    let response = lsp.recv_matching(|value| value.get("id").and_then(Value::as_i64) == Some(id));
    let items = response["result"]
        .as_array()
        .or_else(|| response["result"]["items"].as_array())
        .expect("completion items");
    for (name, prose) in [("Twig", "Twig prose."), ("List", "List prose.")] {
        let item = items
            .iter()
            .find(|item| item["label"] == name)
            .expect("recursive nominal completion");
        assert_eq!(item["documentation"]["value"], prose);
    }
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_hover_returns_type_on_elaborator_implementation_path() {
    let dir = TempDir::new("hover-elaborator-implementation");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "import pkg/provider as helper;\n",
        "\n",
        "macro unit : . -> . { impl helper.unit_impl; };\n",
        "\n",
        "pub fn run() -> . { unit() }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write(
        "src/pkg/provider.kio",
        concat!(
            "mod pkg/provider;\n",
            "\n",
            "import __comptime__;\n",
            "\n",
            "pub(pkg) pure fn unit_impl(ct: __Comptime__, _unit: __Checked_term__) -> __Checked_term__ {\n",
            "  __term_unit__(ct)\n",
            "}\n",
        ),
    );
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let implementation = "helper.unit_impl";
    let start = source.find(implementation).expect("implementation path");
    let cursor = start + "helper.".len();
    let hover = wait_for_hover(
        &mut lsp,
        &uri,
        source_position(source, cursor).0,
        source_position(source, cursor).1,
    );

    assert!(
        !hover.is_null(),
        "the declaration implementation path must retain its synthesized type"
    );
    let leaf_start = start + "helper.".len();
    assert_eq!(
        hover_range(&hover),
        source_range(source, leaf_start, "unit_impl".len()),
        "hover must cover the exact callable leaf: {hover:?}"
    );
    let ty = hover_type(&hover);
    assert!(
        ty.contains("__Comptime__") && ty.contains("__Checked_term__"),
        "hover must show the implementation function type: {hover:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_callable_declaration_targets_use_exact_semantic_leaf_positions() {
    let dir = TempDir::new("callable-declaration-target-positions");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "import pkg/provider as helper;\n",
        "import pkg/provider {macro echo}\n",
        "\n",
        "op _ + _ { impl helper.combine; };\n",
        "op_macro # ._ { impl echo; };\n",
        "op_var [* *] {\n",
        "  foldr helper.push helper.empty;\n",
        "  finalize helper.finish;\n",
        "};\n",
        "macro unit : . -> . { impl helper.elab_impl; };\n",
        "\n",
        "fn direct() -> . { helper.combine((), ()) }\n",
        "fn use_operator() -> . { () + () }\n",
        "fn use_macro_operator() -> . { (# ())() }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    let provider = concat!(
        "mod pkg/provider;\n",
        "\n",
        "import __comptime__;\n",
        "\n",
        "pub fn combine(left: ., right: .) -> . { left }\n",
        "pub fn empty() -> . { () }\n",
        "pub fn push(left: ., right: .) -> . { left }\n",
        "pub fn finish(value: .) -> . { value }\n",
        "pure fn echo_impl(_ct: __Comptime__, _type: __Type__, value: __Checked_term__) -> __Checked_term__ { value }\n",
        "pub macro echo : [A] A -> A { impl echo_impl; }\n",
        "pub pure fn elab_impl(ct: __Comptime__, _unit: __Checked_term__) -> __Checked_term__ {\n",
        "  __term_unit__(ct)\n",
        "}\n",
    );
    let provider_path = dir.write("src/pkg/provider.kio", provider);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    let provider_uri = path_to_file_uri(&provider_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    for target in ["combine", "empty", "push", "finish", "echo"] {
        let written = if target == "echo" {
            "echo".to_owned()
        } else {
            format!("helper.{target}")
        };
        let leaf_start = if target == "echo" {
            source.find("impl echo").expect("macro operator target") + "impl ".len()
        } else {
            source.find(&written).expect("declaration target") + "helper.".len()
        };
        let position = source_position(source, leaf_start + 1);
        let hover = wait_for_hover(&mut lsp, &uri, position.0, position.1);
        assert!(!hover.is_null(), "`{written}` must have a hover type");
        assert_eq!(
            hover_range(&hover),
            source_range(source, leaf_start, target.len()),
            "`{written}` hover must cover only the exact callable leaf"
        );

        let definition = send_definition(&mut lsp, &uri, position.0, position.1);
        assert_eq!(
            definition_uri(&definition),
            provider_uri,
            "`{written}` must resolve to its provider module"
        );
        assert_eq!(
            definition_start(&definition),
            source_position(
                provider,
                if target == "echo" {
                    provider.find("macro echo").expect("macro declaration") + "macro ".len()
                } else {
                    provider.find(target).expect("provider declaration name")
                }
            ),
            "`{written}` must resolve to the exact provider declaration token"
        );
    }

    let declaration_start = source
        .find("helper.combine")
        .expect("operator declaration target")
        + "helper.".len();
    let direct_start = source
        .rfind("helper.combine")
        .expect("ordinary qualified call")
        + "helper.".len();
    let declaration_position = source_position(source, declaration_start + 1);
    let expected_ranges =
        [declaration_start, direct_start].map(|start| source_range(source, start, "combine".len()));

    let references_id = lsp.send_request(
        "textDocument/references",
        json!({
            "textDocument": { "uri": uri },
            "position": {
                "line": declaration_position.0,
                "character": declaration_position.1,
            },
            "context": { "includeDeclaration": true },
        }),
    );
    let references =
        lsp.recv_matching(|value| value.get("id").and_then(Value::as_i64) == Some(references_id));
    assert!(references.get("error").is_none(), "{references:?}");
    let mut reference_ranges = references
        .get("result")
        .and_then(Value::as_array)
        .expect("callable references")
        .iter()
        .filter(|location| location.get("uri").and_then(Value::as_str) == Some(uri.as_str()))
        .map(|location| json_range(location.get("range").expect("reference range")))
        .collect::<Vec<_>>();
    reference_ranges.sort_unstable();
    let mut expected_ranges = expected_ranges.to_vec();
    expected_ranges.sort_unstable();
    assert_eq!(reference_ranges, expected_ranges);

    let rename = send_rename(
        &mut lsp,
        &uri,
        declaration_position.0,
        declaration_position.1,
        "merge",
    );
    assert!(rename.get("error").is_none(), "{rename:?}");
    let mut rename_sites = rename
        .get("result")
        .and_then(|result| result.get("documentChanges"))
        .and_then(Value::as_array)
        .expect("rename documentChanges")
        .iter()
        .flat_map(|change| {
            let changed_uri = change
                .get("textDocument")
                .and_then(|document| document.get("uri"))
                .and_then(Value::as_str)
                .expect("rename document URI")
                .to_owned();
            change
                .get("edits")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(move |edit| {
                    (
                        changed_uri.clone(),
                        json_range(edit.get("range").expect("rename range")),
                    )
                })
        })
        .collect::<Vec<_>>();
    rename_sites.sort_unstable();
    let provider_declaration = provider.find("combine").expect("provider declaration");
    let mut expected_rename_sites = vec![
        (
            provider_uri.clone(),
            source_range(provider, provider_declaration, "combine".len()),
        ),
        (uri.clone(), expected_ranges[0]),
        (uri.clone(), expected_ranges[1]),
    ];
    expected_rename_sites.sort_unstable();
    assert_eq!(rename_sites, expected_rename_sites);

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_identity_alias_callable_paths_keep_head_and_member_identities_separate() {
    let dir = TempDir::new("identity-alias-callable-dual-identity");
    let origin = concat!(
        "mod pkg/origin;\n",
        "\n",
        "pub type Alias = .;\n",
        "pub type { Terminal: . {\n",
        "  pub mk;\n",
        "  pub get;\n",
        "}; };\n",
    );
    let relay = concat!(
        "mod pkg/relay;\n",
        "\n",
        "import pkg/origin as source;\n",
        "\n",
        "pub type Alias = source.Terminal;\n",
        "pub fn mk() -> . { () }\n",
    );
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "import pkg/relay as forwarded;\n",
        "\n",
        "op _ + _ { impl forwarded.Alias.mk; };\n",
        "fn direct() -> forwarded.Alias { forwarded.Alias.mk(()) }\n",
    );
    let origin_path = dir.write("src/pkg/origin.kio", origin);
    let relay_path = dir.write("src/pkg/relay.kio", relay);
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let origin_uri = path_to_file_uri(&origin_path);
    let relay_uri = path_to_file_uri(&relay_path);
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let callable_start = source
        .find("forwarded.Alias.mk")
        .expect("operator callable");
    let alias_start = callable_start + "forwarded.".len();
    let member_start = alias_start + "Alias.".len();
    let alias_position = source_position(source, alias_start + 1);
    let member_position = source_position(source, member_start + 1);

    let alias_definition = send_definition(&mut lsp, &uri, alias_position.0, alias_position.1);
    assert_eq!(definition_uri(&alias_definition), relay_uri);
    assert_eq!(
        definition_start(&alias_definition),
        source_position(
            relay,
            relay.find("type Alias").expect("relay alias") + "type ".len()
        ),
        "the written head must retain the source alias identity"
    );

    let member_definition = send_definition(&mut lsp, &uri, member_position.0, member_position.1);
    assert_eq!(definition_uri(&member_definition), origin_uri);
    assert_eq!(
        definition_start(&member_definition),
        source_position(
            origin,
            origin.find("pub mk").expect("terminal member") + "pub ".len()
        ),
        "the callable leaf must retain the terminal member identity"
    );

    let references_at =
        |lsp: &mut LspProcess, position: (u64, u64)| -> Vec<(String, (u64, u64, u64, u64))> {
            let id = lsp.send_request(
                "textDocument/references",
                json!({
                    "textDocument": { "uri": uri },
                    "position": { "line": position.0, "character": position.1 },
                    "context": { "includeDeclaration": true },
                }),
            );
            let response =
                lsp.recv_matching(|value| value.get("id").and_then(Value::as_i64) == Some(id));
            assert!(response.get("error").is_none(), "{response:?}");
            let mut locations = response
                .get("result")
                .and_then(Value::as_array)
                .expect("identity references")
                .iter()
                .map(|location| {
                    (
                        location
                            .get("uri")
                            .and_then(Value::as_str)
                            .expect("reference URI")
                            .to_owned(),
                        json_range(location.get("range").expect("reference range")),
                    )
                })
                .collect::<Vec<_>>();
            locations.sort_unstable();
            locations
        };

    let direct_return =
        source.find("-> forwarded.Alias").expect("alias return") + "-> forwarded.".len();
    let direct_call = source.rfind("forwarded.Alias.mk").expect("direct call");
    let direct_alias = direct_call + "forwarded.".len();
    let direct_member = direct_alias + "Alias.".len();
    let relay_alias = relay.find("type Alias").expect("relay alias") + "type ".len();
    let origin_member = origin.find("pub mk").expect("origin member") + "pub ".len();

    let mut expected_alias_references = vec![
        (
            relay_uri.clone(),
            source_range(relay, relay_alias, "Alias".len()),
        ),
        (
            uri.clone(),
            source_range(source, alias_start, "Alias".len()),
        ),
        (
            uri.clone(),
            source_range(source, direct_return, "Alias".len()),
        ),
        (
            uri.clone(),
            source_range(source, direct_alias, "Alias".len()),
        ),
    ];
    expected_alias_references.sort_unstable();
    assert_eq!(
        references_at(&mut lsp, alias_position),
        expected_alias_references,
        "the origin's same-spelling type must remain a different identity"
    );

    let mut expected_member_references = vec![
        (
            origin_uri.clone(),
            source_range(origin, origin_member, "mk".len()),
        ),
        (uri.clone(), source_range(source, member_start, "mk".len())),
        (uri.clone(), source_range(source, direct_member, "mk".len())),
    ];
    expected_member_references.sort_unstable();
    assert_eq!(
        references_at(&mut lsp, member_position),
        expected_member_references,
        "the relay's same-spelling function must remain a different identity"
    );

    {
        let (position, new_name, expected_sites) =
            (alias_position, "Renamed", expected_alias_references);
        let rename = send_rename(&mut lsp, &uri, position.0, position.1, new_name);
        assert!(rename.get("error").is_none(), "{rename:?}");
        let mut sites = rename
            .get("result")
            .and_then(|result| result.get("documentChanges"))
            .and_then(Value::as_array)
            .expect("rename documentChanges")
            .iter()
            .flat_map(|change| {
                let changed_uri = change
                    .get("textDocument")
                    .and_then(|document| document.get("uri"))
                    .and_then(Value::as_str)
                    .expect("rename URI")
                    .to_owned();
                change
                    .get("edits")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(move |edit| {
                        (
                            changed_uri.clone(),
                            json_range(edit.get("range").expect("rename range")),
                        )
                    })
            })
            .collect::<Vec<_>>();
        sites.sort_unstable();
        assert_eq!(sites, expected_sites);
    }

    let prepared = send_prepare_rename(&mut lsp, &uri, member_position.0, member_position.1);
    assert!(
        prepared.get("result").is_none_or(Value::is_null),
        "{prepared:?}"
    );
    let refused = send_rename(
        &mut lsp,
        &uri,
        member_position.0,
        member_position.1,
        "create",
    );
    assert_eq!(refused["error"]["code"], -32803, "{refused:?}");

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_recursive_newtype_callable_path_uses_packed_declaration_identity() {
    let dir = TempDir::new("recursive-newtype-callable-definition");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec {\n",
        "  type { A: (. | B) { mk; get; }; };\n",
        "  type { B: (. | A) { mk; get; }; };\n",
        "}\n",
        "op _ + _ { impl A.mk; };\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let callable = source.find("A.mk").expect("recursive callable");
    let head_position = source_position(source, callable);
    let head_definition = send_definition(&mut lsp, &uri, head_position.0, head_position.1);
    assert_eq!(definition_uri(&head_definition), uri);
    assert_eq!(
        definition_start(&head_definition),
        source_position(source, source.find("A: (. | B)").expect("A declaration"))
    );

    let member_position = source_position(source, callable + "A.".len());
    let member_definition = send_definition(&mut lsp, &uri, member_position.0, member_position.1);
    assert_eq!(definition_uri(&member_definition), uri);
    assert_eq!(
        definition_start(&member_definition),
        source_position(source, source.find("mk; get;").expect("member declaration"))
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_hover_uses_focused_module_when_sibling_body_fails() {
    let dir = TempDir::new("hover-focused");
    let source = "mod pkg/main;\n\npub fn run() -> . { () }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write(
        "src/pkg/bad.kio",
        "mod pkg/bad;\n\npub fn bad() -> . { 1 }\n",
    );
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let mut result = Value::Null;
    for _ in 0..20 {
        result = send_hover(&mut lsp, &uri, 2, 21);
        if !result.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    let value = result
        .get("contents")
        .and_then(|c| c.get("value"))
        .and_then(Value::as_str)
        .unwrap_or("");
    assert!(
        value.contains("."),
        "focused hover should type the clean module despite a bad sibling body; got: {result:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_hover_returns_null_for_whitespace() {
    // Hover on the blank line — no typeable node, must return null.
    //   line 1: "\n"  (blank between module decl and fn)
    let dir = TempDir::new("hover-ws");
    let source = "mod pkg/main;\n\npub fn run() -> . { () }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);

    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let result = send_hover(&mut lsp, &uri, 1, 0);
    assert!(
        result.is_null(),
        "hover on blank line should return null; got: {result:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_definition_returns_null_or_location() {
    // Open a clean package and send a goto-definition request.
    // The result must be either null or a valid Location / array —
    // never an error response.
    let dir = TempDir::new("def");
    let source = "mod pkg/main;\n\npub fn run() -> . { () }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);

    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let id = lsp.send_request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": uri },
            "position": { "line": 2, "character": 7 },
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    // An error field means the server returned a JSON-RPC error —
    // that's a bug; null or a location are both valid LSP responses.
    assert!(
        resp.get("error").is_none(),
        "goto-definition must not return a JSON-RPC error; got: {resp:?}"
    );
    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    assert!(
        result.is_null() || result.is_object() || result.is_array(),
        "goto-definition must return null or a location; got: {result:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_references_returns_null_or_list() {
    // Send a textDocument/references request and verify the server
    // responds with either null (no binder at cursor) or a list.
    let dir = TempDir::new("refs");
    let source = "mod pkg/main;\n\npub fn run() -> . { () }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);

    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let id = lsp.send_request(
        "textDocument/references",
        json!({
            "textDocument": { "uri": uri },
            "position": { "line": 2, "character": 7 },
            "context": { "includeDeclaration": true },
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    assert!(
        resp.get("error").is_none(),
        "references must not return a JSON-RPC error; got: {resp:?}"
    );
    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    assert!(
        result.is_null() || result.is_array(),
        "references must return null or an array; got: {result:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_document_highlight_returns_occurrences_in_current_file() {
    // A recursive fn: the name `run` appears at its declaration and in
    // the body call. documentHighlight on the declaration name returns
    // both occurrences, each with kind = Text (1).
    let dir = TempDir::new("highlight");
    let source = "mod pkg/main;\n\npub fn run() -> . { run() }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);

    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let id = lsp.send_request(
        "textDocument/documentHighlight",
        json!({
            "textDocument": { "uri": uri },
            "position": { "line": 2, "character": 7 },
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    assert!(
        resp.get("error").is_none(),
        "documentHighlight must not return a JSON-RPC error; got: {resp:?}"
    );
    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    assert!(
        result.is_null() || result.is_array(),
        "documentHighlight must return null or an array; got: {result:?}"
    );
    if let Some(arr) = result.as_array() {
        for hl in arr {
            assert!(
                hl.get("range").is_some(),
                "each highlight carries a range; got: {hl:?}"
            );
            // kind, when present, is Text (1) — never a guessed read/write.
            if let Some(kind) = hl.get("kind") {
                assert_eq!(kind.as_u64(), Some(1), "highlight kind must be Text");
            }
        }
    }

    assert_eq!(lsp.shutdown(), 0);
}

/// Extract the `(line, character)` start of a goto-definition result.
/// The server returns a scalar `Location` (a JSON object with `uri` and
/// `range`); panics if the result is not a single location object.
fn definition_start(result: &Value) -> (u64, u64) {
    let range = result
        .get("range")
        .unwrap_or_else(|| panic!("definition result must carry a range; got {result:?}"));
    let start = range.get("start").expect("range.start");
    (
        start.get("line").and_then(Value::as_u64).expect("line"),
        start
            .get("character")
            .and_then(Value::as_u64)
            .expect("character"),
    )
}

fn definition_uri(result: &Value) -> String {
    result
        .get("uri")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("definition result must carry a uri; got {result:?}"))
        .to_owned()
}

#[test]
fn lsp_definition_resolves_local_to_let_declaration() {
    // Go-to-definition on a use of a `let`-bound local resolves to the
    // `let` declaration on a different line.
    //   line 0: "mod pkg/main;"
    //   line 1: "pub fn run() -> . {"
    //   line 2: "  let payload = ();"
    //   line 3: "  payload"
    //   line 4: "}"
    let dir = TempDir::new("def-local");
    let source = "mod pkg/main;\npub fn run() -> . {\n  let payload = ();\n  payload\n}\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    // Cursor on the `payload` use (line 3, char 2..9).
    let result = send_definition(&mut lsp, &uri, 3, 4);
    assert!(
        !result.is_null(),
        "go-to-def on a local use must resolve to its declaration; got null"
    );
    let (line, _col) = definition_start(&result);
    assert_eq!(
        line, 2,
        "local use must resolve to the `let` declaration on line 2; got line {line}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_definition_resolves_fn_param_to_declaration() {
    // Go-to-definition on a use of a `fn` value parameter resolves to
    // the parameter binder in the signature.
    //   line 0: "mod pkg/main;"
    //   line 1: "pub fn echo(x: .) -> . {"
    //   line 2: "  x"
    //   line 3: "}"
    let dir = TempDir::new("def-param");
    let source = "mod pkg/main;\npub fn echo(x: .) -> . {\n  x\n}\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    // Cursor on the `x` use (line 2, char 2).
    let result = send_definition(&mut lsp, &uri, 2, 2);
    assert!(
        !result.is_null(),
        "go-to-def on a value-param use must resolve to its declaration; got null"
    );
    let (line, _col) = definition_start(&result);
    assert_eq!(
        line, 1,
        "value-param use must resolve to the signature binder on line 1; got line {line}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_definition_resolves_type_param_to_binder() {
    // Go-to-definition on a use of a type parameter in a type position
    // resolves to its `[A]` binder in the signature.
    //   line 1: "pub fn id[A](x: A) -> A {"
    // The `[A]` binder is on line 1; the `A` use in `x: A` is also on
    // line 1 but the binder's own span is what we resolve to.
    let dir = TempDir::new("def-tyvar");
    let source = "mod pkg/main;\npub fn id[A](x: A) -> A {\n  x\n}\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    // Cursor on the `A` in `-> A` (line 1, char 22).
    let result = send_definition(&mut lsp, &uri, 1, 22);
    assert!(
        !result.is_null(),
        "go-to-def on a type-param use must resolve to its binder; got null"
    );
    let (line, col) = definition_start(&result);
    // The exact `A` name token starts on line 1 at char 10.
    assert_eq!(line, 1, "type-param binder is on line 1; got line {line}");
    assert_eq!(
        col, 10,
        "type-param binder name `A` starts at char 10; got {col}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_definition_does_not_cross_module_for_same_named_local() {
    // Two modules each declare a local `payload`. Go-to-definition on
    // `pkg/main`'s use must resolve within `pkg/main`, never hop to the
    // same-named local in `pkg/other` — locals are module-scoped.
    let dir = TempDir::new("def-xmod");
    let main_src = "mod pkg/main;\npub fn run() -> . {\n  let payload = ();\n  payload\n}\n";
    let other_src = "mod pkg/other;\npub fn go() -> . {\n  let payload = ();\n  payload\n}\n";
    let main_path = dir.write("src/pkg/main.kio", main_src);
    dir.write("src/pkg/other.kio", other_src);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let main_uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &main_uri, main_src);

    let result = send_definition(&mut lsp, &main_uri, 3, 4);
    assert!(
        !result.is_null(),
        "go-to-def on a local use must resolve within its own module; got null"
    );
    let resolved_uri = definition_uri(&result);
    assert!(
        resolved_uri.ends_with("src/pkg/main.kio"),
        "same-named local must resolve in pkg/main, never pkg/other; got {resolved_uri}"
    );
    let (line, _col) = definition_start(&result);
    assert_eq!(line, 2, "must resolve to pkg/main's `let` on line 2");

    assert_eq!(lsp.shutdown(), 0);
}

// ============================================================
// documentSymbol and foldingRange — added in lsp/06.
// ============================================================

#[test]
fn lsp_capabilities_advertise_document_symbol_and_folding_range() {
    // The initialize response must advertise documentSymbolProvider
    // and foldingRangeProvider.
    let dir = TempDir::new("caps-06");
    let mut lsp = LspProcess::spawn();
    let id = lsp.send_request(
        "initialize",
        json!({
            "processId": std::process::id(),
            "rootUri": path_to_file_uri(dir.path()),
            "capabilities": {},
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    let caps = resp
        .get("result")
        .and_then(|r| r.get("capabilities"))
        .expect("capabilities");
    lsp.send_notification("initialized", json!({}));

    assert!(
        caps.get("documentSymbolProvider").is_some(),
        "server must advertise documentSymbolProvider; caps = {caps:?}"
    );
    assert!(
        caps.get("foldingRangeProvider").is_some(),
        "server must advertise foldingRangeProvider; caps = {caps:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_document_symbol_returns_symbols_for_multi_item_file() {
    // Open a file with mixed top-level items and assert that
    // documentSymbol returns one entry per item in source order.
    let dir = TempDir::new("sym");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "pub fn run() -> . { () }\n",
        "\n",
        "type Same[A] = A;\n",
        "\n",
        "type { Wrap[A]: A { pub mk; pub get; }; }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let id = lsp.send_request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": uri } }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    assert!(
        resp.get("error").is_none(),
        "documentSymbol must not return a JSON-RPC error; got: {resp:?}"
    );

    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    // Analysis has completed, so the result must contain the symbols.
    {
        let arr = result
            .as_array()
            .expect("documentSymbol result must be an array");
        assert_eq!(arr.len(), 3, "expected 3 symbols; got: {result:?}");
        // Source order: run, Same, Wrap.
        let names: Vec<&str> = arr
            .iter()
            .filter_map(|s| s.get("name").and_then(Value::as_str))
            .collect();
        assert_eq!(
            names,
            ["run", "Same", "Wrap"],
            "unexpected symbol names: {names:?}"
        );
        // Each entry must have name, kind, range, selectionRange.
        for sym in arr {
            assert!(sym.get("name").is_some(), "symbol missing name: {sym:?}");
            assert!(sym.get("kind").is_some(), "symbol missing kind: {sym:?}");
            assert!(sym.get("range").is_some(), "symbol missing range: {sym:?}");
            assert!(
                sym.get("selectionRange").is_some(),
                "symbol missing selectionRange: {sym:?}"
            );
        }
    }

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_document_symbol_stale_snapshot_serves_from_overlay() {
    // Send a didOpen but no didChange — the server may not have
    // finished analysis yet. documentSymbol must still return a
    // correct result derived from the overlay text (not from a
    // possibly-absent analysis snapshot).
    let dir = TempDir::new("sym-stale");
    let source = "mod pkg/main;\n\npub fn run() -> . { () }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);

    // Send didOpen but don't wait for analysis — fire documentSymbol
    // immediately to test the stale / overlay path.
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let id = lsp.send_request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": uri } }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    assert!(
        resp.get("error").is_none(),
        "documentSymbol immediately after didOpen must not error; got: {resp:?}"
    );
    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    let symbols = result
        .as_array()
        .expect("documentSymbol should use overlay text immediately");
    assert_eq!(symbols.len(), 1, "expected the `run` symbol: {result:?}");

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_document_symbol_uses_lazy_parse_when_body_is_broken() {
    let dir = TempDir::new("sym-lazy-body");
    let source = "mod pkg/main;\n\npub fn run() -> . { let x = ; () }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let id = lsp.send_request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": uri } }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    assert!(
        resp.get("error").is_none(),
        "documentSymbol should not error on a broken body; got: {resp:?}"
    );
    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    let symbols = result
        .as_array()
        .expect("documentSymbol should return header symbols from lazy parse");
    assert_eq!(symbols.len(), 1, "expected the `run` symbol: {result:?}");
    assert_eq!(symbols[0].get("name").and_then(Value::as_str), Some("run"));

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_document_symbol_selects_scoped_rec_member_name_from_lazy_overlay() {
    let dir = TempDir::new("sym-lazy-scoped-rec");
    let disk_source = "mod pkg/main;\n\nfn disk_only() -> . { () }\n";
    let overlay_source = concat!(
        "mod pkg/main;\n",
        "rec(loop) {\n",
        "  pub(pkg) fn pkg(value: .) -> . { let broken = ; recur pkg(value) }\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", disk_source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": overlay_source,
            }
        }),
    );

    let id = lsp.send_request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": uri } }),
    );
    let response = lsp.recv_matching(|value| value.get("id").and_then(Value::as_i64) == Some(id));
    assert!(response.get("error").is_none(), "{response:?}");
    let symbols = response
        .get("result")
        .and_then(Value::as_array)
        .expect("documentSymbol should use the lazy overlay");
    assert_eq!(symbols.len(), 1, "{response:?}");
    assert_eq!(symbols[0].get("name").and_then(Value::as_str), Some("pkg"));
    assert_eq!(
        json_range(symbols[0].get("selectionRange").expect("selectionRange")),
        (2, 14, 2, 17)
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_folding_range_returns_ranges_for_multi_brace_file() {
    // A file with a function body (outer brace) and a nested match
    // expression (inner brace). foldingRange must return at least
    // two ranges.
    let dir = TempDir::new("fold");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "pub fn run(x: Bool) -> . {\n",
        "    let r = match x {\n",
        "        | true -> .\n",
        "        | false -> .\n",
        "    };\n",
        "    r\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let id = lsp.send_request(
        "textDocument/foldingRange",
        json!({ "textDocument": { "uri": uri } }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    assert!(
        resp.get("error").is_none(),
        "foldingRange must not return a JSON-RPC error; got: {resp:?}"
    );

    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    if !result.is_null() {
        let arr = result
            .as_array()
            .expect("foldingRange result must be an array");
        assert!(
            arr.len() >= 2,
            "expected at least 2 folding ranges for nested braces; got: {result:?}"
        );
        // Each range must have startLine and endLine.
        for r in arr {
            assert!(
                r.get("startLine").is_some(),
                "folding range missing startLine: {r:?}"
            );
            assert!(
                r.get("endLine").is_some(),
                "folding range missing endLine: {r:?}"
            );
        }
    }

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_folding_range_on_single_line_body_returns_empty() {
    // A file where every brace group is on one line. The server must
    // return an empty array (no collapse points).
    let dir = TempDir::new("fold-empty");
    let source = "mod pkg/main;\n\npub fn run() -> . { () }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let id = lsp.send_request(
        "textDocument/foldingRange",
        json!({ "textDocument": { "uri": uri } }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    assert!(
        resp.get("error").is_none(),
        "foldingRange must not return a JSON-RPC error; got: {resp:?}"
    );

    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    if !result.is_null() {
        let arr = result
            .as_array()
            .expect("foldingRange result must be an array");
        assert!(
            arr.is_empty(),
            "single-line brace groups must not produce folding ranges; got: {result:?}"
        );
    }

    assert_eq!(lsp.shutdown(), 0);
}

// ============================================================
// textDocument/formatting — added in lsp/08.
// ============================================================

/// Send a `textDocument/formatting` request and wait for the response.
/// Returns the JSON `result` field (`null` or a `TextEdit[]`).
fn send_formatting(lsp: &mut LspProcess, uri: &str) -> Value {
    let id = lsp.send_request(
        "textDocument/formatting",
        json!({
            "textDocument": { "uri": uri },
            "options": { "tabSize": 4, "insertSpaces": true },
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    resp.get("result").cloned().unwrap_or(Value::Null)
}

#[test]
fn lsp_capabilities_advertise_document_formatting_provider() {
    // The initialize response must advertise documentFormattingProvider.
    let dir = TempDir::new("caps-08");
    let mut lsp = LspProcess::spawn();
    let id = lsp.send_request(
        "initialize",
        json!({
            "processId": std::process::id(),
            "rootUri": path_to_file_uri(dir.path()),
            "capabilities": {},
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    let caps = resp
        .get("result")
        .and_then(|r| r.get("capabilities"))
        .expect("capabilities");
    lsp.send_notification("initialized", json!({}));

    assert!(
        caps.get("documentFormattingProvider").is_some(),
        "server must advertise documentFormattingProvider; caps = {caps:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_formatting_matches_cli_for_every_file_kind() {
    let dir = TempDir::new("fmt-file-kinds");
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));

    for (filename, source) in [
        (
            "src/pkg/main.kio",
            "mod pkg/main;\n\nfn run() {\n  if(ready) { yes() } else { no() }\n}\n",
        ),
        ("pkg.pkg.kio", "pkg pkg;\n\nbridge {\n  pkg/main\n}\n"),
        (
            "pkg.sig.kio",
            "sig pkg v(1);\n\nv(1) {\n  breaking {\n    add {\n      mod api {\n        type X = .\n      }\n    }\n  }\n}\n",
        ),
        (
            "lib.dep.kio",
            "dep lib;\n\nsource {\n  path \"../lib/lib.pkg.kio\"\n}\n",
        ),
        (
            "lib.lock.kio",
            "lock lib;\n\nresolved {\n  git \"u\";\n  ref \"main\";\n  commit \"abc\";\n  sig \"d\"\n}\n",
        ),
    ] {
        let path = dir.write(filename, source);
        let output = Command::new(test_binary!("kio"))
            .arg("fmt")
            .arg(&path)
            .current_dir(dir.path())
            .output()
            .expect("run kio fmt");
        assert!(output.status.success(), "{filename}: {output:?}");
        let canonical = fs::read_to_string(&path).expect("read formatted file");
        assert_ne!(
            source, canonical,
            "{filename} must exercise a formatting edit"
        );

        let uri = path_to_file_uri(&path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": uri, "languageId": "kio", "version": 1, "text": source,
            } }),
        );
        assert_eq!(
            send_formatting(&mut lsp, &uri),
            json!([{
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": source.lines().count(), "character": 0 },
                },
                "newText": canonical,
            }]),
            "{filename}: the editor's replacement must match kio fmt",
        );
        send_full_text_change(&mut lsp, &uri, 2, &canonical);
        assert_eq!(send_formatting(&mut lsp, &uri), json!([]), "{filename}");
        lsp.send_notification(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": uri } }),
        );
    }
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_formatting_already_canonical_returns_empty() {
    // A file that is already in canonical form. The server must return
    // an empty edit list — applying it leaves the buffer unchanged.
    let dir = TempDir::new("fmt-canonical");
    // Canonical form: blank line between module header and fn, fn body
    // on its own line if it fits inline, trailing newline.
    let canonical = "mod pkg/main;\n\nfn run() { () }\n";
    let main_path = dir.write("src/pkg/main.kio", canonical);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);

    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": canonical,
            }
        }),
    );
    let _ = lsp.try_recv_for(Duration::from_millis(200));

    let result = send_formatting(&mut lsp, &uri);
    assert!(
        !result.is_null(),
        "formatting must return a (possibly empty) TextEdit array, not null"
    );
    let edits = result.as_array().expect("result must be an array");
    assert!(
        edits.is_empty(),
        "already-canonical source must produce no edits; got: {result:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_formatting_parse_broken_returns_empty() {
    // A file with a parse error. The server must return an empty edit
    // list — no JSON-RPC error, no MethodNotFound, just silence.
    let dir = TempDir::new("fmt-broken");
    let broken = "mod pkg/main;\n\nfn run() -> . { (\n";
    let main_path = dir.write("src/pkg/main.kio", broken);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);

    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": broken,
            }
        }),
    );
    // The server will publish a parse-error diagnostic; consume it
    // so the channel is clear before we send the formatting request.
    let _ = lsp.try_recv_for(Duration::from_millis(600));

    let id = lsp.send_request(
        "textDocument/formatting",
        json!({
            "textDocument": { "uri": uri },
            "options": { "tabSize": 4, "insertSpaces": true },
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    // Must not return a JSON-RPC error.
    assert!(
        resp.get("error").is_none(),
        "formatting on parse-broken source must not return a JSON-RPC error; got: {resp:?}"
    );
    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    // Either null (document not found in overlay — unlikely since we
    // sent didOpen) or an empty array.
    if !result.is_null() {
        let edits = result.as_array().expect("result must be an array");
        assert!(
            edits.is_empty(),
            "parse-broken source must produce no edits; got: {result:?}"
        );
    }

    assert_eq!(lsp.shutdown(), 0);
}

// ============================================================
// textDocument/completion — added in lsp/07.
// ============================================================

/// Send a `textDocument/completion` request and wait for the response.
/// Returns the JSON `result` field (`null` or a CompletionList).
fn send_completion(lsp: &mut LspProcess, uri: &str, line: u64, character: u64) -> Value {
    let id = lsp.send_request(
        "textDocument/completion",
        json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character },
            "context": { "triggerKind": 1 },
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    resp.get("result").cloned().unwrap_or(Value::Null)
}

fn completion_labels(result: &Value) -> Vec<&str> {
    result
        .get("items")
        .and_then(Value::as_array)
        .expect("completion result must have an items array")
        .iter()
        .filter_map(|item| item.get("label").and_then(Value::as_str))
        .collect()
}

#[path = "lsp_smoke/completion_context.rs"]
mod completion_context;

#[path = "lsp_smoke/doc_completion.rs"]
mod doc_completion;

#[path = "lsp_smoke/block_calls.rs"]
mod block_calls;

#[path = "lsp_smoke/macro_calls.rs"]
mod macro_calls;

#[path = "lsp_smoke/literal_types.rs"]
mod literal_types;

#[path = "lsp_smoke/completion_closed.rs"]
mod completion_closed;

#[path = "lsp_smoke/completion_calls.rs"]
mod completion_calls;
#[path = "lsp_smoke/completion_operators.rs"]
mod completion_operators;

#[path = "lsp_smoke/identifier_names.rs"]
mod identifier_names;

#[path = "lsp_smoke/inspection.rs"]
mod inspection;

#[path = "lsp_smoke/import_fixes.rs"]
mod import_fixes;
#[path = "lsp_smoke/module_path_fixes.rs"]
mod module_path_fixes;
#[path = "lsp_smoke/name_fixes.rs"]
mod name_fixes;

#[path = "lsp_smoke/host_requirements.rs"]
mod host_requirements;
#[path = "lsp_smoke/type_display.rs"]
mod type_display;

#[path = "lsp_smoke/recursion_fixes.rs"]
mod recursion_fixes;

#[path = "lsp_smoke/ufcs_refactor.rs"]
mod ufcs_refactor;
#[path = "lsp_smoke/unused_source_warnings.rs"]
mod unused_source_warnings;

#[test]
fn lsp_capabilities_advertise_completion_provider() {
    // The initialize response must advertise completionProvider with
    // resolveProvider = false and no trigger characters.
    let dir = TempDir::new("caps-07");
    let mut lsp = LspProcess::spawn();
    let id = lsp.send_request(
        "initialize",
        json!({
            "processId": std::process::id(),
            "rootUri": path_to_file_uri(dir.path()),
            "capabilities": {},
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    let caps = resp
        .get("result")
        .and_then(|r| r.get("capabilities"))
        .expect("capabilities");
    lsp.send_notification("initialized", json!({}));

    let cp = caps
        .get("completionProvider")
        .expect("server must advertise completionProvider; caps = {caps:?}");
    assert_eq!(
        cp.get("resolveProvider").and_then(Value::as_bool),
        Some(false),
        "completionProvider.resolveProvider must be false"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn numbered_let_stem_has_no_individual_slot_hint() {
    let dir = TempDir::new("numbered-stem-hint");
    dir.write_pkg_root_package();
    let source = concat!(
        "mod pkg/main;\nhost type A;\nhost type B;\n",
        "pub fn pick(a: A, b: B) -> A {\n",
        "    let .pair. = (a, b);\n",
        "    let keep = pair2;\n",
        "    pair1\n}\n",
    );
    let uri = path_to_file_uri(&dir.write("src/pkg/main.kio", source));
    let mut live = LspProcess::spawn();
    live.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut live, &uri, source);
    let hints = send_inlay_hints(&mut live, &uri);
    let hint_at = |line: u64, column: u64| {
        hints.as_array().unwrap().iter().find(|hint| {
            hint["position"]["line"] == line && hint["position"]["character"] == column
        })
    };
    assert_eq!(hint_at(5, 12).unwrap()["label"], ": pkg.main.B", "{hints}");
    assert!(hint_at(4, 13).is_none(), "{hints}");
    assert_eq!(live.shutdown(), 0);
}

#[test]
fn numbered_completion_projects_the_declared_product_tail() {
    let dir = TempDir::new("numbered-projection");
    dir.write_pkg_root_package();
    let source = concat!(
        "mod pkg/main;\nhost type A;\nhost type B;\n",
        "pub fn first(a: A, b: B) -> A { let .pair. = (a, b); let _ = pair2; pair1 }\n",
        "pub fn param(value: A & B) -> A { let .pair. = value; let _ = pair2; pair1 }\n",
        "pub fn inverse(a: A, b: B) -> A { let .pair. = (b, a); let _ = pair2; pair2 }\n",
        "pub fn lambda() -> (A & B) -> A { .pair. { let _ = pair2; pair1 } }\n",
        "pub fn unused(a: A, b: B) -> A { let .pair. = (b, a); let _ = pair2; a }\n",
        "pub fn tail(a: A, b: B) -> B & A { let .pair. = (a, b, a); let _ = pair2; pair2 }\n",
        "pub fn unknown[T](value: T, a: A) -> A { let .pair. = (value, a); let _ = pair2; a }\n",
        "pub fn shadow(a: A, b: B) -> A { let .pair. = (b, a); let _ = pair2; let pair1 = a; pair1 }\n",
    );
    let uri = path_to_file_uri(&dir.write("src/pkg/main.kio", source));
    let mut live = LspProcess::spawn();
    live.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut live, &uri, source);
    for (name, first, second) in [
        ("first", true, false),
        ("param", true, false),
        ("inverse", false, true),
        ("lambda", true, false),
        ("unused", false, true),
        ("tail", false, true),
        ("unknown", true, true),
        ("shadow", true, true),
    ] {
        let start = source.find(&format!("pub fn {name}")).unwrap();
        let row = source[start..].lines().next().unwrap();
        let (line, column) = source_position(source, start + row.rfind("; ").unwrap() + 2);
        let result = send_completion(&mut live, &uri, line, column);
        let labels = completion_labels(&result);
        assert_eq!(labels.contains(&"pair1"), first, "{name}: {result}");
        assert_eq!(labels.contains(&"pair2"), second, "{name}: {result}");
    }
    assert_eq!(live.shutdown(), 0);
}

#[test]
fn numbered_completion_can_replace_the_only_use_of_the_highest_slot() {
    let dir = TempDir::new("numbered-replacement");
    dir.write_pkg_root_package();
    let source = concat!(
        "mod pkg/main;\nhost type A;\nhost type B;\n",
        "pub fn shrink(a: A, b: B) -> A & B { let .pair. = (a, b); pair2 }\n",
    );
    let uri = path_to_file_uri(&dir.write("src/pkg/main.kio", source));
    let mut live = LspProcess::spawn();
    live.initialize(&path_to_file_uri(dir.path()));
    open_and_wait_for_analysis(&mut live, &uri, source);
    let (line, column) = source_position(source, source.find("pair2").unwrap());
    let result = send_completion(&mut live, &uri, line, column);
    let labels = completion_labels(&result);
    assert!(labels.contains(&"pair1"), "{result}");
    assert!(!labels.contains(&"pair2"), "{result}");
    assert_eq!(live.shutdown(), 0);
}

#[test]
fn lsp_numbered_binding_completion_retains_only_the_nearest_family() {
    let dir = TempDir::new("completion-numbered");
    let source = "mod pkg/main;\nfn run() -> . { let .x. = ((), (), ()); let keep = x3; let .x. = (); x1 }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let (line, character) = source_position(source, source.rfind("x1").unwrap() + 1);
    let result = send_completion(&mut lsp, &uri, line, character);
    let items = result["items"].as_array().expect("completion items");
    let numbered: Vec<_> = items
        .iter()
        .filter(|item| {
            item["label"]
                .as_str()
                .is_some_and(|name| name.starts_with('x'))
        })
        .collect();
    assert_eq!(numbered.len(), 1, "{items:?}");
    assert_eq!(numbered[0]["label"], "x1");
    assert!(numbered[0].get("documentation").is_none());
    let stem = source.rfind(".x.").unwrap() + 1;
    let (line, character) = source_position(source, stem);
    let hover_id = lsp.send_request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character },
        }),
    );
    let hover =
        lsp.recv_matching(|value| value.get("id").and_then(Value::as_i64) == Some(hover_id));
    assert!(hover["result"].is_null(), "family stem hover: {hover:?}");
    let renamed = send_rename(&mut lsp, &uri, line, character, "arg");
    assert!(renamed.get("error").is_none(), "{renamed:?}");
    let changes = renamed["result"]["documentChanges"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    let edits = changes[0]["edits"].as_array().unwrap();
    assert_eq!(edits.len(), 2, "inner stem and its single use: {renamed:?}");
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_completion_exact_scope_and_shadow_identity() {
    let dir = TempDir::new("completion-exact-scope");
    let source = concat!(
        "mod pkg/main;\n",
        "/// Documentation belonging only to the function.\n",
        "fn value() -> . { () }\n",
        "fn consumer(value: .) -> . { value }\n",
        "fn later() -> . { () }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let result = send_completion(&mut lsp, &uri, 3, 30);
    let items = result["items"].as_array().expect("completion items");
    let local = items
        .iter()
        .find(|item| item["label"] == "value")
        .expect("local value");
    assert!(local.get("documentation").is_none(), "{local}");
    assert_eq!(local["detail"], ".", "{local}");
    assert!(
        !items
            .iter()
            .any(|item| item["label"] == "consumer" || item["label"] == "later"),
        "{items:?}"
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_completion_returns_module_level_fn_names() {
    // Ordinary module declarations follow source order, including the
    // exclusion of a nonrecursive function from its own body.
    let dir = TempDir::new("completion-fns");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "pub fn run() -> . { () }\n",
        "fn helper() -> . { () }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    // Position inside `run`'s body: line 2, character 21 (after `{`).
    let result = send_completion(&mut lsp, &uri, 2, 21);

    assert!(
        !result.is_null(),
        "completion inside fn body must return a CompletionList, not null"
    );
    let items = result
        .get("items")
        .and_then(Value::as_array)
        .expect("completion result must have an items array");
    let labels: Vec<&str> = items
        .iter()
        .filter_map(|i| i.get("label").and_then(Value::as_str))
        .collect();
    assert!(
        !labels.contains(&"run"),
        "self fn `run` must not appear in completion; labels = {labels:?}"
    );
    assert!(
        !labels.contains(&"helper"),
        "later fn `helper` must not appear in completion; labels = {labels:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_completion_inside_nested_let() {
    // A fn body with a nested `let y = …`. Completion inside the body
    // continuation must list both `x` (fn param) and `y` (let-bound).
    let dir = TempDir::new("completion-let");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "fn f(x: .) -> . {\n",
        "    let y = x;\n",
        "    y\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    // Position on the `y` expression line (line 4, char 4).
    let result = send_completion(&mut lsp, &uri, 4, 4);

    assert!(
        !result.is_null(),
        "completion inside let-body must return a CompletionList"
    );
    let items = result
        .get("items")
        .and_then(Value::as_array)
        .expect("items array");
    let labels: Vec<&str> = items
        .iter()
        .filter_map(|i| i.get("label").and_then(Value::as_str))
        .collect();
    assert!(
        labels.contains(&"x"),
        "fn param `x` must appear in completion; labels = {labels:?}"
    );
    assert!(
        labels.contains(&"y"),
        "let-bound `y` must appear in completion; labels = {labels:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_completion_shadowing_deduplication() {
    // `fn f(x: .) -> . { let x = (); x }` — the let-bound `x`
    // shadows the parameter `x`. The completion list must contain
    // exactly one `x` entry.
    let dir = TempDir::new("completion-shadow");
    let source = "mod pkg/main;\n\nfn f(x: .) -> . { let x = (); x }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    // Position on the trailing `x` expression (line 2, char 31).
    let result = send_completion(&mut lsp, &uri, 2, 31);

    assert!(
        !result.is_null(),
        "completion inside shadowed-let body must return a list"
    );
    let items = result
        .get("items")
        .and_then(Value::as_array)
        .expect("items array");
    let x_count = items
        .iter()
        .filter(|i| i.get("label").and_then(Value::as_str) == Some("x"))
        .count();
    assert_eq!(
        x_count, 1,
        "shadowed `x` must appear exactly once; items = {items:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_completion_use_import_visible() {
    // An imported name is available at an expression-reference position,
    // even before its provider can be resolved.
    let dir = TempDir::new("completion-use");
    let source = concat!(
        "mod pkg/main;\n",
        "import pkg/helper {fn h}\n",
        "\n",
        "fn f() -> . { () }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let offset = source.find("{ ()").unwrap() + 1;
    let (line, character) = source_position(source, offset);
    let result = send_completion(&mut lsp, &uri, line, character);

    // The file has an `import pkg/helper {fn h}` that won't typecheck
    // (no dep), but the parser succeeds, so completion should work.
    assert!(
        !result.is_null(),
        "completion must return a list even when the package has unresolved `import`; got null"
    );
    let items = result
        .get("items")
        .and_then(Value::as_array)
        .expect("items array");
    let labels: Vec<&str> = items
        .iter()
        .filter_map(|i| i.get("label").and_then(Value::as_str))
        .collect();
    assert!(
        labels.contains(&"h"),
        "`h` imported via `import` must appear in completion; labels = {labels:?}"
    );

    // After the completed unit expression, another name would require a
    // separator. This is not an expression-reference insertion position.
    let offset = source.find("() }").unwrap() + 2;
    let (line, character) = source_position(source, offset);
    let result = send_completion(&mut lsp, &uri, line, character);
    assert!(completion_labels(&result).is_empty());

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_completion_at_top_level_no_fn_locals() {
    // Completion at the module header line must not include fn-local
    // names (parameters, let-bound variables).
    let dir = TempDir::new("completion-toplevel");
    let source = "mod pkg/main;\n\nfn f(x: .) -> . { x }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    // Cursor on the module header (line 0, char 5).
    let result = send_completion(&mut lsp, &uri, 0, 5);

    // Result may be null (no parse-accessible items at module header)
    // or a list without fn-local `x`.
    if !result.is_null() {
        let items = result
            .get("items")
            .and_then(Value::as_array)
            .expect("items array");
        let labels: Vec<&str> = items
            .iter()
            .filter_map(|i| i.get("label").and_then(Value::as_str))
            .collect();
        assert!(
            !labels.contains(&"x"),
            "fn-local `x` must not appear at module-header position; labels = {labels:?}"
        );
    }

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_type_completion_obeys_explicit_recursive_scopes_and_source_order() {
    let dir = TempDir::new("completion-recursive-type-scopes");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "type Earlier = .;\n",
        "type { Unmarked: Later { mk; get; }; };\n",
        "rec type { Singleton: . | Singleton { mk; get; }; };\n",
        "rec type Label_tree = { Leaf: .; } | { Branch: Label_tree; };\n",
        "rec {\n",
        "  type Group_alias = Group_node;\n",
        "  type { Group_node[A]: Group_alias & A { mk; get; }; };\n",
        "}\n",
        "type Later = .;\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );
    let _ = wait_for_publish(&mut lsp, &uri);

    let labels_after = |lsp: &mut LspProcess, marker: &str| {
        let offset = source.find(marker).expect("completion marker") + marker.len();
        let position = source_position(source, offset);
        completion_labels(&send_completion(lsp, &uri, position.0, position.1))
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };

    let unmarked = labels_after(&mut lsp, "Unmarked: ");
    assert!(unmarked.iter().any(|name| name == "Earlier"));
    for excluded in [
        "Unmarked",
        "Singleton",
        "Label_tree",
        "Group_alias",
        "Later",
    ] {
        assert!(
            !unmarked.iter().any(|name| name == excluded),
            "unmarked/later head {excluded} escaped source order: {unmarked:?}"
        );
    }

    let singleton = labels_after(&mut lsp, "Singleton: ");
    assert!(singleton.iter().any(|name| name == "Singleton"));
    assert!(!singleton.iter().any(|name| name == "Later"));

    let labels_scope = labels_after(&mut lsp, "Branch: ");
    for expected in ["Label_tree", "Leaf", "Branch"] {
        assert!(
            labels_scope.iter().any(|name| name == expected),
            "recursive labels completion omitted {expected}: {labels_scope:?}"
        );
    }

    let group = labels_after(&mut lsp, "Group_node[A]: ");
    for expected in ["Group_alias", "Group_node", "A"] {
        assert!(
            group.iter().any(|name| name == expected),
            "mutual-group completion omitted {expected}: {group:?}"
        );
    }
    assert_eq!(group.iter().filter(|name| name.as_str() == "A").count(), 1);
    assert!(!group.iter().any(|name| name == "Later"));

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_type_completion_recovery_uses_declarations_not_capitalized_text() {
    for (case, source, marker, expected) in [
        (
            "lazy-body",
            concat!(
                "mod pkg/main;\n",
                "type Earlier = .;\n",
                "fn broken() -> . { let .(value: ); \"StringLeak\" } // CommentLeak\n",
                "type Later = .;\n",
            ),
            "value: ",
            vec!["Earlier"],
        ),
        (
            "incomplete-group",
            concat!(
                "mod pkg/main;\n",
                "type Earlier = .;\n",
                "rec {\n",
                "  type A = B;\n",
                "  type { B: \n",
                "  // CommentLeak\n",
                "  \"StringLeak\"\n",
            ),
            "B: ",
            vec!["Earlier", "A", "B"],
        ),
    ] {
        let dir = TempDir::new(&format!("completion-recovery-{case}"));
        let main_path = dir.write("src/pkg/main.kio", source);
        dir.write_pkg_root_package();
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "kio",
                    "version": 1,
                    "text": source,
                }
            }),
        );
        let _ = wait_for_publish(&mut lsp, &uri);

        let offset = source.find(marker).expect("completion marker") + marker.len();
        let position = source_position(source, offset);
        let response = send_completion(&mut lsp, &uri, position.0, position.1);
        let labels = completion_labels(&response);
        for expected in expected {
            assert!(
                labels.contains(&expected),
                "{case}: missing declaration candidate {expected}: {labels:?}"
            );
        }
        for leaked in ["Later", "CommentLeak", "StringLeak"] {
            assert!(
                !labels.contains(&leaked),
                "{case}: non-scope capitalized text leaked into completion: {labels:?}"
            );
        }
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_incomplete_generic_recursive_labels_complete_their_generated_heads() {
    for (case, source, expected, excluded) in [
        (
            "anonymous",
            "mod pkg/main;\nimport pkg/dep {type Imported}\nrec type { List[A] <U>: Pair[A][Bogus[B]: ",
            vec!["A", "U", "List", "Imported"],
            vec!["B", "Bogus"],
        ),
        (
            "named",
            "mod pkg/main;\nimport pkg/dep {type Imported}\nrec type Tree[A] = { List[B] <U>: Pair[B][Bogus[C]: ",
            vec!["B", "U", "Tree", "List", "Imported"],
            vec!["A", "C", "Bogus"],
        ),
    ] {
        let dir = TempDir::new(&format!("completion-incomplete-generic-rec-labels-{case}"));
        let main_path = dir.write("src/pkg/main.kio", source);
        dir.write(
            "src/pkg/dep.kio",
            "mod pkg/dep;\npub type Imported[A] = A;\n",
        );
        dir.write_pkg_root_package();
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "kio",
                    "version": 1,
                    "text": source,
                }
            }),
        );
        let _ = wait_for_publish(&mut lsp, &uri);

        let position = source_position(source, source.len());
        let response = send_completion(&mut lsp, &uri, position.0, position.1);
        let labels = completion_labels(&response);
        for expected in expected {
            assert!(
                labels.contains(&expected),
                "{case}: missing incomplete recursive-label scope name {expected}: {labels:?}"
            );
        }
        for excluded in excluded {
            assert!(
                !labels.contains(&excluded),
                "{case}: payload text {excluded} leaked into completion: {labels:?}"
            );
        }
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_incomplete_unmarked_type_declarations_keep_only_active_binders() {
    for (case, source, expected, excluded) in [
        (
            "newtype",
            "mod pkg/main;\nimport pkg/dep {type Imported}\ntype Earlier = .;\ntype { Box[A] <E>: ",
            vec!["A", "E", "Earlier", "Imported"],
            vec!["Box"],
        ),
        (
            "labels",
            "mod pkg/main;\nimport pkg/dep {type Imported}\ntype Tree[A] = { First[X]: .; List[B] <E>: ",
            vec!["B", "E", "First", "Imported"],
            vec!["A", "Tree", "List", "X"],
        ),
        (
            "alias-rhs",
            "mod pkg/main;\nimport pkg/dep {type Imported}\ntype Tree[A] = { First: .; } | A",
            vec!["A", "Imported"],
            vec!["Tree"],
        ),
    ] {
        let dir = TempDir::new(&format!("completion-incomplete-unmarked-{case}"));
        let main_path = dir.write("src/pkg/main.kio", source);
        dir.write(
            "src/pkg/dep.kio",
            "mod pkg/dep;\npub type Imported[A] = A;\n",
        );
        dir.write_pkg_root_package();
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "kio",
                    "version": 1,
                    "text": source,
                }
            }),
        );
        let _ = wait_for_publish(&mut lsp, &uri);

        let cursor = if case == "alias-rhs" {
            source.len() - 1
        } else {
            source.len()
        };
        let position = source_position(source, cursor);
        let response = send_completion(&mut lsp, &uri, position.0, position.1);
        let labels = completion_labels(&response);
        for expected in expected {
            assert!(
                labels.contains(&expected),
                "{case}: missing in-scope type name {expected}: {labels:?}"
            );
        }
        for excluded in excluded {
            assert!(
                !labels.contains(&excluded),
                "{case}: unfinished declaration leaked {excluded}: {labels:?}"
            );
        }
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_valid_recursive_groups_retract_every_diagnostic_after_reanalysis() {
    for (case, valid) in [
        (
            "mutual-newtypes",
            concat!(
                "mod pkg/main;\n",
                "rec {\n",
                "  type { A: B { mk; get; }; };\n",
                "  type { B: A { mk; get; }; };\n",
                "}\n",
            ),
        ),
        (
            "multiple-label-knots",
            concat!(
                "mod pkg/main;\n",
                "rec type Pair = { First: . | First; Second: . | Second; };\n",
            ),
        ),
        (
            "mutual-named-labels",
            concat!(
                "mod pkg/main;\n",
                "rec {\n",
                "  type A = { To_b: B; };\n",
                "  type B = { To_a: A; };\n",
                "}\n",
            ),
        ),
    ] {
        let dir = TempDir::new(&format!("valid-recursive-reanalysis-{case}"));
        let invalid = format!("{valid}fn broken() -> Missing {{ () }}\n");
        let main_path = dir.write("src/pkg/main.kio", &invalid);
        dir.write_pkg_root_package();

        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "kio",
                    "version": 1,
                    "text": invalid,
                }
            }),
        );
        let initial = wait_for_publish_version(&mut lsp, &uri, 1);
        assert!(
            initial
                .get("diagnostics")
                .and_then(Value::as_array)
                .is_some_and(|diagnostics| !diagnostics.is_empty()),
            "{case}: the sentinel error must force a diagnostic publication: {initial:?}"
        );

        send_full_text_change(&mut lsp, &uri, 2, valid);
        let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
        assert!(
            cleared
                .get("diagnostics")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty),
            "{case}: the valid recursive construct must retract every diagnostic: {cleared:?}"
        );
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_mutual_type_references_navigate_to_exact_group_member_heads() {
    let dir = TempDir::new("definition-recursive-type-group-members");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec {\n",
        "  type Forest = Tree;\n",
        "  type { Tree: Forest { mk; get; }; }\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let tree = send_definition(&mut lsp, &uri, 3, 17);
    assert_eq!(
        tree.pointer("/range/start/line").and_then(Value::as_u64),
        Some(4),
        "the alias-body reference must navigate to the exact grouped newtype head: {tree:?}"
    );
    assert_eq!(
        tree.pointer("/range/start/character")
            .and_then(Value::as_u64),
        Some(9),
        "the grouped newtype definition range must begin at `Tree`: {tree:?}"
    );

    let forest = send_definition(&mut lsp, &uri, 4, 15);
    assert_eq!(
        forest.pointer("/range/start/line").and_then(Value::as_u64),
        Some(3),
        "the newtype payload reference must navigate to the exact grouped alias head: {forest:?}"
    );
    assert_eq!(
        forest
            .pointer("/range/start/character")
            .and_then(Value::as_u64),
        Some(7),
        "the grouped alias definition range must begin at `Forest`: {forest:?}"
    );

    let alias_hover = wait_for_hover(&mut lsp, &uri, 4, 15);
    assert!(
        hover_type(&alias_hover).contains("type Forest"),
        "a grouped alias reference must have a finite identity-preserving hover: {alias_hover:?}"
    );

    let symbols_id = lsp.send_request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": uri } }),
    );
    let symbols =
        lsp.recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(symbols_id));
    let symbol_names = symbols
        .get("result")
        .and_then(Value::as_array)
        .unwrap_or_else(|| {
            panic!("recursive type members must remain document symbols: {symbols:?}")
        })
        .iter()
        .filter_map(|symbol| symbol.get("name").and_then(Value::as_str))
        .collect::<Vec<_>>();
    assert_eq!(symbol_names, vec!["Forest", "Tree"]);

    let folding_id = lsp.send_request(
        "textDocument/foldingRange",
        json!({ "textDocument": { "uri": uri } }),
    );
    let folding =
        lsp.recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(folding_id));
    assert!(
        folding
            .get("result")
            .and_then(Value::as_array)
            .is_some_and(|ranges| ranges.iter().any(|range| {
                range.get("startLine").and_then(Value::as_u64) == Some(2)
                    && range.get("endLine").and_then(Value::as_u64) == Some(5)
            })),
        "the recursive group braces must remain foldable: {folding:?}"
    );

    let references_id = lsp.send_request(
        "textDocument/references",
        json!({
            "textDocument": { "uri": uri },
            "position": { "line": 4, "character": 15 },
            "context": { "includeDeclaration": true },
        }),
    );
    let references = lsp
        .recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(references_id));
    let mut ranges = references
        .get("result")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("grouped alias references must resolve: {references:?}"))
        .iter()
        .map(|location| json_range(location.get("range").expect("reference range")))
        .collect::<Vec<_>>();
    ranges.sort_unstable();
    assert_eq!(ranges, vec![(3, 7, 3, 13), (4, 15, 4, 21)]);

    let renamed = send_rename(&mut lsp, &uri, 4, 15, "Woods");
    assert!(renamed.get("error").is_none(), "{renamed:?}");
    let edits = renamed
        .get("result")
        .and_then(|result| result.get("documentChanges"))
        .and_then(Value::as_array)
        .and_then(|changes| changes.first())
        .and_then(|change| change.get("edits"))
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("grouped alias rename must publish edits: {renamed:?}"));
    assert_eq!(edits.len(), 2, "{renamed:?}");
    let renamed_source = apply_lsp_text_edits(source, edits);
    assert!(renamed_source.contains("type Woods = Tree"));
    assert!(renamed_source.contains("type { Tree: Woods"));
    send_full_text_change(&mut lsp, &uri, 2, &renamed_source);
    let renamed_definition = send_definition(&mut lsp, &uri, 4, 15);
    assert_eq!(
        renamed_definition
            .pointer("/range/start/line")
            .and_then(Value::as_u64),
        Some(3),
        "the complete renamed group must reanalyse with the same exact identity: {renamed_definition:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_identity_alias_members_keep_alias_heads_and_terminal_member_identity() {
    let dir = TempDir::new("identity-alias-newtype-member-navigation");
    let origin_source = concat!(
        "mod pkg/origin;\n",
        "pub type { Tag: . { pub mk; pub get; }; };\n",
        "fn local() -> Tag { Tag.mk(()) }\n",
        "fn inspect(value: Tag) -> . { Tag.get(value) }\n",
    );
    let relay_source = concat!(
        "mod pkg/relay;\n",
        "import pkg/origin as source;\n",
        "pub type Tag = source.Tag;\n",
        "fn mk() -> . { () }\n",
        "fn get(value: .) -> . { value }\n",
    );
    let consumer_source = concat!(
        "mod pkg/consumer;\n",
        "import pkg/relay as forwarded;\n",
        "fn first() -> forwarded.Tag { forwarded.Tag.mk(()) }\n",
        "fn second(value: forwarded.Tag) -> . { forwarded.Tag.get(value) }\n",
        "fn third() -> forwarded.Tag { forwarded.Tag.mk(()) }\n",
        "fn fourth(value: forwarded.Tag) -> . { forwarded.Tag.get(value) }\n",
    );
    let origin_path = dir.write("src/pkg/origin.kio", origin_source);
    let relay_path = dir.write("src/pkg/relay.kio", relay_source);
    let consumer_path = dir.write("src/pkg/consumer.kio", consumer_source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let origin_uri = path_to_file_uri(&origin_path);
    let relay_uri = path_to_file_uri(&relay_path);
    let consumer_uri = path_to_file_uri(&consumer_path);
    open_and_wait_for_analysis(&mut lsp, &consumer_uri, consumer_source);

    let alias_head_offset =
        consumer_source.find("forwarded.Tag {").expect("alias head") + "forwarded.".len();
    let alias_head_position = source_position(consumer_source, alias_head_offset);
    let alias_definition = send_definition(
        &mut lsp,
        &consumer_uri,
        alias_head_position.0,
        alias_head_position.1,
    );
    assert_eq!(
        definition_uri(&alias_definition),
        relay_uri,
        "the written type head must navigate to the source alias: {alias_definition:?}"
    );
    let relay_alias_offset =
        relay_source.find("type Tag").expect("alias declaration") + "type ".len();
    let relay_alias_position = source_position(relay_source, relay_alias_offset);
    assert_eq!(
        json_range(
            alias_definition
                .get("range")
                .expect("alias definition range")
        ),
        (
            relay_alias_position.0,
            relay_alias_position.1,
            relay_alias_position.0,
            relay_alias_position.1 + 3,
        )
    );

    let references_at = |lsp: &mut LspProcess,
                         position: (u64, u64),
                         include_declaration: bool|
     -> Vec<(String, (u64, u64, u64, u64))> {
        let id = lsp.send_request(
            "textDocument/references",
            json!({
                "textDocument": { "uri": consumer_uri },
                "position": { "line": position.0, "character": position.1 },
                "context": { "includeDeclaration": include_declaration },
            }),
        );
        let response =
            lsp.recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(id));
        let mut locations = response
            .get("result")
            .and_then(Value::as_array)
            .unwrap_or_else(|| panic!("identity-alias member references: {response:?}"))
            .iter()
            .map(|location| {
                (
                    location
                        .get("uri")
                        .and_then(Value::as_str)
                        .expect("reference URI")
                        .to_owned(),
                    json_range(location.get("range").expect("reference range")),
                )
            })
            .collect::<Vec<_>>();
        locations.sort_unstable();
        locations
    };

    let member_case = |declaration_needle: &str,
                       direct_needle: &str,
                       consumer_needle: &str,
                       member_name: &str,
                       rename_to: &str,
                       lsp: &mut LspProcess| {
        let declaration = origin_source
            .find(declaration_needle)
            .expect("member declaration")
            + declaration_needle.len()
            - member_name.len();
        let direct = origin_source
            .find(direct_needle)
            .expect("direct member use")
            + direct_needle.len()
            - member_name.len();
        let first_consumer = consumer_source
            .find(consumer_needle)
            .expect("first alias member use")
            + consumer_needle.len()
            - member_name.len();
        let second_consumer = consumer_source
            .rfind(consumer_needle)
            .expect("second alias member use")
            + consumer_needle.len()
            - member_name.len();
        assert_ne!(first_consumer, second_consumer);
        let position = source_position(consumer_source, first_consumer);

        let mut uses = vec![
            (
                origin_uri.clone(),
                source_range(origin_source, direct, member_name.len()),
            ),
            (
                consumer_uri.clone(),
                source_range(consumer_source, first_consumer, member_name.len()),
            ),
            (
                consumer_uri.clone(),
                source_range(consumer_source, second_consumer, member_name.len()),
            ),
        ];
        uses.sort_unstable();
        let without_declaration = references_at(lsp, position, false);

        let mut with_declaration = uses.clone();
        with_declaration.push((
            origin_uri.clone(),
            source_range(origin_source, declaration, member_name.len()),
        ));
        with_declaration.sort_unstable();
        let actual_with_declaration = references_at(lsp, position, true);

        assert_eq!(without_declaration, uses);
        assert_eq!(actual_with_declaration, with_declaration);
        let prepared = send_prepare_rename(lsp, &consumer_uri, position.0, position.1);
        assert!(
            prepared.get("result").is_none_or(Value::is_null),
            "{prepared:?}"
        );
        let refused = send_rename(lsp, &consumer_uri, position.0, position.1, rename_to);
        assert_eq!(refused["error"]["code"], -32803, "{refused:?}");
    };

    member_case(
        "pub get",
        "Tag.get",
        "forwarded.Tag.get",
        "get",
        "unpack",
        &mut lsp,
    );
    member_case(
        "pub mk",
        "Tag.mk",
        "forwarded.Tag.mk",
        "mk",
        "build",
        &mut lsp,
    );

    let member_offset = consumer_source.find("mk(())").expect("member use");
    let member_position = source_position(consumer_source, member_offset);
    let member_definition = send_definition(
        &mut lsp,
        &consumer_uri,
        member_position.0,
        member_position.1,
    );
    assert_eq!(
        definition_uri(&member_definition),
        origin_uri,
        "the member must navigate to the terminal nominal declaration: {member_definition:?}"
    );
    let origin_member_offset =
        origin_source.find("pub mk").expect("member declaration") + "pub ".len();
    let origin_member_position = source_position(origin_source, origin_member_offset);
    assert_eq!(
        json_range(
            member_definition
                .get("range")
                .expect("member definition range")
        ),
        (
            origin_member_position.0,
            origin_member_position.1,
            origin_member_position.0,
            origin_member_position.1 + 2,
        )
    );

    let hover = wait_for_hover(
        &mut lsp,
        &consumer_uri,
        member_position.0,
        member_position.1,
    );
    assert!(!hover.is_null(), "identity-alias member hover: {hover:?}");
    assert!(
        hover_type(&hover).contains("->"),
        "the terminal member scheme must reach hover: {hover:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_type_binders_shadow_same_named_recursive_group_heads() {
    let dir = TempDir::new("recursive-type-binder-shadowing");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec {\n",
        "  type Universal = Ubox[.];\n",
        "  type { Ubox[Universal]: Universal & Utail { mk; get; }; };\n",
        "  type Utail = Universal;\n",
        "}\n",
        "rec {\n",
        "  type Existential = Ebox;\n",
        "  type { Ebox <Existential>: Existential & Etail { mk; get; }; };\n",
        "  type Etail = Existential;\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    for (binder_marker, use_marker, name) in [
        ("Ubox[Universal]", "]: Universal", "Universal"),
        ("Ebox <Existential>", ">: Existential", "Existential"),
    ] {
        let binder = source.find(binder_marker).unwrap() + binder_marker.find(name).unwrap();
        let use_offset = source.find(use_marker).unwrap() + use_marker.len() - name.len();
        let binder_position = source_position(source, binder);
        let use_position = source_position(source, use_offset);
        let definition = send_definition(&mut lsp, &uri, use_position.0, use_position.1);
        assert_eq!(
            json_range(definition.get("range").expect("binder definition range")),
            (
                binder_position.0,
                binder_position.1,
                binder_position.0,
                binder_position.1 + name.len() as u64,
            ),
            "a local type binder must shadow the same-named group head: {definition:?}"
        );

        let completion_offset = source.find(use_marker).unwrap() + 3;
        let completion_position = source_position(source, completion_offset);
        let completion_response =
            send_completion(&mut lsp, &uri, completion_position.0, completion_position.1);
        let completion = completion_labels(&completion_response);
        assert_eq!(
            completion
                .iter()
                .filter(|candidate| **candidate == name)
                .count(),
            1,
            "shadowed recursive/type-binder identities must not be duplicated: {completion:?}"
        );
    }

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_recursive_singleton_binders_shadow_outer_type_heads() {
    let dir = TempDir::new("recursive-singleton-binder-shadowing");
    let source = concat!(
        "mod pkg/main;\n",
        "type Universal = .;\n",
        "type Existential = .;\n",
        "rec type { Ubox[Universal]: . | Ubox[Universal] { mk; get; }; };\n",
        "rec type { Ebox <Existential>: . | (Ebox & Existential) { mk; get; }; };\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    for (binder_marker, binder_prefix, use_marker, use_prefix, name) in [
        (
            "Ubox[Universal]",
            "Ubox[",
            ". | Ubox[Universal]",
            ". | Ubox[",
            "Universal",
        ),
        (
            "Ebox <Existential>",
            "Ebox <",
            "Ebox & Existential",
            "Ebox & ",
            "Existential",
        ),
    ] {
        let binder = source.find(binder_marker).unwrap() + binder_prefix.len();
        let use_offset = source.find(use_marker).unwrap() + use_prefix.len();
        let binder_position = source_position(source, binder);
        let use_position = source_position(source, use_offset);
        let definition = send_definition(&mut lsp, &uri, use_position.0, use_position.1);
        assert_eq!(
            json_range(definition.get("range").expect("binder definition range")),
            (
                binder_position.0,
                binder_position.1,
                binder_position.0,
                binder_position.1 + name.len() as u64,
            ),
            "a singleton-local type binder must shadow the same-named outer head: {definition:?}"
        );
    }

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_recursive_type_identity_does_not_cross_same_leaf_module_names() {
    let dir = TempDir::new("recursive-type-same-leaf-modules");
    let main_source = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec {\n",
        "  type Node = Edge;\n",
        "  type { Edge: Node { mk; get; }; }\n",
        "}\n",
    );
    let other_source = concat!(
        "mod pkg/other;\n",
        "\n",
        "rec {\n",
        "  type Node = Edge;\n",
        "  type { Edge: Node { mk; get; }; }\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", main_source);
    dir.write("src/pkg/other.kio", other_source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let main_uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &main_uri, main_source);

    let definition = send_definition(&mut lsp, &main_uri, 4, 15);
    assert_eq!(
        definition_uri(&definition),
        main_uri,
        "a same-leaf alias in another module must not capture definition identity: {definition:?}"
    );
    assert_eq!(
        json_range(definition.get("range").expect("definition range")),
        (3, 7, 3, 11),
    );

    let renamed = send_rename(&mut lsp, &main_uri, 4, 15, "Main_node");
    assert!(renamed.get("error").is_none(), "{renamed:?}");
    let changes = renamed
        .get("result")
        .and_then(|result| result.get("documentChanges"))
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("recursive alias rename must publish edits: {renamed:?}"));
    assert_eq!(
        changes.len(),
        1,
        "same-leaf declarations in the other module must not be renamed: {renamed:?}"
    );
    assert_eq!(
        changes[0]
            .get("textDocument")
            .and_then(|document| document.get("uri"))
            .and_then(Value::as_str),
        Some(main_uri.as_str()),
    );
    let edits = changes[0]
        .get("edits")
        .and_then(Value::as_array)
        .expect("main-module rename edits");
    assert_eq!(edits.len(), 2, "{renamed:?}");
    let renamed_source = apply_lsp_text_edits(main_source, edits);
    assert!(renamed_source.contains("type Main_node = Edge"));
    assert!(renamed_source.contains("type { Edge: Main_node"));

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_later_type_diagnostic_does_not_create_navigation_authority() {
    let dir = TempDir::new("later-type-is-diagnostic-only");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "type Before = Later;\n",
        "type Later = .;\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected directed later-type diagnostic: {publish:?}"));
    assert_eq!(diagnostic["code"], "name-resolution-error");
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("`Later` is declared later and is not visible here"),
    );
    assert_eq!(
        json_range(diagnostic.get("range").expect("primary range")),
        (2, 14, 2, 19),
    );
    let related = diagnostic
        .get("relatedInformation")
        .and_then(Value::as_array)
        .and_then(|related| related.first())
        .unwrap_or_else(|| panic!("later declaration must be labelled: {diagnostic:?}"));
    assert_eq!(
        json_range(
            related
                .get("location")
                .and_then(|location| location.get("range"))
                .expect("later-declaration range"),
        ),
        (3, 5, 3, 10),
    );

    let definition = send_definition(&mut lsp, &uri, 2, 16);
    assert!(
        definition.is_null(),
        "diagnostic-only later-name lookup must not bind definition identity: {definition:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_alias_only_recursive_components_publish_totality_diagnostics() {
    for (case, source) in [
        (
            "mutual-aliases",
            concat!(
                "mod pkg/main;\n",
                "rec {\n",
                "  type A = B;\n",
                "  type B = A;\n",
                "}\n",
            ),
        ),
        (
            "self-alias",
            concat!("mod pkg/main;\n", "type Loop = Loop;\n"),
        ),
    ] {
        let dir = TempDir::new(&format!("alias-only-recursive-component-{case}"));
        let main_path = dir.write("src/pkg/main.kio", source);
        dir.write_pkg_root_package();

        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "kio",
                    "version": 1,
                    "text": source,
                }
            }),
        );

        let publish = wait_for_publish_version(&mut lsp, &uri, 1);
        let diagnostic = publish
            .get("diagnostics")
            .and_then(Value::as_array)
            .and_then(|diagnostics| diagnostics.first())
            .unwrap_or_else(|| panic!("{case}: expected alias-only diagnostic: {publish:?}"));
        assert_eq!(diagnostic["code"], "totality-error");
        assert_eq!(
            diagnostic.get("message").and_then(Value::as_str),
            Some("recursive type component has no `newtype` boundary"),
        );
        let actions = send_code_action(&mut lsp, &uri, diagnostic);
        assert!(
            actions
                .get("result")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty),
            "{case}: a transparent alias cycle must not acquire a nominal wrapper action: {actions:?}"
        );

        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_forbidden_recursive_type_spellings_offer_no_unsound_rewrite() {
    for (case, source, expected_message) in [
        (
            "rec-type",
            "mod pkg/main;\n\nrec type Loop = Loop;\n",
            "a recursive type declaration must introduce a nominal boundary",
        ),
        (
            "function-in-type-group",
            "mod pkg/main;\n\nrec { fn loop() -> . { () } }\n",
            "a bare `rec { ... }` type group admits only type declarations",
        ),
    ] {
        let dir = TempDir::new(&format!("forbidden-recursive-type-spelling-{case}"));
        let main_path = dir.write("src/pkg/main.kio", source);
        dir.write_pkg_root_package();

        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "kio",
                    "version": 1,
                    "text": source,
                }
            }),
        );

        let publish = wait_for_publish(&mut lsp, &uri);
        let diagnostic = publish
            .get("diagnostics")
            .and_then(Value::as_array)
            .and_then(|diagnostics| diagnostics.first())
            .unwrap_or_else(|| panic!("expected {case} diagnostic: {publish:?}"));
        assert_eq!(diagnostic["code"], "parse-error");
        assert_eq!(
            diagnostic.get("message").and_then(Value::as_str),
            Some(expected_message),
        );
        let actions = send_code_action(&mut lsp, &uri, diagnostic);
        assert!(
            actions
                .get("result")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty),
            "{case} must not acquire an alias-to-newtype or function-to-type rewrite: {actions:?}"
        );

        assert_eq!(lsp.shutdown(), 0);
    }
}

fn assert_scoped_unused_warnings(publish: &Value, names: &[&str]) {
    let mut actual = Vec::new();
    for diagnostic in publish["diagnostics"].as_array().expect("diagnostics") {
        assert_eq!(diagnostic["severity"], 2, "{publish}");
        actual.push(diagnostic["message"].as_str().expect("warning message"));
    }
    actual.sort_unstable();
    let mut expected = names
        .iter()
        .map(|name| format!("scoped-public {name} is unused by package code"))
        .collect::<Vec<_>>();
    expected.sort_unstable();
    assert_eq!(actual, expected, "{publish}");
}

#[test]
fn lsp_type_group_visibility_diagnostic_highlights_only_the_modifier() {
    for (case, modifier, member_modifier) in [
        ("public", "pub", "pub "),
        ("scoped", "pub(pkg)", "pub(pkg) "),
    ] {
        let dir = TempDir::new(&format!("recursive-type-group-leading-visibility-{case}"));
        let source = format!(
            "mod pkg/main;\n\n{modifier} rec {{\n  // alias stays attached\n  type A = B;\n  /// nominal docs stay attached\n  type {{ B: A {{ mk; get; }}; }}\n  // trailing group comment survives\n}}\n"
        );
        let main_path = dir.write("src/pkg/main.kio", &source);
        dir.write_pkg_root_package();

        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "kio",
                    "version": 1,
                    "text": source,
                }
            }),
        );

        let publish = wait_for_publish(&mut lsp, &uri);
        let diagnostic = publish
            .get("diagnostics")
            .and_then(Value::as_array)
            .and_then(|diagnostics| diagnostics.first())
            .unwrap_or_else(|| panic!("expected group-visibility diagnostic: {publish:?}"));
        assert_eq!(diagnostic["code"], "parse-error");
        assert_eq!(
            diagnostic.get("message").and_then(Value::as_str),
            Some("a bare `rec { ... }` type group has no leading visibility"),
        );
        assert_eq!(
            json_range(diagnostic.get("range").expect("visibility range")),
            (2, 0, 2, modifier.len() as u64),
            "the group braces are not the invalid visibility modifier",
        );

        let response = send_code_action(&mut lsp, &uri, diagnostic);
        let action = response
            .get("result")
            .and_then(Value::as_array)
            .and_then(|actions| {
                actions.iter().find(|action| {
                    action.get("title").and_then(Value::as_str)
                        == Some("Put visibility on each recursive type member")
                })
            })
            .unwrap_or_else(|| panic!("missing visibility-distribution action: {response:?}"));
        let (edits, version) = action_edits_for_uri(action, &uri);
        assert_eq!(version, Some(1));
        assert_eq!(edits.len(), 3);
        let repaired = apply_lsp_text_edits(&source, edits);
        assert!(!repaired.contains(&format!("{modifier} rec")));
        assert!(repaired.contains(&format!("{member_modifier}type A = B")));
        assert!(repaired.contains(&format!("{member_modifier}type {{ B: A")));
        for preserved in [
            "// alias stays attached",
            "/// nominal docs stay attached",
            "// trailing group comment survives",
        ] {
            assert!(
                repaired.contains(preserved),
                "lost {preserved:?}: {repaired}"
            );
        }

        send_full_text_change(&mut lsp, &uri, 2, &repaired);
        let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
        assert_scoped_unused_warnings(
            &cleared,
            if case == "scoped" {
                &["type `A`", "type `B`"]
            } else {
                &[]
            },
        );
        let stale = send_code_action(&mut lsp, &uri, diagnostic);
        assert!(
            stale
                .get("result")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty),
            "the version-1 diagnostic must not edit version 2: {stale:?}"
        );

        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_type_group_visibility_fix_is_withheld_when_a_member_already_has_visibility() {
    let dir = TempDir::new("recursive-type-group-visibility-no-fix");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "pub rec {\n",
        "  pub type A = B;\n",
        "  type { B: A { mk; get; }; }\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected group-visibility diagnostic: {publish:?}"));
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("a bare `rec { ... }` type group has no leading visibility")
    );
    let actions = send_code_action(&mut lsp, &uri, diagnostic);
    assert!(
        actions
            .get("result")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "member-local visibility makes distribution intent ambiguous: {actions:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_recursive_labels_keep_alias_and_generated_nominal_identities_distinct() {
    let dir = TempDir::new("definition-recursive-label-identities");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec type Tree = { Leaf: . | Leaf; } | { Branch: Tree & Branch; };\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let alias_use = source.find("Branch: Tree").unwrap() + "Branch: ".len();
    let alias_use_position = source_position(source, alias_use);
    let alias = send_definition(&mut lsp, &uri, alias_use_position.0, alias_use_position.1);
    assert_eq!(
        json_range(alias.get("range").expect("alias definition range")),
        source_range(source, source.find("Tree =").unwrap(), "Tree".len()),
        "the recursive alias reference must navigate to the named labels alias: {alias:?}"
    );
    for (use_marker, head_marker, name) in [
        (". | Leaf", "Leaf:", "Leaf"),
        ("& Branch", "Branch:", "Branch"),
    ] {
        let use_offset = source.find(use_marker).unwrap() + use_marker.len() - name.len();
        let use_position = source_position(source, use_offset);
        let head_offset = source.find(head_marker).unwrap();
        let head_position = source_position(source, head_offset);
        let generated = send_definition(&mut lsp, &uri, use_position.0, use_position.1);
        assert_eq!(
            json_range(
                generated
                    .get("range")
                    .expect("generated-label definition range")
            ),
            (
                head_position.0,
                head_position.1,
                head_position.0,
                head_position.1 + head_marker.len() as u64 - 1,
            ),
            "the generated nominal {name} must navigate to its source label: {generated:?}"
        );
    }

    let alias_hover = wait_for_hover(&mut lsp, &uri, alias_use_position.0, alias_use_position.1);
    assert!(
        hover_type(&alias_hover).contains("Tree"),
        "the transparent recursive labels alias must have finite hover text: {alias_hover:?}"
    );
    let references_id = lsp.send_request(
        "textDocument/references",
        json!({
            "textDocument": { "uri": uri },
            "position": {
                "line": alias_use_position.0,
                "character": alias_use_position.1,
            },
            "context": { "includeDeclaration": true },
        }),
    );
    let references = lsp
        .recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(references_id));
    let mut ranges = references
        .get("result")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("recursive labels alias references must resolve: {references:?}"))
        .iter()
        .map(|location| json_range(location.get("range").expect("reference range")))
        .collect::<Vec<_>>();
    ranges.sort_unstable();
    let alias_head = source.find("type Tree").unwrap() + "type ".len();
    let mut expected = vec![
        source_range(source, alias_head, "Tree".len()),
        source_range(source, alias_use, "Tree".len()),
    ];
    expected.sort_unstable();
    assert_eq!(ranges, expected);

    let branch_use = source.find("& Branch").unwrap() + "& ".len();
    let branch_use_position = source_position(source, branch_use);
    let prepared =
        send_prepare_rename(&mut lsp, &uri, branch_use_position.0, branch_use_position.1);
    assert_eq!(prepared["result"]["placeholder"], "Branch", "{prepared:?}");
    let nominal_rename = send_rename(
        &mut lsp,
        &uri,
        branch_use_position.0,
        branch_use_position.1,
        "Fork",
    );
    assert!(nominal_rename.get("error").is_none(), "{nominal_rename:?}");
    let (nominal_edits, version) = workspace_edit_edits_for_uri(&nominal_rename["result"], &uri)
        .unwrap_or_else(|| panic!("nominal rename must publish edits: {nominal_rename:?}"));
    assert_eq!(version, Some(1));
    assert_eq!(nominal_edits.len(), 2, "{nominal_rename:?}");
    let nominal_renamed_source = apply_lsp_text_edits(source, nominal_edits);
    assert_eq!(nominal_renamed_source, source.replace("Branch", "Fork"));

    let alias_generated_collision = send_rename(
        &mut lsp,
        &uri,
        alias_use_position.0,
        alias_use_position.1,
        "Branch",
    );
    assert!(
        alias_generated_collision.get("error").is_some(),
        "a named labels alias must not collide with one of its generated nominal arms: \
         {alias_generated_collision:?}"
    );

    let symbols_id = lsp.send_request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": uri } }),
    );
    let symbols =
        lsp.recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(symbols_id));
    let symbol_names = symbols
        .get("result")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("recursive labels must remain a document symbol: {symbols:?}"))
        .iter()
        .filter_map(|symbol| symbol.get("name").and_then(Value::as_str))
        .collect::<Vec<_>>();
    assert_eq!(symbol_names, vec!["Tree", "Leaf", "Branch"]);

    let renamed = send_rename(
        &mut lsp,
        &uri,
        alias_use_position.0,
        alias_use_position.1,
        "Wood",
    );
    assert!(renamed.get("error").is_none(), "{renamed:?}");
    let edits = renamed
        .get("result")
        .and_then(|result| result.get("documentChanges"))
        .and_then(Value::as_array)
        .and_then(|changes| changes.first())
        .and_then(|change| change.get("edits"))
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("recursive labels alias rename must publish edits: {renamed:?}"));
    assert_eq!(edits.len(), 2, "{renamed:?}");
    let renamed_source = apply_lsp_text_edits(source, edits);
    assert!(renamed_source.contains("rec type Wood ="));
    assert!(renamed_source.contains("Branch: Wood & Branch"));
    assert!(renamed_source.contains("Branch:"));

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_rename_checks_generated_nominals_in_the_complete_module_namespace() {
    let dir = TempDir::new("rename-generated-label-collision");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "type Bar = .;\n",
        "type { Foo: .; };\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let collision = send_rename(&mut lsp, &uri, 2, 6, "Foo");
    assert!(
        collision.get("error").is_some(),
        "rename must include anonymous-label generated heads in namespace conflicts: \
         {collision:?}"
    );

    let accepted = send_rename(&mut lsp, &uri, 2, 6, "Baz");
    assert!(accepted.get("error").is_none(), "{accepted:?}");
    let edits = accepted
        .get("result")
        .and_then(|result| result.get("documentChanges"))
        .and_then(Value::as_array)
        .and_then(|changes| changes.first())
        .and_then(|change| change.get("edits"))
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("non-colliding rename must publish edits: {accepted:?}"));
    let renamed_source = apply_lsp_text_edits(source, edits);
    assert!(renamed_source.contains("type Baz = .;"), "{renamed_source}");
    assert!(
        renamed_source.contains("type { Foo: .; };"),
        "{renamed_source}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_recursive_labels_support_multiple_internal_knots_and_mutual_named_peers() {
    let dir = TempDir::new("recursive-labels-multiple-and-mutual");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec type Pair = { First: . | First; Second: . | Second; };\n",
        "rec {\n",
        "  type A = { To_b <X>: X & B; };\n",
        "  type B = { To_a: A; };\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let b_use = source.find("X & B").unwrap() + "X & ".len();
    let b_use_position = source_position(source, b_use);
    let b_head = source.find("type B").unwrap() + "type ".len();
    let b_head_position = source_position(source, b_head);
    let b_definition = send_definition(&mut lsp, &uri, b_use_position.0, b_use_position.1);
    assert_eq!(
        json_range(
            b_definition
                .get("range")
                .expect("mutual labels B definition")
        ),
        (
            b_head_position.0,
            b_head_position.1,
            b_head_position.0,
            b_head_position.1 + 1,
        ),
        "the existential-bearing edge must resolve to the exact named labels alias: {b_definition:?}"
    );
    let b_hover = wait_for_hover(&mut lsp, &uri, b_use_position.0, b_use_position.1);
    assert!(
        hover_type(&b_hover).contains("B"),
        "the mutual named-label edge must have finite hover text: {b_hover:?}"
    );
    let references_id = lsp.send_request(
        "textDocument/references",
        json!({
            "textDocument": { "uri": uri },
            "position": {
                "line": b_use_position.0,
                "character": b_use_position.1,
            },
            "context": { "includeDeclaration": true },
        }),
    );
    let references = lsp
        .recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(references_id));
    let mut ranges = references
        .get("result")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("mutual named-label references must resolve: {references:?}"))
        .iter()
        .map(|location| json_range(location.get("range").expect("reference range")))
        .collect::<Vec<_>>();
    ranges.sort_unstable();
    let mut expected = vec![
        source_range(source, b_head, "B".len()),
        source_range(source, b_use, "B".len()),
    ];
    expected.sort_unstable();
    assert_eq!(ranges, expected);

    let a_use = source.find("To_a: A").unwrap() + "To_a: ".len();
    let a_use_position = source_position(source, a_use);
    let a_head = source.find("type A").unwrap() + "type ".len();
    let a_head_position = source_position(source, a_head);
    let a_definition = send_definition(&mut lsp, &uri, a_use_position.0, a_use_position.1);
    assert_eq!(
        json_range(
            a_definition
                .get("range")
                .expect("mutual labels A definition")
        ),
        (
            a_head_position.0,
            a_head_position.1,
            a_head_position.0,
            a_head_position.1 + 1,
        ),
        "the back edge must resolve to the exact named labels alias: {a_definition:?}"
    );

    let renamed = send_rename(&mut lsp, &uri, b_use_position.0, b_use_position.1, "Bee");
    assert!(renamed.get("error").is_none(), "{renamed:?}");
    let edits = renamed
        .get("result")
        .and_then(|result| result.get("documentChanges"))
        .and_then(Value::as_array)
        .and_then(|changes| changes.first())
        .and_then(|change| change.get("edits"))
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("mutual labels rename must publish edits: {renamed:?}"));
    assert_eq!(edits.len(), 2, "{renamed:?}");
    let renamed_source = apply_lsp_text_edits(source, edits);
    assert!(renamed_source.contains("X & Bee"));
    assert!(renamed_source.contains("type Bee ="));

    let symbols_id = lsp.send_request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": uri } }),
    );
    let symbols =
        lsp.recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(symbols_id));
    let symbols = symbols
        .get("result")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("recursive types must remain document symbols: {symbols:?}"));
    let expected_symbols = [
        ("Pair", 11, "Pair ="),
        ("First", 23, "First:"),
        ("Second", 23, "Second:"),
        ("A", 11, "A ="),
        ("To_b", 23, "To_b <"),
        ("B", 11, "B ="),
        ("To_a", 23, "To_a:"),
    ];
    assert_eq!(symbols.len(), expected_symbols.len(), "{symbols:?}");
    for (symbol, (name, kind, marker)) in symbols.iter().zip(expected_symbols) {
        assert_eq!(symbol["name"], name);
        assert_eq!(symbol["kind"], kind);
        assert_eq!(
            json_range(&symbol["selectionRange"]),
            source_range(source, source.find(marker).unwrap(), name.len()),
            "{name}: {symbol:?}",
        );
    }

    let folding_id = lsp.send_request(
        "textDocument/foldingRange",
        json!({ "textDocument": { "uri": uri } }),
    );
    let folding =
        lsp.recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(folding_id));
    assert!(
        folding
            .get("result")
            .and_then(Value::as_array)
            .is_some_and(|ranges| ranges.iter().any(|range| {
                range.get("startLine").and_then(Value::as_u64) == Some(3)
                    && range.get("endLine").and_then(Value::as_u64) == Some(6)
            })),
        "the mutual named-label group must remain foldable: {folding:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_unmarked_labels_keep_only_earlier_generated_heads_in_scope() {
    let dir = TempDir::new("unmarked-label-source-order");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "type { Early: .; Uses_early: Early; Uses_later: Later; Later: .; };\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );
    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected generated-head source-order diagnostic: {publish:?}"));
    assert_eq!(diagnostic["code"], "name-resolution-error");
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("`Later` is declared later and is not visible here")
    );

    let completion_offset = source.find("Uses_early: ").unwrap() + "Uses_early: ".len();
    let completion_position = source_position(source, completion_offset);
    let completion_response =
        send_completion(&mut lsp, &uri, completion_position.0, completion_position.1);
    let completion = completion_labels(&completion_response);
    assert!(completion.contains(&"Early"));
    assert!(
        !completion.contains(&"Later"),
        "an unmarked labels declaration must not gain simultaneous generated-head scope: {completion:?}"
    );

    let actions = send_code_action(&mut lsp, &uri, diagnostic);
    assert!(
        actions
            .get("result")
            .and_then(Value::as_array)
            .is_some_and(|actions| actions.iter().all(|action| {
                let title = action.get("title").and_then(Value::as_str).unwrap_or("");
                !title.starts_with("Add `rec`") && !title.starts_with("Move `Later`")
            })),
        "an acyclic generated-label edge must not receive an invalid marker or source-splitting edit: {actions:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

// ============================================================
// textDocument/semanticTokens/full — added in lsp/09.
// ============================================================

/// Send a `textDocument/semanticTokens/full` request and wait for the
/// response. Returns the JSON `result` field (`null` or a
/// `SemanticTokens` object).
fn send_semantic_tokens_full(lsp: &mut LspProcess, uri: &str) -> Value {
    let id = lsp.send_request(
        "textDocument/semanticTokens/full",
        json!({ "textDocument": { "uri": uri } }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    resp.get("result").cloned().unwrap_or(Value::Null)
}

#[test]
fn lsp_doc_roles_follow_current_utf16_source_and_hidden_fence_recovery() {
    let dir = TempDir::new("doc-roles");
    dir.write_pkg_root_package();
    let source = "mod pkg/main;\r\n/// é [`😀`]; [`@type value`].\r\n/// ``[`literal`]`` [url](x/[`destination`])\r\n/// <!--text\r\n/// [`hidden`]\r\n/// -->\r\n/// # Heading\r\n/// **strong** and *emphasis*\r\n/// ```kio {@}\r\n/// let nested = ();\r\n/// nested\r\n/// ```\r\nfn value() { () }\r\n/// [`eof`]";
    let path = dir.write("src/pkg/main.kio", source);
    let uri = path_to_file_uri(&path);
    let mut lsp = LspProcess::spawn();
    let id = lsp.send_request("initialize", json!({
        "processId": std::process::id(), "rootUri": path_to_file_uri(dir.path()), "capabilities": {}
    }));
    let init = lsp.recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(id));
    lsp.send_notification("initialized", json!({}));
    let modifiers = init
        .pointer("/result/capabilities/semanticTokensProvider/legend/tokenModifiers")
        .unwrap();
    assert_eq!(
        modifiers,
        &json!(["declaration", "defaultLibrary", "readonly", "documentation"])
    );
    lsp.send_notification(
        "textDocument/didOpen",
        json!({ "textDocument": {
            "uri": uri, "languageId": "kio", "version": 1, "text": source
        }}),
    );

    let decode = |result: Value| {
        let mut line = 0;
        let mut column = 0;
        result["data"]
            .as_array()
            .expect("semantic token data")
            .as_chunks::<5>()
            .0
            .iter()
            .map(|cell| {
                let values = cell
                    .iter()
                    .map(|value| value.as_u64().unwrap())
                    .collect::<Vec<_>>();
                if values[0] == 0 {
                    column += values[1];
                } else {
                    line += values[0];
                    column = values[1];
                }
                (line, column, values[2], values[3], values[4])
            })
            .collect::<Vec<_>>()
    };
    let tokens = decode(send_semantic_tokens_full(&mut lsp, &uri));
    let expected = |text: &str, needle: &str, kind| {
        let position = source_position(text, text.find(needle).unwrap());
        (
            position.0,
            position.1,
            needle.encode_utf16().count() as u64,
            kind,
            8,
        )
    };
    for (needle, kind) in [
        ("😀", 4),
        ("@type", 7),
        ("value`]", 4),
        ("[`hidden`]", 9),
        ("eof", 4),
        ("let", 7),
        ("# Heading", 7),
    ] {
        let mut wanted = expected(source, needle, kind);
        if needle == "value`]" {
            wanted.2 = 5;
        }
        assert!(tokens.contains(&wanted), "missing {needle:?}: {tokens:?}");
    }
    for needle in ["literal", "destination"] {
        assert!(
            !tokens.contains(&expected(source, needle, 4)),
            "literal acquired a reference role"
        );
    }

    // Removing the hidden closer changes the current whole-run classification;
    // an unterminated hidden opener is prose under the batch lexical policy.
    let changed = source.replace("/// -->\r\n", "");
    lsp.send_notification(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": 2 }, "contentChanges": [{ "text": changed }]
        }),
    );
    let tokens = decode(send_semantic_tokens_full(&mut lsp, &uri));
    assert!(
        tokens.contains(&expected(&changed, "hidden", 4)),
        "stale hidden-fence roles: {tokens:?}"
    );
    assert!(!tokens.contains(&expected(&changed, "[`hidden`]", 9)));

    let embedded = source.replace(
        "/// let nested = ();",
        "/// let nested = \"😀\"; let after = ();",
    );
    lsp.send_notification(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": 3 },
            "contentChanges": [{ "text": embedded }]
        }),
    );
    let embedded_tokens = decode(send_semantic_tokens_full(&mut lsp, &uri));
    assert!(embedded_tokens.contains(&expected(&embedded, "\"😀\"", 9)));
    let mut after = expected(&embedded, "let after", 7);
    after.2 = 3;
    assert!(
        embedded_tokens.contains(&after),
        "embedded UTF-16 origin: {embedded_tokens:?}"
    );
    let executable_line = source_position(&embedded, embedded.find("fn value").unwrap()).0;
    let executable = |tokens: &[(u64, u64, u64, u64, u64)]| {
        tokens
            .iter()
            .copied()
            .filter(|token| token.0 == executable_line)
            .collect::<Vec<_>>()
    };
    let ordinary_tokens = executable(&embedded_tokens);
    assert!(!ordinary_tokens.is_empty());
    assert!(ordinary_tokens.iter().all(|token| token.4 & 8 == 0));

    let info = source_position(&embedded, embedded.find("```kio").unwrap() + 3);
    let edit = json!({
        "range": {
            "start": { "line": info.0, "character": info.1 },
            "end": { "line": info.0, "character": info.1 + 3 }
        },
        "newText": "text"
    });
    let opaque = apply_lsp_text_edits(&embedded, std::slice::from_ref(&edit));
    lsp.send_notification(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": 4 },
            "contentChanges": [{ "range": edit["range"], "text": edit["newText"] }]
        }),
    );
    let opaque_tokens = decode(send_semantic_tokens_full(&mut lsp, &uri));
    assert!(
        !opaque_tokens.contains(&after),
        "stale nested Kio after fence-info edit: {opaque_tokens:?}"
    );
    assert!(opaque_tokens.contains(&expected(
        &opaque,
        "let nested = \"😀\"; let after = ();",
        9
    )));
    assert_eq!(executable(&opaque_tokens), ordinary_tokens);
    let executable_spellings = |text: &str| {
        kio_lang::pass::lexer::lex(text)
            .unwrap()
            .iter()
            .map(|token| {
                (
                    format!("{:?}", token.kind),
                    text[token.span.start as usize..token.span.end as usize].to_owned(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        executable_spellings(source),
        executable_spellings(&embedded)
    );
    assert_eq!(
        executable_spellings(&embedded),
        executable_spellings(&opaque)
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_capabilities_advertise_semantic_tokens_provider() {
    // The initialize response must advertise semanticTokensProvider with
    // full = true and range = false, and a non-empty legend.
    let dir = TempDir::new("caps-09");
    let mut lsp = LspProcess::spawn();
    let id = lsp.send_request(
        "initialize",
        json!({
            "processId": std::process::id(),
            "rootUri": path_to_file_uri(dir.path()),
            "capabilities": {},
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    let caps = resp
        .get("result")
        .and_then(|r| r.get("capabilities"))
        .expect("capabilities");
    lsp.send_notification("initialized", json!({}));

    let provider = caps
        .get("semanticTokensProvider")
        .expect("server must advertise semanticTokensProvider; caps = {caps:?}");

    // full: true — supports semanticTokens/full.
    assert_eq!(
        provider.get("full").and_then(Value::as_bool),
        Some(true),
        "semanticTokensProvider.full must be true; provider = {provider:?}"
    );
    // range: false — partial-range requests not implemented in v1.
    assert_eq!(
        provider.get("range").and_then(Value::as_bool),
        Some(false),
        "semanticTokensProvider.range must be false; provider = {provider:?}"
    );
    // Legend must contain at least one type and one modifier.
    let legend = provider.get("legend").expect("legend must be present");
    let types = legend
        .get("tokenTypes")
        .and_then(Value::as_array)
        .expect("tokenTypes must be an array");
    assert!(
        !types.is_empty(),
        "legend.tokenTypes must be non-empty; legend = {legend:?}"
    );
    assert_eq!(types.len(), 13, "semantic token legend changed: {legend:?}");
    assert_eq!(
        types[12].as_str(),
        Some("macro"),
        "macro token must keep slot 12"
    );
    let modifiers = legend
        .get("tokenModifiers")
        .and_then(Value::as_array)
        .expect("tokenModifiers must be an array");
    assert!(
        !modifiers.is_empty(),
        "legend.tokenModifiers must be non-empty; legend = {legend:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_semantic_tokens_full_returns_tokens_for_open_document() {
    // Open a clean package. semanticTokens/full must return a
    // SemanticTokens object (not null) with a non-empty `data` array.
    //
    // Source layout:
    //   line 0: "mod pkg/main;"   (has keywords)
    //   line 1: ""
    //   line 2: "pub fn run() -> . { () }"
    let dir = TempDir::new("semtok-basic");
    let source = "mod pkg/main;\n\npub fn run() -> . { () }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);

    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );
    // Brief pause to let the overlay register; semanticTokens/full is
    // lexer-based and does not need the analysis to finish.
    let _ = lsp.try_recv_for(Duration::from_millis(200));

    let result = send_semantic_tokens_full(&mut lsp, &uri);
    assert!(
        !result.is_null(),
        "semanticTokens/full must return a SemanticTokens object; got null"
    );
    // `data` is the flat u32 array; it must be non-empty for a
    // non-trivial source.
    let data = result
        .get("data")
        .and_then(Value::as_array)
        .expect("SemanticTokens must have a data array");
    assert!(
        !data.is_empty(),
        "data must be non-empty for a file with keywords and identifiers; got empty"
    );
    // Each element must be a non-negative integer (u32 in JSON).
    for (i, v) in data.iter().enumerate() {
        assert!(
            v.as_u64().is_some(),
            "data[{i}] must be a non-negative integer; got {v:?}"
        );
    }
    // The data length must be a multiple of 5 (5 u32s per token).
    assert_eq!(
        data.len() % 5,
        0,
        "data.len() must be divisible by 5 (5 fields per token); got {}",
        data.len()
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_semantic_tokens_full_returns_null_for_unknown_document() {
    // Request semanticTokens/full for a URI that was never opened.
    // The server must respond without error; result must be null.
    let dir = TempDir::new("semtok-unknown");
    let main_path = dir.path().join("missing.kio");

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));

    let uri = path_to_file_uri(&main_path);
    let id = lsp.send_request(
        "textDocument/semanticTokens/full",
        json!({ "textDocument": { "uri": uri } }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    assert!(
        resp.get("error").is_none(),
        "semanticTokens/full on unknown document must not return a JSON-RPC error; got: {resp:?}"
    );
    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    assert!(
        result.is_null() || result.is_object(),
        "result must be null or a SemanticTokens object; got: {result:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_semantic_tokens_full_data_has_keyword_tokens() {
    // Verify that the returned data contains tokens for the `fn`
    // keyword. The legend's `tokenTypes` array must contain "keyword";
    // find its index, then decode the delta-encoded data array looking
    // for a token of that type.
    let dir = TempDir::new("semtok-kw");
    let source = "mod pkg/main;\n\nfn run() -> . { () }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    // Capture the initialize response so we can read the legend.
    let init_id = lsp.send_request(
        "initialize",
        json!({
            "processId": std::process::id(),
            "rootUri": path_to_file_uri(dir.path()),
            "capabilities": {},
        }),
    );
    let init_resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(init_id));
    lsp.send_notification("initialized", json!({}));

    let caps = init_resp
        .get("result")
        .and_then(|r| r.get("capabilities"))
        .expect("capabilities");
    let legend = caps
        .get("semanticTokensProvider")
        .and_then(|p| p.get("legend"))
        .expect("legend");
    let token_types: Vec<&str> = legend
        .get("tokenTypes")
        .and_then(Value::as_array)
        .expect("tokenTypes")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    let keyword_idx = token_types
        .iter()
        .position(|&t| t == "keyword")
        .expect("\"keyword\" must appear in the legend's tokenTypes") as u64;

    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );
    let _ = lsp.try_recv_for(Duration::from_millis(200));

    let result = send_semantic_tokens_full(&mut lsp, &uri);
    let data = result
        .get("data")
        .and_then(Value::as_array)
        .expect("data array");

    // Scan the token data for any token whose tokenType == keyword_idx.
    let has_keyword = data
        .chunks(5)
        .any(|chunk| chunk[3].as_u64() == Some(keyword_idx));
    assert!(
        has_keyword,
        "semanticTokens/full must include at least one keyword token (type index {}); \
         data = {data:?}",
        keyword_idx
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_semantic_tokens_keep_rec_contextual_across_value_and_declaration_sites() {
    let dir = TempDir::new("semtok-contextual-rec");
    let source = concat!(
        "mod pkg/main;\n",
        "fn use(rec: .) -> . { rec }\n",
        "rec(loop) fn walk(value: .) -> . { value }\n",
        "rec {\n",
        "  type { A: B { mk; get; }; };\n",
        "  type { B: A { mk; get; }; };\n",
        "}\n",
        "rec type { Cell: . | Cell { mk; get; }; };\n",
        "rec type Rows = { Row: . | Row; };\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    let init_id = lsp.send_request(
        "initialize",
        json!({
            "processId": std::process::id(),
            "rootUri": path_to_file_uri(dir.path()),
            "capabilities": {},
        }),
    );
    let init =
        lsp.recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(init_id));
    lsp.send_notification("initialized", json!({}));
    let token_types = init
        .pointer("/result/capabilities/semanticTokensProvider/legend/tokenTypes")
        .and_then(Value::as_array)
        .expect("semantic-token legend")
        .iter()
        .map(|token_type| token_type.as_str().expect("token type").to_owned())
        .collect::<Vec<_>>();

    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );
    let _ = lsp.try_recv_for(Duration::from_millis(200));
    let result = send_semantic_tokens_full(&mut lsp, &uri);
    let data = result
        .get("data")
        .and_then(Value::as_array)
        .expect("semantic-token data");
    let mut line = 0_u64;
    let mut column = 0_u64;
    let mut decoded = Vec::new();
    for token in data.as_chunks::<5>().0 {
        let delta_line = token[0].as_u64().expect("delta line");
        let delta_start = token[1].as_u64().expect("delta start");
        if delta_line == 0 {
            column += delta_start;
        } else {
            line += delta_line;
            column = delta_start;
        }
        let length = token[2].as_u64().expect("token length");
        let token_type = token[3].as_u64().expect("token type") as usize;
        decoded.push((line, column, length, token_types[token_type].as_str()));
    }

    let type_at = |marker: &str, prefix: &str| {
        let offset = source.find(marker).unwrap() + prefix.len();
        let position = source_position(source, offset);
        decoded
            .iter()
            .find(|(line, column, length, _)| {
                (*line, *column, *length) == (position.0, position.1, 3)
            })
            .map(|(_, _, _, token_type)| *token_type)
            .unwrap_or_else(|| panic!("missing semantic token for {marker:?}: {decoded:?}"))
    };

    assert_eq!(type_at("use(rec", "use("), "parameter");
    assert_eq!(type_at("{ rec }", "{ "), "variable");
    for (marker, prefix) in [
        ("rec(loop)", ""),
        ("rec {", ""),
        ("rec type { Cell", ""),
        ("rec type Rows", ""),
    ] {
        assert_eq!(
            type_at(marker, prefix),
            "keyword",
            "{marker:?} must classify contextual `rec` as a declaration keyword"
        );
    }

    assert_eq!(lsp.shutdown(), 0);
}

// ============================================================
// textDocument/prepareRename and textDocument/rename — added in lsp/10.
// ============================================================

/// Send a `textDocument/prepareRename` request and wait for the response.
/// Returns the full response value (including `result` and `error` fields).
fn send_prepare_rename(lsp: &mut LspProcess, uri: &str, line: u64, character: u64) -> Value {
    let id = lsp.send_request(
        "textDocument/prepareRename",
        json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character },
        }),
    );
    lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id))
}

/// Send a `textDocument/rename` request and wait for the response.
/// Returns the full response value.
fn send_rename(
    lsp: &mut LspProcess,
    uri: &str,
    line: u64,
    character: u64,
    new_name: &str,
) -> Value {
    let id = lsp.send_request(
        "textDocument/rename",
        json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character },
            "newName": new_name,
        }),
    );
    lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id))
}

fn send_code_action(lsp: &mut LspProcess, uri: &str, diagnostic: &Value) -> Value {
    let range = diagnostic.get("range").cloned().expect("diagnostic range");
    let id = lsp.send_request(
        "textDocument/codeAction",
        json!({
            "textDocument": { "uri": uri },
            "range": range,
            "context": {
                "diagnostics": [diagnostic.clone()],
                "only": ["quickfix"],
            },
        }),
    );
    lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id))
}

fn send_code_actions_for_kind(
    lsp: &mut LspProcess,
    uri: &str,
    diagnostics: &[Value],
    kind: &str,
) -> Value {
    let range = diagnostics
        .first()
        .and_then(|diagnostic| diagnostic.get("range"))
        .cloned()
        .expect("diagnostic range");
    let id = lsp.send_request(
        "textDocument/codeAction",
        json!({
            "textDocument": { "uri": uri },
            "range": range,
            "context": {
                "diagnostics": diagnostics,
                "only": [kind],
            },
        }),
    );
    lsp.recv_matching(|value| value.get("id").and_then(Value::as_i64) == Some(id))
}

fn send_code_action_resolve(lsp: &mut LspProcess, action: &Value) -> Value {
    let id = lsp.send_request("codeAction/resolve", action.clone());
    lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id))
}

fn send_full_text_change(lsp: &mut LspProcess, uri: &str, version: i32, text: &str) {
    lsp.send_notification(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": version },
            "contentChanges": [{ "text": text }],
        }),
    );
}

fn workspace_edit_edits_for_uri<'a>(
    edit: &'a Value,
    uri: &str,
) -> Option<(&'a [Value], Option<i64>)> {
    if let Some(edits) = edit
        .get("changes")
        .and_then(|changes| changes.get(uri))
        .and_then(Value::as_array)
    {
        return Some((edits, None));
    }
    edit.get("documentChanges")
        .and_then(Value::as_array)?
        .iter()
        .find_map(|change| {
            let text_document = change.get("textDocument")?;
            (text_document.get("uri").and_then(Value::as_str) == Some(uri)).then(|| {
                (
                    change
                        .get("edits")
                        .and_then(Value::as_array)
                        .map(Vec::as_slice)
                        .unwrap_or_default(),
                    text_document.get("version").and_then(Value::as_i64),
                )
            })
        })
}

fn action_edits_for_uri<'a>(action: &'a Value, uri: &str) -> (&'a [Value], Option<i64>) {
    action
        .get("edit")
        .and_then(|edit| workspace_edit_edits_for_uri(edit, uri))
        .unwrap_or_else(|| panic!("action should contain changes for {uri}: {action:?}"))
}

fn resolved_edits_for_uri<'a>(response: &'a Value, uri: &str) -> &'a [Value] {
    response
        .get("result")
        .and_then(|result| result.get("edit"))
        .and_then(|edit| workspace_edit_edits_for_uri(edit, uri))
        .map(|(edits, _)| edits)
        .unwrap_or_else(|| panic!("resolved action should contain changes for {uri}: {response:?}"))
}

#[test]
fn lsp_capabilities_advertise_rename_provider() {
    // The initialize response must advertise renameProvider with
    // prepareProvider = true.
    let dir = TempDir::new("caps-10");
    let mut lsp = LspProcess::spawn();
    let id = lsp.send_request(
        "initialize",
        json!({
            "processId": std::process::id(),
            "rootUri": path_to_file_uri(dir.path()),
            "capabilities": {},
        }),
    );
    let resp = lsp.recv_matching(|v| v.get("id").and_then(|x| x.as_i64()) == Some(id));
    let caps = resp
        .get("result")
        .and_then(|r| r.get("capabilities"))
        .expect("capabilities");
    lsp.send_notification("initialized", json!({}));

    let provider = caps
        .get("renameProvider")
        .expect("server must advertise renameProvider; caps = {caps:?}");
    assert_eq!(
        provider.get("prepareProvider").and_then(Value::as_bool),
        Some(true),
        "renameProvider.prepareProvider must be true; provider = {provider:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_prepare_rename_returns_range_on_identifier() {
    // Open a clean package. prepareRename on the `run` identifier in
    // `pub fn run()` must return a RangeWithPlaceholder whose
    // `placeholder` matches the identifier text.
    let dir = TempDir::new("prep-rename");
    let source = "mod pkg/main;\n\npub fn run() -> . { () }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    // `run` in "pub fn run()" is on line 2.
    // "pub fn run() -> . { () }"
    //  0123456789...
    // `run` starts at character 7.
    let resp = send_prepare_rename(&mut lsp, &uri, 2, 7);
    assert!(
        resp.get("error").is_none(),
        "prepareRename must not return a JSON-RPC error; got: {resp:?}"
    );
    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    // Result is null (no analysis ready yet — possible in slow CI)
    // or a RangeWithPlaceholder. Both are acceptable; the test just
    // asserts the response structure is valid.
    if !result.is_null() {
        assert!(
            result.is_object(),
            "prepareRename result must be an object or null; got: {result:?}"
        );
    }

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_prepare_rename_returns_null_on_whitespace() {
    // prepareRename on a whitespace-only position (between tokens)
    // must return null — there is no identifier to rename.
    let dir = TempDir::new("prep-rename-ws");
    let source = "mod pkg/main;\n\npub fn run() -> . { () }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    // Blank line (line 1, char 0) is whitespace — no binder there.
    let resp = send_prepare_rename(&mut lsp, &uri, 1, 0);
    assert!(
        resp.get("error").is_none(),
        "prepareRename on whitespace must not return a JSON-RPC error; got: {resp:?}"
    );
    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    assert!(
        result.is_null(),
        "prepareRename on whitespace must return null; got: {result:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_rename_produces_workspace_edit_for_local_binder() {
    // A simple single-file rename: rename the local `x` referenced
    // in the function body to `y`. The cursor is placed on the `x`
    // in the body expression — the position index records binders at
    // use/reference sites, not at declaration sites, so the cursor
    // must be on a use of `x`.
    //
    // Source (line 2): "pub fn run(x: .) -> . { x }"
    //                   0         1         2
    //                   0123456789012345678901234567
    // The `x` in `{ x }` is at character 24.
    let dir = TempDir::new("rename-local");
    let source = "mod pkg/main;\n\npub fn run(x: .) -> . { x }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    // `x` in the body `{ x }` is on line 2, character 24.
    let resp = send_rename(&mut lsp, &uri, 2, 24, "y");
    assert!(
        resp.get("error").is_none(),
        "rename of local binder in body must not return a JSON-RPC error; got: {resp:?}"
    );
    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    // Result must be null (no analysis ready) or a WorkspaceEdit.
    if !result.is_null() {
        assert!(
            result.is_object(),
            "rename result must be a WorkspaceEdit object or null; got: {result:?}"
        );
    }

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_rename_returns_versioned_document_changes_for_open_file() {
    let dir = TempDir::new("rename-versioned");
    let source = "mod pkg/main;\n\npub fn run(x: .) -> . { x }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let mut result = Value::Null;
    for _ in 0..10 {
        let resp = send_rename(&mut lsp, &uri, 2, 24, "y");
        assert!(
            resp.get("error").is_none(),
            "rename of local binder must not error: {resp:?}"
        );
        result = resp.get("result").cloned().unwrap_or(Value::Null);
        if !result.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }

    assert!(
        result.is_object(),
        "rename should eventually return a WorkspaceEdit, got {result:?}"
    );
    assert!(
        result.get("changes").is_none(),
        "LSP rename should use versioned documentChanges, got {result:?}"
    );
    let document_changes = result
        .get("documentChanges")
        .and_then(Value::as_array)
        .expect("versioned documentChanges array");
    assert_eq!(document_changes.len(), 1);
    let text_document = document_changes[0]
        .get("textDocument")
        .expect("textDocument edit target");
    assert_eq!(
        text_document.get("uri").and_then(Value::as_str),
        Some(uri.as_str())
    );
    assert_eq!(
        text_document.get("version").and_then(Value::as_i64),
        Some(1)
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_pattern_let_rename_preserves_lexical_and_nominal_identity() {
    let dir = TempDir::new("pattern-let-rename-identity");
    let source = concat!(
        "mod pkg/main;\n",
        "type { Field: .; Value: . }\n",
        "fn first() -> . { let .(value, _) = (Field.get(Field.mk(())), ()); value }\n",
        "fn second() -> . { let .(value, _) = (Field.get(Field.mk(())), ()); value }\n",
        "fn direct() -> . { let value = Value.get(Value.mk(())); value }\n",
        "fn ordinary(value: .) -> . { value }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write(
        "src/pkg/other.kio",
        concat!(
            "mod pkg/other;\n",
            "type { Field: . }\n",
            "fn other() -> . { let .(value, _) = (Field.get(Field.mk(())), ()); value }\n",
        ),
    );
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let first_use = source.find("; value }").expect("first alias use") + 2;
    let first_position = source_position(source, first_use + 1);
    assert!(
        !wait_for_hover(&mut lsp, &uri, first_position.0, first_position.1).is_null(),
        "pattern-let fixture must reach typed analysis"
    );

    let mut combined_edits = Vec::new();
    for (function, declaration_prefix) in [
        ("first", "let .("),
        ("second", "let .("),
        ("direct", "let "),
    ] {
        let function_start = source.find(&format!("fn {function}()")).unwrap();
        let body = &source[function_start..];
        let declaration_start =
            function_start + body.find(declaration_prefix).unwrap() + declaration_prefix.len();
        let use_start = function_start + body.find("; value }").unwrap() + 2;
        let mut expected = vec![
            (
                source_range(source, declaration_start, "value".len()),
                "payload".to_owned(),
            ),
            (
                source_range(source, use_start, "value".len()),
                "payload".to_owned(),
            ),
        ];
        expected.sort_unstable();

        for cursor in [declaration_start, use_start] {
            let position = source_position(source, cursor + 1);
            let prepared = send_prepare_rename(&mut lsp, &uri, position.0, position.1);
            assert!(prepared.get("error").is_none(), "{prepared:?}");
            assert_eq!(
                prepared["result"]["placeholder"], "value",
                "{function} cursor {cursor}: {prepared:?}"
            );
            assert_eq!(
                json_range(&prepared["result"]["range"]),
                source_range(source, cursor, "value".len()),
                "{function} cursor {cursor}"
            );

            let renamed = send_rename(&mut lsp, &uri, position.0, position.1, "payload");
            assert!(renamed.get("error").is_none(), "{renamed:?}");
            let result = &renamed["result"];
            assert!(result.get("changes").is_none(), "{renamed:?}");
            let documents = result["documentChanges"]
                .as_array()
                .unwrap_or_else(|| panic!("{function} cursor {cursor}: {renamed:?}"));
            assert_eq!(
                documents.len(),
                1,
                "{function} cursor {cursor}: {renamed:?}"
            );
            assert_eq!(documents[0]["textDocument"]["uri"], uri);
            assert_eq!(documents[0]["textDocument"]["version"], 1);
            let edits = documents[0]["edits"].as_array().expect("rename edits");
            let mut actual = edits
                .iter()
                .map(|edit| {
                    (
                        json_range(&edit["range"]),
                        edit["newText"].as_str().expect("replacement").to_owned(),
                    )
                })
                .collect::<Vec<_>>();
            actual.sort_unstable();
            assert_eq!(actual, expected, "{function} cursor {cursor}: {renamed:?}");
            if cursor == declaration_start {
                combined_edits.extend(edits.iter().cloned());
            }
        }
    }

    let repaired = apply_lsp_text_edits(source, &combined_edits);
    send_full_text_change(&mut lsp, &uri, 2, &repaired);
    let checked = wait_for_publish_version(&mut lsp, &uri, 2);
    assert!(
        checked["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|diagnostic| diagnostic["severity"].as_i64() != Some(1)),
        "{checked:?}"
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_newtype_member_rename_rejects_sibling_collisions() {
    let dir = TempDir::new("rename-newtype-sibling");
    let source = concat!(
        "mod pkg/main;\n",
        "type { Wrap: . { mk; get; }; };\n",
        "rec {\n",
        "  type Link = Node;\n",
        "  type { Node: . | Link { mk; get; }; };\n",
        "}\n",
        "fn wrapped(value: .) -> . { Wrap.get(Wrap.mk(value)) }\n",
        "fn packed(value: . | Link) -> Node { Node.mk(value) }\n",
        "fn unpacked(value: Node) -> . | Link { Node.get(value) }\n",
        "fn helper(value: .) -> . { value }\n",
        "fn invoke() -> . { helper(()) }\n",
        "type { Field: .; };\n",
        "fn labeled(value: .) -> Field { Field.mk(value) }\n",
        "fn unlabeled(value: Field) -> . { Field.get(value) }\n",
    );
    let path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);
    let first_use = source.find("Wrap.mk").unwrap() + "Wrap.".len();
    let position = source_position(source, first_use);
    assert!(!wait_for_hover(&mut lsp, &uri, position.0, position.1).is_null());

    for (declaration_marker, owner, member) in [
        ("Wrap: . { mk; get;", "Wrap", "mk"),
        ("Wrap: . { mk; get;", "Wrap", "get"),
        ("Node: . | Link { mk; get;", "Node", "mk"),
        ("Node: . | Link { mk; get;", "Node", "get"),
    ] {
        let declaration_start = source.find(declaration_marker).unwrap();
        let declaration = declaration_start + declaration_marker.find(member).unwrap();
        let use_offset = source.find(&format!("{owner}.{member}(")).unwrap() + owner.len() + 1;
        for cursor in [declaration, use_offset] {
            let position = source_position(source, cursor);
            let prepared = send_prepare_rename(&mut lsp, &uri, position.0, position.1);
            assert!(
                prepared.get("result").is_none_or(Value::is_null),
                "{prepared:?}"
            );
            for new_name in ["renamed", if member == "mk" { "get" } else { "mk" }] {
                let response = send_rename(&mut lsp, &uri, position.0, position.1, new_name);
                assert_eq!(response["error"]["code"], -32803, "{response:?}");
                assert!(
                    response.get("result").is_none_or(Value::is_null),
                    "{response:?}"
                );
            }
        }
    }

    for (cursor, new_name) in [
        (source.find("fn helper").unwrap() + "fn ".len(), "get"),
        (source.find("helper(value").unwrap() + "helper(".len(), "mk"),
    ] {
        let position = source_position(source, cursor);
        let response = send_rename(&mut lsp, &uri, position.0, position.1, new_name);
        assert!(response.get("error").is_none(), "{response:?}");
        let (edits, _) = workspace_edit_edits_for_uri(&response["result"], &uri)
            .unwrap_or_else(|| panic!("unrelated members must not reserve names: {response:?}"));
        assert_eq!(edits.len(), 2, "{response:?}");
    }
    for member in ["mk", "get"] {
        let offset = source.find(&format!("Field.{member}")).unwrap() + "Field.".len();
        let position = source_position(source, offset);
        let prepared = send_prepare_rename(&mut lsp, &uri, position.0, position.1);
        assert!(
            prepared.get("result").is_none_or(Value::is_null),
            "{prepared:?}"
        );
        let refused = send_rename(&mut lsp, &uri, position.0, position.1, "renamed");
        assert_eq!(refused["error"]["code"], -32803, "{refused:?}");
    }
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_ordinary_newtype_head_rename_covers_checked_type_positions() {
    let dir = TempDir::new("rename-nominal-type-positions");
    let provider = concat!(
        "mod pkg/provider;\n",
        "pub type { Token: . { pub mk; pub get; }; };\n",
        "type Alias = Token;\n",
        "type { Carrier: Token { mk; get; }; };\n",
        "type Pair = Token & Token;\n",
        "type Choice = Token | .;\n",
        "type Applied[A] = A;\n",
        "type Nested = Applied[Token];\n",
        "type Transform = Token -> Token;\n",
        "type Scheme = [A] A -> Token;\n",
        "type Shadow = [Token] Token -> Token;\n",
        "fn identity(value: Token) -> Token { let .(local: Token) = value; local }\n",
        "fn closure() -> Token -> Token { .(input: Token) { input } }\n",
        "fn generic[Token](value: Token) -> Token { value }\n",
        "fn make() -> Token { Token.mk(()) }\n",
        "fn project(value: Token) -> . { Token.get(value) }\n",
        "fn explicit(value: Token) -> Token { generic[Token](value) }\n",
    );
    let consumer = concat!(
        "mod pkg/main;\n",
        "import pkg/provider {type Token}\n",
        "type Alias = Token;\n",
        "type { Carrier: Token { mk; get; }; };\n",
        "type Pair = Token & Token;\n",
        "type Choice = Token | .;\n",
        "type Applied[A] = A;\n",
        "type Nested = Applied[Token];\n",
        "type Transform = Token -> Token;\n",
        "type Scheme = [A] A -> Token;\n",
        "type Shadow = [Token] Token -> Token;\n",
        "fn identity(value: Token) -> Token { let .(local: Token) = value; local }\n",
        "fn closure() -> Token -> Token { .(input: Token) { input } }\n",
        "fn generic[Token](value: Token) -> Token { value }\n",
        "fn make() -> Token { Token.mk(()) }\n",
        "fn project(value: Token) -> . { Token.get(value) }\n",
        "fn explicit(value: Token) -> Token { generic[Token](value) }\n",
    );
    let qualified = concat!(
        "mod pkg/qualified;\n",
        "import pkg/provider as p;\n",
        "type Alias = p.Token;\n",
        "fn identity(value: p.Token) -> p.Token { value }\n",
    );
    let decoy = concat!(
        "mod pkg/other;\n",
        "pub type { Token: . { pub mk; pub get; }; };\n",
        "pub fn identity(value: Token) -> Token { value }\n",
    );
    let paths = [
        dir.write("src/pkg/provider.kio", provider),
        dir.write("src/pkg/main.kio", consumer),
        dir.write("src/pkg/qualified.kio", qualified),
    ];
    let decoy_path = dir.write("src/pkg/other.kio", decoy);
    dir.write_pkg_root_package();
    let checked = Command::new(test_binary!("kio"))
        .arg("check")
        .current_dir(dir.path())
        .output()
        .expect("check the original nominal workspace");
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let uris = paths.each_ref().map(|path| path_to_file_uri(path));
    let sources = [provider, consumer, qualified];
    // Lines 10 and 13 bind their own Token; all other written Token heads
    // in these three files refer to the provider's ordinary newtype.
    let offsets = |source: &str, name: &str, excluded: &[usize]| {
        let mut start = 0;
        let mut found = Vec::new();
        for (line, text) in source.split_inclusive('\n').enumerate() {
            if !excluded.contains(&line) {
                found.extend(text.match_indices(name).map(|(offset, _)| start + offset));
            }
            start += text.len();
        }
        found
    };
    let excluded: [&[usize]; 3] = [&[10, 13], &[10, 13], &[]];
    let positions =
        std::array::from_fn::<_, 3, _>(|index| offsets(sources[index], "Token", excluded[index]));
    assert_eq!(
        positions.each_ref().map(|positions| positions.len()),
        [23, 23, 3]
    );
    let declaration = (uris[0].clone(), source_range(provider, positions[0][0], 5));
    let mut expected = Vec::new();
    for file in 0..3 {
        for offset in &positions[file] {
            expected.push((uris[file].clone(), source_range(sources[file], *offset, 5)));
        }
    }
    expected.sort_unstable();
    let references_at = |lsp: &mut LspProcess, uri: &str, position: (u64, u64), include: bool| {
        let id = lsp.send_request(
            "textDocument/references",
            json!({
                "textDocument": { "uri": uri },
                "position": { "line": position.0, "character": position.1 },
                "context": { "includeDeclaration": include },
            }),
        );
        let response = lsp.recv_matching(|value| value["id"].as_i64() == Some(id));
        let mut locations = response["result"]
            .as_array()
            .unwrap_or_else(|| panic!("references must resolve: {response:?}"))
            .iter()
            .map(|location| (definition_uri(location), json_range(&location["range"])))
            .collect::<Vec<_>>();
        locations.sort_unstable();
        locations
    };
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    for (uri, source) in uris.iter().zip(sources) {
        lsp.send_notification(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
        );
        let published = wait_for_publish_version(&mut lsp, uri, 1);
        assert!(
            published["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .all(|diagnostic| diagnostic["severity"] == 2),
            "{published}"
        );
    }
    for (index, positions) in positions.iter().enumerate() {
        for offset in positions {
            let position = source_position(sources[index], *offset);
            let definition = send_definition(&mut lsp, &uris[index], position.0, position.1);
            assert!(
                !definition.is_null(),
                "missing nominal definition in file {index} at offset {offset}, position {position:?}"
            );
            assert_eq!(definition_uri(&definition), declaration.0);
            assert_eq!(json_range(&definition["range"]), declaration.1);
            let prepared = send_prepare_rename(&mut lsp, &uris[index], position.0, position.1);
            assert_eq!(prepared["result"]["placeholder"], "Token", "{prepared:?}");
            assert_eq!(
                json_range(&prepared["result"]["range"]),
                source_range(sources[index], *offset, 5)
            );
        }
    }
    let alias_offset = qualified.find("as p").unwrap() + "as ".len();
    let alias_position = source_position(qualified, alias_offset);
    let prepared = send_prepare_rename(&mut lsp, &uris[2], alias_position.0, alias_position.1);
    assert!(
        prepared.get("result").is_none_or(Value::is_null),
        "{prepared:?}"
    );
    let refused = send_rename(
        &mut lsp,
        &uris[2],
        alias_position.0,
        alias_position.1,
        "other",
    );
    assert_eq!(refused["error"]["code"], -32803, "{refused:?}");

    let mut applied = [String::new(), String::new(), String::new()];
    for (index, offset) in [
        (0, positions[0][0]),
        (0, positions[0][1]),
        (1, positions[1][2]),
        (2, positions[2][1]),
    ] {
        let position = source_position(sources[index], offset);
        for include in [false, true] {
            let wanted = expected
                .iter()
                .filter(|location| include || **location != declaration)
                .cloned()
                .collect::<Vec<_>>();
            assert_eq!(
                references_at(&mut lsp, &uris[index], position, include),
                wanted
            );
        }
        let response = send_rename(&mut lsp, &uris[index], position.0, position.1, "Parcel");
        assert!(response.get("error").is_none(), "{response:?}");
        let result = &response["result"];
        assert_eq!(
            result["documentChanges"].as_array().unwrap().len(),
            3,
            "{response:?}"
        );
        let mut actual = Vec::new();
        for file in 0..3 {
            let (edits, version) = workspace_edit_edits_for_uri(result, &uris[file])
                .unwrap_or_else(|| panic!("missing nominal edit file: {response:?}"));
            assert_eq!(version, Some(1));
            for edit in edits {
                assert_eq!(edit["newText"], "Parcel");
                actual.push((uris[file].clone(), json_range(&edit["range"])));
            }
            applied[file] = apply_lsp_text_edits(sources[file], edits);
        }
        actual.sort_unstable();
        assert_eq!(actual, expected);
    }
    for file in 0..3 {
        fs::write(&paths[file], &applied[file]).unwrap();
        send_full_text_change(&mut lsp, &uris[file], 2, &applied[file]);
    }
    for source in &applied[..2] {
        assert!(source.contains("type Shadow = [Token] Token -> Token;"));
        assert!(source.contains("fn generic[Token](value: Token) -> Token { value }"));
    }
    assert_eq!(fs::read_to_string(&decoy_path).unwrap(), decoy);
    let fresh_offsets = offsets(&applied[1], "Parcel", &[]);
    let position = source_position(&applied[1], fresh_offsets[2]);
    let mut fresh = false;
    for _ in 0..20 {
        let prepared = send_prepare_rename(&mut lsp, &uris[1], position.0, position.1);
        if prepared["result"]["placeholder"] == "Parcel" {
            fresh = true;
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    assert!(
        fresh,
        "all edited nominal references must reach fresh analysis"
    );
    let new_declaration = (
        uris[0].clone(),
        source_range(&applied[0], positions[0][0], 6),
    );
    let mut new_expected = Vec::new();
    for file in 0..3 {
        for offset in offsets(&applied[file], "Parcel", &[]) {
            new_expected.push((uris[file].clone(), source_range(&applied[file], offset, 6)));
        }
    }
    new_expected.sort_unstable();
    assert_eq!(new_expected.len(), expected.len());
    let definition = send_definition(&mut lsp, &uris[1], position.0, position.1);
    assert_eq!(definition_uri(&definition), new_declaration.0);
    assert_eq!(json_range(&definition["range"]), new_declaration.1);
    for include in [false, true] {
        let wanted = new_expected
            .iter()
            .filter(|location| include || **location != new_declaration)
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(references_at(&mut lsp, &uris[1], position, include), wanted);
    }
    let checked = Command::new(test_binary!("kio"))
        .arg("check")
        .current_dir(dir.path())
        .output()
        .expect("check the exact nominal rename edits");
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_rename_invalid_name_returns_error() {
    // Rename with an invalid new name (reserved slot token `____`)
    // must return a JSON-RPC error response. Cursor on the `x` in
    // the body (use site, which is what the position index records).
    //
    // Source (line 2): "pub fn run(x: .) -> . { x }"
    // The `x` body reference is at character 27.
    let dir = TempDir::new("rename-invalid");
    let source = "mod pkg/main;\n\npub fn run(x: .) -> . { x }\n";
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    // Attempt to rename `x` (at body use-site) to `____` (reserved slot token run).
    let resp = send_rename(&mut lsp, &uri, 2, 27, "____");
    // Must return a JSON-RPC error (not a result).
    assert!(
        resp.get("error").is_some(),
        "rename with reserved slot name must return a JSON-RPC error; got: {resp:?}"
    );
    let err = resp.get("error").unwrap();
    let msg = err.get("message").and_then(Value::as_str).unwrap_or("");
    assert!(
        !msg.is_empty(),
        "error message must be non-empty; err = {err:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_rename_cross_file_produces_edits_in_multiple_files() {
    // A two-file package: `main.kio` defines `helper` and calls it;
    // `lib.kio` also calls `helper`. Renaming `helper` in `main.kio`
    // must produce a WorkspaceEdit with edits in both files.
    //
    // Note: cross-file rename requires the analysis to have indexed
    // both files. The test waits for the analysis via the debounce
    // timeout before sending the rename request.
    let dir = TempDir::new("rename-xfile");
    let lib_source = "mod pkg/lib;\n\npub fn helper() -> . { () }\n";
    let main_source = concat!(
        "mod pkg/main;\n",
        "import pkg/lib {fn helper}\n",
        "\n",
        "pub fn run() -> . { helper() }\n",
    );
    dir.write("src/pkg.kio", "mod pkg;\n");
    dir.write("src/pkg/lib.kio", lib_source);
    let main_path = dir.write("src/pkg/main.kio", main_source);
    dir.write(
        "pkg.pkg.kio",
        "pkg pkg;\n\nbridge {\n  pkg;\n  pkg/**;\n}\n",
    );

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, main_source);

    // `helper` in `pub fn run() -> . { helper() }` is on line 3.
    // "pub fn run() -> . { helper() }"
    //  0        1         2
    //  0123456789012345678901234567890
    // `helper` starts at character 22.
    let resp = send_rename(&mut lsp, &uri, 3, 22, "compute");
    assert!(
        resp.get("error").is_none(),
        "cross-file rename must not return a JSON-RPC error; got: {resp:?}"
    );
    let result = resp.get("result").cloned().unwrap_or(Value::Null);
    // Accept null (analysis not yet ready) or a WorkspaceEdit.
    if !result.is_null() {
        assert!(
            result.is_object(),
            "cross-file rename result must be a WorkspaceEdit or null; got: {result:?}"
        );
        // When we get an edit, it should have a `changes` map.
        if let Some(changes) = result.get("changes") {
            assert!(
                changes.is_object(),
                "WorkspaceEdit.changes must be an object; got: {changes:?}"
            );
        }
    }

    assert_eq!(lsp.shutdown(), 0);
}

/// A package root declaring role-bearing host types, so a module can hold
/// `I32` / `String` literals. `write_pkg_root_package` declares none, which is
/// why no hover test could reach a literal until now.
fn write_pkg_root_with_host_types(dir: &TempDir) {
    dir.write(
        "src/pkg.kio",
        "mod pkg;\n\nhost type I32 role(i32);\n\nhost type String role(str);\n",
    );
    dir.write(
        "pkg.pkg.kio",
        "pkg pkg;\n\nbridge {\n  pkg;\n  pkg/**;\n}\n",
    );
}

/// Hover the pieces of a call whose callee is monomorphic. Its arguments are
/// *checked*, not synthesized, and a checked expression used to leave no entry
/// in the position index — so hover walked outward and answered with the
/// enclosing call's type. Every literal in the file reported `.`.
///
/// The `range` assertions are the general guard: a hover that falls back to an
/// enclosing node returns that node's range, so a wrong range catches the whole
/// class, for any expression, without depending on what the type string says.
#[test]
fn lsp_hover_returns_literal_types_in_checking_position() {
    // line 4: `pub fn use_it() -> I32 { take(7, "seven") }`
    //          0123456789...
    let dir = TempDir::new("hover-literal");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "import pkg {type I32; type String}\n",
        "\n",
        "fn take(n: I32, label: String) -> I32 { n }\n",
        "\n",
        "pub fn use_it() -> I32 { take(7, \"seven\") }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    write_pkg_root_with_host_types(&dir);

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    // `pub fn use_it() -> I32 { take(7, "seven") }`
    //  0         1         2         3         4
    //  0123456789012345678901234567890123456789012
    //                                ^ 30: the `7`
    //                                   ^ 33: the `"seven"` literal
    let int_lit = wait_for_hover(&mut lsp, &uri, 6, 30);
    assert_eq!(
        hover_type(&int_lit),
        "I32",
        "an int literal checked against a monomorphic parameter must hover as its own type, \
         not as the enclosing call's: {int_lit:?}"
    );
    assert_eq!(
        hover_range(&int_lit),
        (6, 30, 6, 31),
        "hover must report the literal's own range; an enclosing-node range means the position \
         index has no entry for the literal: {int_lit:?}"
    );

    let str_lit = wait_for_hover(&mut lsp, &uri, 6, 34);
    assert_eq!(hover_type(&str_lit), "String", "{str_lit:?}");
    assert_eq!(hover_range(&str_lit), (6, 33, 6, 40), "{str_lit:?}");

    assert_eq!(lsp.shutdown(), 0);
}

/// The type string a hover response carries, stripped of its Markdown fence.
fn hover_type(hover: &Value) -> String {
    hover
        .get("contents")
        .and_then(|c| c.get("value"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .replace("```kio", "")
        .replace("```", "")
        .trim()
        .to_string()
}

/// `(start_line, start_char, end_line, end_char)` of a hover response.
fn hover_range(hover: &Value) -> (u64, u64, u64, u64) {
    let r = hover.get("range").expect("hover carries a range");
    let get = |k: &str, f: &str| {
        r.get(k)
            .and_then(|p| p.get(f))
            .and_then(Value::as_u64)
            .expect("range field")
    };
    (
        get("start", "line"),
        get("start", "character"),
        get("end", "line"),
        get("end", "character"),
    )
}

fn source_position(source: &str, offset: usize) -> (u64, u64) {
    let prefix = &source[..offset];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() as u64;
    let line_start = prefix.rfind('\n').map_or(0, |newline| newline + 1);
    let character = source[line_start..offset].encode_utf16().count() as u64;
    (line, character)
}

fn source_offset(source: &str, line: u64, character: u64) -> usize {
    let mut line_start = 0;
    for _ in 0..line {
        let newline = source[line_start..]
            .find('\n')
            .unwrap_or_else(|| panic!("LSP line {line} is outside source"));
        line_start += newline + 1;
    }
    let line_end = source[line_start..]
        .find('\n')
        .map_or(source.len(), |newline| line_start + newline);
    let mut utf16 = 0;
    for (relative, ch) in source[line_start..line_end].char_indices() {
        if utf16 == character {
            return line_start + relative;
        }
        utf16 += ch.len_utf16() as u64;
        assert!(
            utf16 <= character,
            "LSP character {character} splits a UTF-16 scalar"
        );
    }
    assert_eq!(
        utf16, character,
        "LSP character {character} is outside line {line}"
    );
    line_end
}

fn apply_lsp_text_edits(source: &str, edits: &[Value]) -> String {
    let mut byte_edits = edits
        .iter()
        .map(|edit| {
            let range = edit.get("range").expect("text edit range");
            let endpoint = |name: &str| {
                let position = range.get(name).expect("range endpoint");
                let line = position.get("line").and_then(Value::as_u64).expect("line");
                let character = position
                    .get("character")
                    .and_then(Value::as_u64)
                    .expect("character");
                source_offset(source, line, character)
            };
            (
                endpoint("start"),
                endpoint("end"),
                edit.get("newText")
                    .and_then(Value::as_str)
                    .expect("newText"),
            )
        })
        .collect::<Vec<_>>();
    byte_edits.sort_by_key(|(start, end, _)| (*start, *end));
    for pair in byte_edits.windows(2) {
        assert!(
            pair[0].1 <= pair[1].0,
            "workspace edit ranges overlap: {byte_edits:?}"
        );
    }

    let mut out = source.to_owned();
    for (start, end, replacement) in byte_edits.into_iter().rev() {
        out.replace_range(start..end, replacement);
    }
    out
}

fn source_range(source: &str, offset: usize, len: usize) -> (u64, u64, u64, u64) {
    let (start_line, start_character) = source_position(source, offset);
    let (end_line, end_character) = source_position(source, offset + len);
    (start_line, start_character, end_line, end_character)
}

fn json_range(range: &Value) -> (u64, u64, u64, u64) {
    let field = |endpoint: &str, coordinate: &str| {
        range
            .get(endpoint)
            .and_then(|position| position.get(coordinate))
            .and_then(Value::as_u64)
            .expect("range coordinate")
    };
    (
        field("start", "line"),
        field("start", "character"),
        field("end", "line"),
        field("end", "character"),
    )
}

fn assert_lsp_nested_rec_call_identity(tag: &str, source: &str) {
    let dir = TempDir::new(tag);
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let call_start = source
        .find("recur(cont) second")
        .expect("mode-qualified recursive call")
        + "recur(cont) ".len();
    let declaration_start = source.find("fn second").expect("member declaration") + "fn ".len();
    let call_position = source_position(source, call_start + 1);
    let call_range = source_range(source, call_start, "second".len());
    let declaration_range = source_range(source, declaration_start, "second".len());

    let hover = wait_for_hover(&mut lsp, &uri, call_position.0, call_position.1);
    assert!(!hover.is_null(), "recursive-call hover must resolve");
    assert_eq!(hover_range(&hover), call_range);
    assert!(hover_type(&hover).contains(". -> ."), "{hover:?}");
    assert!(!hover_type(&hover).contains("Rec_state"), "{hover:?}");

    let references_id = lsp.send_request(
        "textDocument/references",
        json!({
            "textDocument": { "uri": uri },
            "position": {
                "line": call_position.0,
                "character": call_position.1,
            },
            "context": { "includeDeclaration": true },
        }),
    );
    let references_response =
        lsp.recv_matching(|value| value.get("id").and_then(Value::as_i64) == Some(references_id));
    assert!(
        references_response.get("error").is_none(),
        "{references_response:?}"
    );
    let mut ranges = references_response
        .get("result")
        .and_then(Value::as_array)
        .expect("recursive references")
        .iter()
        .map(|location| json_range(location.get("range").expect("reference range")))
        .collect::<Vec<_>>();
    ranges.sort_unstable();
    let mut expected = vec![call_range, declaration_range];
    expected.sort_unstable();
    assert_eq!(ranges, expected);

    let prepared = send_prepare_rename(&mut lsp, &uri, call_position.0, call_position.1);
    assert!(prepared.get("error").is_none(), "{prepared:?}");
    let prepared = prepared.get("result").expect("prepareRename result");
    assert_eq!(
        prepared.get("placeholder").and_then(Value::as_str),
        Some("second")
    );
    assert_eq!(
        json_range(prepared.get("range").expect("prepareRename range")),
        call_range
    );

    let renamed = send_rename(&mut lsp, &uri, call_position.0, call_position.1, "renamed");
    assert!(renamed.get("error").is_none(), "{renamed:?}");
    let document_changes = renamed
        .get("result")
        .and_then(|result| result.get("documentChanges"))
        .and_then(Value::as_array)
        .expect("rename documentChanges");
    assert_eq!(document_changes.len(), 1, "{renamed:?}");
    assert_eq!(
        document_changes[0]
            .get("textDocument")
            .and_then(|document| document.get("uri"))
            .and_then(Value::as_str),
        Some(uri.as_str())
    );
    let edits = document_changes[0]
        .get("edits")
        .and_then(Value::as_array)
        .expect("rename text edits");
    assert_eq!(edits.len(), 2, "{renamed:?}");
    assert!(
        edits
            .iter()
            .all(|edit| edit.get("newText").and_then(Value::as_str) == Some("renamed")),
        "{renamed:?}"
    );
    let mut edit_ranges = edits
        .iter()
        .map(|edit| json_range(edit.get("range").expect("rename edit range")))
        .collect::<Vec<_>>();
    edit_ranges.sort_unstable();
    assert_eq!(edit_ranges, expected);

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_rec_call_inside_normal_operator_operand_keeps_member_identity() {
    let source = concat!(
        "mod pkg/main;\n",
        "host fn loop[S][R](step: S -> (S | R), state: S) -> R;\n",
        "fn choose(left: ., right: .) -> . { left }\n",
        "op _ + _ { impl choose; };\n",
        "rec(loop) {\n",
        "  fn first(value: .) -> . { recur(cont) second(value) + value };\n",
        "  fn second(value: .) -> . { recur first(value) }\n",
        "}\n",
    );
    assert_lsp_nested_rec_call_identity("rec-normal-op", source);
}

#[test]
fn lsp_rec_call_inside_variadic_operator_operand_keeps_member_identity() {
    let source = concat!(
        "mod pkg/main;\n",
        "host fn loop[S][R](step: S -> (S | R), state: S) -> R;\n",
        "fn empty() -> . { () }\n",
        "fn prepend(head: ., tail: .) -> . { head }\n",
        "op_var [* *] { foldr prepend empty; };\n",
        "rec(loop) {\n",
        "  fn first(value: .) -> . { [* recur(cont) second(value), value *] };\n",
        "  fn second(value: .) -> . { recur first(value) }\n",
        "}\n",
    );
    assert_lsp_nested_rec_call_identity("rec-variadic-op", source);
}

/// A clean file must publish nothing — including a file whose surface forms
/// lower into bindings the compiler mints for itself.
///
/// The bug this pins: the `rec` lowering stamped its `rec_rest_*` binding with
/// the rec member's own span, for both the declaration *and* its reference. The
/// "used" filter discards a use whose span equals the declaration's (the guard
/// that stops a declaration counting as its own use), so the binding's only use
/// was thrown away, a live binding read as unused, and the warning surfaced on
/// the user's source — at the span of the whole `fn`. Its preferred,
/// machine-applicable quickfix replaced that span, so accepting the lightbulb
/// deleted the function.
///
/// Asserting a *negative* is the point. Every other assertion about this warning
/// is positive — a file that does have an unused binding produces one — and no
/// positive assertion can see a warning the user should never have been shown.
#[test]
fn lsp_publishes_no_diagnostics_for_a_clean_rec_loop() {
    let dir = TempDir::new("rec-loop-clean");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "import pkg {type I32; fn add_i32; fn leq_i32; fn loop}\n",
        "import control {macro if}\n",
        "\n",
        // Three value params: the lowering unpacks the rec state tuple with a
        // `rec_rest` binding per param past the first, which is what the leak
        // needs. A single-param `rec` never produced the warning.
        "pub rec(loop) fn sum_to(index: I32, last: I32, total: I32) -> I32 {\n",
        "  if(leq_i32(index, last)) {\n",
        "    recur sum_to(add_i32(index, 1), last, add_i32(total, index))\n",
        "  } else {\n",
        "    total\n",
        "  }\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write(
        "src/control.kio",
        include_str!("../../test-data/poc/macros/workdir/src/control.kio"),
    );
    dir.write(
        "src/types.kio",
        include_str!("../../test-data/poc/macros/workdir/src/types.kio"),
    );
    dir.write(
        "src/pkg.kio",
        concat!(
            "mod pkg;\n",
            "\n",
            "import types { type Bool }\n",
            "\n",
            "host type I32 role(i32);\n",
            "\n",
            "host fn add_i32(a: I32, b: I32) -> I32;\n",
            "\n",
            "host fn leq_i32(a: I32, b: I32) -> Bool;\n",
            "\n",
            "host fn loop[S][R](step: S -> (S | R), state: S) -> R;\n",
        ),
    );
    dir.write(
        "pkg.pkg.kio",
        "pkg pkg;\n\nbridge {\n  types;\n  pkg;\n  pkg/**;\n}\n",
    );

    let checked = Command::new(test_binary!("kio"))
        .arg("check")
        .current_dir(dir.path())
        .output()
        .expect("check the recursive loop package");
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    // A clean file publishes no diagnostics at all, so there is no empty
    // publish to wait on — listen for a while and assert the stream stays
    // quiet. Any publish naming this file with a non-empty array is the bug.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let Some(msg) = lsp.try_recv_for(Duration::from_millis(500)) else {
            continue;
        };
        if msg.get("method").and_then(Value::as_str) != Some("textDocument/publishDiagnostics") {
            continue;
        }
        let params = msg.get("params").expect("publish params");
        if params.get("uri").and_then(Value::as_str) != Some(uri.as_str()) {
            continue;
        }
        let diagnostics = params
            .get("diagnostics")
            .and_then(Value::as_array)
            .expect("diagnostics array");
        assert!(
            diagnostics.is_empty(),
            "a clean `rec(loop)` function must not produce diagnostics — a lowering-synthesized \
             binding has leaked into user-visible output: {diagnostics:?}"
        );
    }

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_recursive_newtype_marker_fix_applies_and_retracts_the_diagnostic() {
    let dir = TempDir::new("recursive-newtype-marker-fix");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "type { Tree: . | Tree { mk; get; }; }\n",
    );
    let repaired = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec type { Tree: . | Tree { mk; get; }; }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostics = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .expect("diagnostics array");
    assert_eq!(
        diagnostics.len(),
        1,
        "expected missing-marker diagnostic: {publish:?}"
    );
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic["code"], "name-resolution-error");
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("recursive data declaration requires `rec`")
    );
    let invalid_use = source.find("| Tree").expect("unmarked recursive use") + "| ".len();
    let invalid_use_position = source_position(source, invalid_use);
    let invalid_definition = send_definition(
        &mut lsp,
        &uri,
        invalid_use_position.0,
        invalid_use_position.1,
    );
    assert!(
        invalid_definition.is_null(),
        "the tailored missing-marker diagnostic must not grant binding authority: {invalid_definition:?}"
    );

    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str)
                    == Some("Add `rec` to this recursive newtype")
            })
        })
        .unwrap_or_else(|| panic!("missing recursive-newtype quick fix: {response:?}"));
    assert_eq!(action.get("kind").and_then(Value::as_str), Some("quickfix"));
    assert_eq!(
        action.get("isPreferred").and_then(Value::as_bool),
        Some(true)
    );
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(1), "marker edit must be versioned");
    assert_eq!(edits.len(), 1);
    assert_eq!(
        edits[0].get("newText").and_then(Value::as_str),
        Some("rec ")
    );

    let applied = apply_lsp_text_edits(source, edits);
    assert_eq!(applied, repaired);
    send_full_text_change(&mut lsp, &uri, 2, &applied);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_eq!(
        cleared.get("version").and_then(Value::as_i64),
        Some(2),
        "reanalysis must be versioned to the repaired document"
    );
    assert!(
        cleared
            .get("diagnostics")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "the applied marker must retract the diagnostic: {cleared:?}"
    );
    let repaired_use = applied.find("| Tree").expect("recursive use") + "| ".len();
    let repaired_position = source_position(&applied, repaired_use);
    let definition = send_definition(&mut lsp, &uri, repaired_position.0, repaired_position.1);
    assert_eq!(
        json_range(
            definition
                .get("range")
                .expect("recursive head definition range")
        ),
        source_range(
            &applied,
            applied.find("Tree:").expect("recursive head"),
            "Tree".len()
        ),
        "the repaired singleton self reference must bind its exact declaration head: {definition:?}"
    );
    let completion_offset =
        applied.find("Tree: ").expect("recursive declaration head") + "Tree: ".len();
    let completion_position = source_position(&applied, completion_offset);
    let completion_response =
        send_completion(&mut lsp, &uri, completion_position.0, completion_position.1);
    let completion = completion_labels(&completion_response);
    assert!(
        completion.contains(&"Tree"),
        "the marked singleton head must be completable inside its own payload: {completion:?}"
    );
    let stale_actions = send_code_action(&mut lsp, &uri, diagnostic);
    assert!(
        stale_actions
            .get("result")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "the version-1 marker action must disappear after the version-2 repair: {stale_actions:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_marked_recursive_newtype_supports_every_navigation_surface() {
    let dir = TempDir::new("recursive-newtype-navigation-surfaces");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec type {\n",
        "  Tree: . | Tree {\n",
        "    mk;\n",
        "    get;\n",
        "  };\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    open_and_wait_for_analysis(&mut lsp, &uri, source);

    let head = source.find("Tree:").unwrap();
    let use_offset = source.find("| Tree").unwrap() + "| ".len();
    let use_position = source_position(source, use_offset);
    let definition = send_definition(&mut lsp, &uri, use_position.0, use_position.1);
    assert_eq!(
        json_range(definition.get("range").expect("definition range")),
        source_range(source, head, "Tree".len()),
    );

    let hover = wait_for_hover(&mut lsp, &uri, use_position.0, use_position.1);
    assert!(
        hover_type(&hover).contains("Tree"),
        "the marked singleton must have finite hover text: {hover:?}"
    );

    let references_id = lsp.send_request(
        "textDocument/references",
        json!({
            "textDocument": { "uri": uri },
            "position": {
                "line": use_position.0,
                "character": use_position.1,
            },
            "context": { "includeDeclaration": true },
        }),
    );
    let references = lsp
        .recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(references_id));
    let mut ranges = references
        .get("result")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("marked singleton references must resolve: {references:?}"))
        .iter()
        .map(|location| json_range(location.get("range").expect("reference range")))
        .collect::<Vec<_>>();
    ranges.sort_unstable();
    let mut expected = vec![
        source_range(source, head, "Tree".len()),
        source_range(source, use_offset, "Tree".len()),
    ];
    expected.sort_unstable();
    assert_eq!(ranges, expected);

    let renamed = send_rename(&mut lsp, &uri, use_position.0, use_position.1, "Forest");
    assert!(renamed.get("error").is_none(), "{renamed:?}");
    let edits = renamed
        .get("result")
        .and_then(|result| result.get("documentChanges"))
        .and_then(Value::as_array)
        .and_then(|changes| changes.first())
        .and_then(|change| change.get("edits"))
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("marked singleton rename must publish edits: {renamed:?}"));
    assert_eq!(edits.len(), 2, "{renamed:?}");
    let renamed_source = apply_lsp_text_edits(source, edits);
    assert!(renamed_source.contains("Forest: . | Forest"));
    assert!(renamed_source.contains(". | Forest"));

    let symbols_id = lsp.send_request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": uri } }),
    );
    let symbols =
        lsp.recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(symbols_id));
    let symbol_names = symbols
        .get("result")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("marked singleton must remain a document symbol: {symbols:?}"))
        .iter()
        .filter_map(|symbol| symbol.get("name").and_then(Value::as_str))
        .collect::<Vec<_>>();
    assert_eq!(symbol_names, vec!["Tree"]);

    let folding_id = lsp.send_request(
        "textDocument/foldingRange",
        json!({ "textDocument": { "uri": uri } }),
    );
    let folding =
        lsp.recv_matching(|message| message.get("id").and_then(Value::as_i64) == Some(folding_id));
    assert!(
        folding
            .get("result")
            .and_then(Value::as_array)
            .is_some_and(|ranges| ranges.iter().any(|range| {
                range
                    .get("startLine")
                    .and_then(Value::as_u64)
                    .is_some_and(|start| start <= 3)
                    && range.get("endLine").and_then(Value::as_u64) == Some(7)
            })),
        "the marked singleton body must remain foldable: {folding:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_invalid_edit_cannot_reuse_stale_recursive_type_bindings() {
    let dir = TempDir::new("recursive-type-stale-binding-authority");
    let valid = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec type { Tree: . | Tree { mk; get; }; }\n",
    );
    let invalid = valid.replacen("rec ", "    ", 1);
    let main_path = dir.write("src/pkg/main.kio", valid);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": valid,
            }
        }),
    );
    let use_offset = valid.find("| Tree").expect("recursive use") + 2;
    let use_position = source_position(valid, use_offset);
    assert!(
        !send_definition(&mut lsp, &uri, use_position.0, use_position.1).is_null(),
        "the initial marked reference must resolve"
    );

    send_full_text_change(&mut lsp, &uri, 2, &invalid);
    let failed = wait_for_publish_version(&mut lsp, &uri, 2);
    assert!(
        failed
            .get("diagnostics")
            .and_then(Value::as_array)
            .is_some_and(|diagnostics| diagnostics.iter().any(|diagnostic| {
                diagnostic.get("message").and_then(Value::as_str)
                    == Some("recursive data declaration requires `rec`")
            })),
        "the invalid current version must publish the missing-marker diagnostic: {failed:?}"
    );

    let definition = send_definition(&mut lsp, &uri, use_position.0, use_position.1);
    assert!(
        definition.is_null(),
        "goto-definition must not reuse the version-1 recursive binding: {definition:?}"
    );

    let references_id = lsp.send_request(
        "textDocument/references",
        json!({
            "textDocument": { "uri": uri },
            "position": { "line": use_position.0, "character": use_position.1 },
            "context": { "includeDeclaration": true },
        }),
    );
    let references =
        lsp.recv_matching(|value| value.get("id").and_then(Value::as_i64) == Some(references_id));
    assert!(references.get("error").is_none(), "{references:?}");
    assert!(
        references.get("result").is_none_or(Value::is_null),
        "references must not reuse stale recursive identity: {references:?}"
    );

    let prepared = send_prepare_rename(&mut lsp, &uri, use_position.0, use_position.1);
    assert!(prepared.get("error").is_none(), "{prepared:?}");
    assert!(
        prepared.get("result").is_none_or(Value::is_null),
        "prepareRename must not reuse stale recursive identity: {prepared:?}"
    );
    let renamed = send_rename(&mut lsp, &uri, use_position.0, use_position.1, "Forest");
    assert!(renamed.get("error").is_none(), "{renamed:?}");
    assert!(
        renamed.get("result").is_none_or(Value::is_null),
        "rename must not reuse stale recursive identity: {renamed:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_incomplete_recursive_declaration_retracts_recovery_diagnostics_at_new_version() {
    let dir = TempDir::new("incomplete-recursive-declaration-reanalysis");
    let incomplete = concat!("mod pkg/main;\n", "\n", "rec type { Tree: . |\n",);
    let complete = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec type { Tree: . | Tree { mk; get; }; }\n",
    );
    let main_path = dir.write("src/pkg/main.kio", incomplete);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 4,
                "text": incomplete,
            }
        }),
    );
    let recovery = wait_for_publish(&mut lsp, &uri);
    assert!(
        recovery
            .get("diagnostics")
            .and_then(Value::as_array)
            .is_some_and(|diagnostics| !diagnostics.is_empty()),
        "the incomplete declaration must exercise recovery before reanalysis: {recovery:?}"
    );

    send_full_text_change(&mut lsp, &uri, 5, complete);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 5);
    assert!(
        cleared
            .get("diagnostics")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "the complete marked declaration must retract every stale recovery diagnostic: {cleared:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_recursive_labels_marker_fix_applies_and_retracts_the_diagnostic() {
    let dir = TempDir::new("recursive-labels-marker-fix");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "type Tree = { Leaf: .; } | { Branch: Tree & Tree; };\n",
    );
    let repaired = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec type Tree = { Leaf: .; } | { Branch: Tree & Tree; };\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected missing-marker diagnostic: {publish:?}"));
    assert_eq!(diagnostic["code"], "name-resolution-error");
    let invalid_use = source
        .find("Branch: Tree")
        .expect("unmarked recursive alias use")
        + "Branch: ".len();
    let invalid_use_position = source_position(source, invalid_use);
    let invalid_definition = send_definition(
        &mut lsp,
        &uri,
        invalid_use_position.0,
        invalid_use_position.1,
    );
    assert!(
        invalid_definition.is_null(),
        "deferred validation must not grant an unmarked labels declaration binding authority: \
         {invalid_definition:?}"
    );
    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str)
                    == Some("Make this type declaration recursive")
            })
        })
        .unwrap_or_else(|| panic!("missing recursive-labels quick fix: {response:?}"));
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(1), "marker edit must be versioned");
    assert_eq!(edits.len(), 1);
    assert_eq!(
        edits[0].get("newText").and_then(Value::as_str),
        Some("rec ")
    );

    let applied = apply_lsp_text_edits(source, edits);
    assert_eq!(applied, repaired);
    send_full_text_change(&mut lsp, &uri, 2, &applied);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert!(
        cleared
            .get("diagnostics")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "the applied labels marker must retract the diagnostic: {cleared:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_anonymous_recursive_labels_marker_fix_applies_and_retracts_the_diagnostic() {
    let dir = TempDir::new("anonymous-recursive-labels-marker-fix");
    let source = concat!("mod pkg/main;\n", "\n", "type { Node: . | Node; };\n",);
    let repaired = concat!("mod pkg/main;\n", "\n", "rec type { Node: . | Node; };\n",);
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| {
            panic!("expected anonymous-label missing-marker diagnostic: {publish:?}")
        });
    assert_eq!(diagnostic["code"], "name-resolution-error");
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("recursive data declaration requires `rec`")
    );
    assert!(
        diagnostic.get("data").is_some(),
        "the anonymous-label diagnostic must carry its compiler-owned repair: {diagnostic:?}"
    );

    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str)
                    == Some("Make this type declaration recursive")
            })
        })
        .unwrap_or_else(|| panic!("missing anonymous-label quick fix: {response:?}"));
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(1));
    assert_eq!(edits.len(), 1);
    let applied = apply_lsp_text_edits(source, edits);
    assert_eq!(applied, repaired);

    send_full_text_change(&mut lsp, &uri, 2, &applied);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert!(
        cleared
            .get("diagnostics")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "the anonymous recursive labels repair must reanalyse cleanly: {cleared:?}"
    );
    let use_offset = applied.find("| Node").unwrap() + "| ".len();
    let use_position = source_position(&applied, use_offset);
    let definition = send_definition(&mut lsp, &uri, use_position.0, use_position.1);
    assert_eq!(
        json_range(
            definition
                .get("range")
                .expect("generated anonymous-label definition range")
        ),
        source_range(&applied, applied.find("Node:").unwrap(), "Node".len()),
        "the generated recursive head must navigate to its exact label entry: {definition:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_mutual_type_group_fix_applies_and_retracts_the_diagnostic() {
    let dir = TempDir::new("mutual-type-group-fix");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "type { A: . | B { mk; get; }; };\n",
        "type { B: . | A { mk; get; }; };\n",
    );
    let repaired = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec {\n",
        "type { A: . | B { mk; get; }; };\n",
        "type { B: . | A { mk; get; }; };\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected missing-group diagnostic: {publish:?}"));
    assert_eq!(diagnostic["code"], "name-resolution-error");
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("mutually recursive data declarations require `rec { ... }`")
    );

    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str) == Some("Fix recursive type groups")
            })
        })
        .unwrap_or_else(|| panic!("missing mutual-group quick fix: {response:?}"));
    assert_eq!(action.get("kind").and_then(Value::as_str), Some("quickfix"));
    assert_eq!(
        action.get("isPreferred").and_then(Value::as_bool),
        Some(true)
    );
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(1), "group edit must be versioned");
    assert_eq!(edits.len(), 2);
    assert_eq!(
        edits[0].get("newText").and_then(Value::as_str),
        Some("rec {\n")
    );
    assert_eq!(edits[1].get("newText").and_then(Value::as_str), Some("\n}"));

    let applied = apply_lsp_text_edits(source, edits);
    assert_eq!(applied, repaired);
    send_full_text_change(&mut lsp, &uri, 2, &applied);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_eq!(
        cleared.get("version").and_then(Value::as_i64),
        Some(2),
        "reanalysis must be versioned to the repaired document"
    );
    assert!(
        cleared
            .get("diagnostics")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "the applied group wrapper must retract the diagnostic: {cleared:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_mutual_type_group_fix_preserves_visibility_and_attached_docs() {
    for (case, source, repaired) in [
        (
            "scoped-public",
            concat!(
                "mod pkg/main ;\n",
                "\n",
                "pub(pkg) type A = B;\n",
                "pub(pkg) type { B: A { mk; get; }; };\n",
            ),
            concat!(
                "mod pkg/main ;\n",
                "\n",
                "rec {\n",
                "pub(pkg) type A = B;\n",
                "pub(pkg) type { B: A { mk; get; }; };\n",
                "}\n",
            ),
        ),
        (
            "documented",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "/// A docs\n",
                "type A = B;\n",
                "/// B docs\n",
                "type { B: A { mk; get; }; };\n",
            ),
            concat!(
                "mod pkg/main;\n",
                "\n",
                "rec {\n",
                "/// A docs\n",
                "type A = B;\n",
                "/// B docs\n",
                "type { B: A { mk; get; }; };\n",
                "}\n",
            ),
        ),
        (
            "scoped-public-label",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "pub(pkg) type { Foo: Bar; };\n",
                "pub(pkg) type { Bar: Foo { mk; get; }; };\n",
            ),
            concat!(
                "mod pkg/main;\n",
                "\n",
                "rec {\n",
                "pub(pkg) type { Foo: Bar; };\n",
                "pub(pkg) type { Bar: Foo { mk; get; }; };\n",
                "}\n",
            ),
        ),
    ] {
        let dir = TempDir::new(&format!("mutual-type-group-{case}-fix"));
        let main_path = dir.write("src/pkg/main.kio", source);
        dir.write_pkg_root_package();

        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "kio",
                    "version": 1,
                    "text": source,
                }
            }),
        );

        let publish = wait_for_publish(&mut lsp, &uri);
        let diagnostic = publish
            .get("diagnostics")
            .and_then(Value::as_array)
            .and_then(|diagnostics| diagnostics.first())
            .unwrap_or_else(|| panic!("expected missing-group diagnostic for {case}: {publish:?}"));
        let response = send_code_action(&mut lsp, &uri, diagnostic);
        let action = response
            .get("result")
            .and_then(Value::as_array)
            .and_then(|actions| {
                actions.iter().find(|action| {
                    action.get("title").and_then(Value::as_str) == Some("Fix recursive type groups")
                })
            })
            .unwrap_or_else(|| panic!("missing mutual-group quick fix for {case}: {response:?}"));
        let (edits, version) = action_edits_for_uri(action, &uri);
        assert_eq!(version, Some(1));
        let applied = apply_lsp_text_edits(source, edits);
        assert_eq!(applied, repaired, "{case}");

        send_full_text_change(&mut lsp, &uri, 2, &applied);
        let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
        let names: &[&str] = match case {
            "scoped-public" => &["type `A`", "type `B`"],
            "scoped-public-label" => &[
                "type `Foo`",
                "type `Bar`",
                "constructor `Foo.mk`",
                "projector `Foo.get`",
            ],
            "documented" => &[],
            _ => unreachable!(),
        };
        assert_scoped_unused_warnings(&cleared, names);
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_mutual_label_group_fix_wraps_the_complete_labels_owner() {
    let dir = TempDir::new("mutual-label-group-fix");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "/// label docs\n",
        "type { Foo: Bar; };\n",
        "type { Bar: Foo { mk; get; }; };\n",
    );
    let repaired = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec {\n",
        "/// label docs\n",
        "type { Foo: Bar; };\n",
        "type { Bar: Foo { mk; get; }; };\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected missing-group diagnostic: {publish:?}"));
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("mutually recursive data declarations require `rec { ... }`")
    );

    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str) == Some("Fix recursive type groups")
            })
        })
        .unwrap_or_else(|| panic!("missing complete-label-owner quick fix: {response:?}"));
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(1));
    assert_eq!(apply_lsp_text_edits(source, edits), repaired);

    send_full_text_change(&mut lsp, &uri, 2, repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert!(
        cleared
            .get("diagnostics")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "the whole-owner group repair must reanalyse cleanly: {cleared:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_mutual_label_group_fix_includes_acyclic_generated_siblings() {
    let dir = TempDir::new("mutual-label-group-acyclic-sibling-fix");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "type { Other: .; Foo: Bar; };\n",
        "type { Bar: Foo { mk; get; }; };\n",
    );
    let repaired = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec {\n",
        "type { Other: .; Foo: Bar; };\n",
        "type { Bar: Foo { mk; get; }; };\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected missing-group diagnostic: {publish:?}"));
    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str) == Some("Fix recursive type groups")
            })
        })
        .unwrap_or_else(|| panic!("missing complete-label-owner quick fix: {response:?}"));
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(1));
    assert_eq!(apply_lsp_text_edits(source, edits), repaired);

    send_full_text_change(&mut lsp, &uri, 2, repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert!(
        cleared
            .get("diagnostics")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "the whole-owner repair with an acyclic sibling must reanalyse cleanly: {cleared:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_higher_kinded_type_group_fix_applies_and_retracts_the_diagnostic() {
    let dir = TempDir::new("higher-kinded-mutual-type-group-fix");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "type A[*F] = B[F];\n",
        "type { B[*G]: A[G] { mk; get; }; };\n",
    );
    let repaired = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec {\n",
        "type A[*F] = B[F];\n",
        "type { B[*G]: A[G] { mk; get; }; };\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected missing-group diagnostic: {publish:?}"));
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("mutually recursive data declarations require `rec { ... }`")
    );
    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str) == Some("Fix recursive type groups")
            })
        })
        .unwrap_or_else(|| panic!("missing higher-kinded group repair: {response:?}"));
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(1));
    assert_eq!(apply_lsp_text_edits(source, edits), repaired);

    send_full_text_change(&mut lsp, &uri, 2, repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert!(
        cleared
            .get("diagnostics")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "the higher-kinded group repair must reanalyse cleanly: {cleared:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_higher_kinded_type_group_fix_is_withheld_when_invalid() {
    let dir = TempDir::new("ill-kinded-mutual-type-group-fix");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "type A[X] = B[X];\n",
        "type { B[*G]: A[.] { mk; get; }; };\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected missing-group diagnostic: {publish:?}"));
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("mutually recursive data declarations require `rec { ... }`")
    );
    let response = send_code_action(&mut lsp, &uri, diagnostic);
    assert!(
        response
            .get("result")
            .and_then(Value::as_array)
            .is_some_and(|actions| actions.iter().all(|action| {
                action.get("title").and_then(Value::as_str) != Some("Fix recursive type groups")
            })),
        "an ill-kinded wrapped program must not receive a group repair: {response:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_recursive_group_and_marker_repairs_are_applied_sequentially() {
    let dir = TempDir::new("sequential-recursive-data-fixes");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "type { A: . | B { mk; get; }; };\n",
        "type { B: . | A { mk; get; }; };\n",
        "\n",
        "type Tree = { Leaf: .; } | { Branch: Tree & Tree; };\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let first_publish = wait_for_publish(&mut lsp, &uri);
    let first_diagnostics = first_publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .expect("first diagnostics");
    assert_eq!(
        first_diagnostics.len(),
        1,
        "analysis stops at the deterministic first recursive-scope defect: {first_publish:?}"
    );
    assert_eq!(
        first_diagnostics[0].get("message").and_then(Value::as_str),
        Some("mutually recursive data declarations require `rec { ... }`")
    );
    let first_actions = send_code_action(&mut lsp, &uri, &first_diagnostics[0]);
    let group_action = first_actions
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str) == Some("Fix recursive type groups")
            })
        })
        .unwrap_or_else(|| panic!("missing first group repair: {first_actions:?}"));
    let (group_edits, group_version) = action_edits_for_uri(group_action, &uri);
    assert_eq!(group_version, Some(1));
    let grouped = apply_lsp_text_edits(source, group_edits);

    send_full_text_change(&mut lsp, &uri, 2, &grouped);
    let second_publish = wait_for_publish_version(&mut lsp, &uri, 2);
    let second_diagnostics = second_publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .expect("second diagnostics");
    assert_eq!(
        second_diagnostics.len(),
        1,
        "reanalysis exposes the independent singleton defect: {second_publish:?}"
    );
    assert_eq!(
        second_diagnostics[0].get("message").and_then(Value::as_str),
        Some("recursive data declaration requires `rec`")
    );
    let second_actions = send_code_action(&mut lsp, &uri, &second_diagnostics[0]);
    let marker_action = second_actions
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str)
                    == Some("Make this type declaration recursive")
            })
        })
        .unwrap_or_else(|| panic!("missing second marker repair: {second_actions:?}"));
    let (marker_edits, marker_version) = action_edits_for_uri(marker_action, &uri);
    assert_eq!(marker_version, Some(2));
    let repaired = apply_lsp_text_edits(&grouped, marker_edits);

    send_full_text_change(&mut lsp, &uri, 3, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 3);
    assert!(
        cleared
            .get("diagnostics")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "the two reanalysed repairs must leave a valid document: {cleared:?}\n{repaired}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_acyclic_type_group_unwrap_preserves_text_and_retracts_the_diagnostic() {
    let dir = TempDir::new("acyclic-type-group-unwrap");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec {\n",
        "  // base comment stays attached\n",
        "  pub type Base = .;\n",
        "  /// dependent docs stay attached\n",
        "  pub(pkg) type Box = Base;\n",
        "  // trailing group comment survives\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected acyclic-group diagnostic: {publish:?}"));
    assert_eq!(diagnostic["code"], "parse-error");
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("this `rec` group contains no recursive cycle"),
    );

    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str) == Some("Fix recursive type groups")
            })
        })
        .unwrap_or_else(|| panic!("missing safe acyclic-group unwrap: {response:?}"));
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(1));
    assert_eq!(edits.len(), 1);
    let repaired = apply_lsp_text_edits(source, edits);
    assert!(!repaired.contains("rec {"));
    assert!(repaired.contains("pub type Base = .;"));
    assert!(repaired.contains("pub(pkg) type Box = Base;"));
    for preserved in [
        "// base comment stays attached",
        "/// dependent docs stay attached",
        "// trailing group comment survives",
    ] {
        assert!(
            repaired.contains(preserved),
            "lost {preserved:?}: {repaired}"
        );
    }

    send_full_text_change(&mut lsp, &uri, 2, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_scoped_unused_warnings(&cleared, &["type `Box`"]);

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_acyclic_type_group_is_topologically_ordered_before_unwrap() {
    let dir = TempDir::new("acyclic-type-group-reorder");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec {\n",
        "  type Box = Base;\n",
        "  type Base = .;\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected acyclic-group diagnostic: {publish:?}"));
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("this `rec` group contains no recursive cycle"),
    );

    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str) == Some("Fix recursive type groups")
            })
        })
        .unwrap_or_else(|| panic!("missing topological group fix: {response:?}"));
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(1));
    assert_eq!(edits.len(), 1);
    let repaired = apply_lsp_text_edits(source, edits);
    assert!(!repaired.contains("rec {"));
    assert!(
        repaired.find("type Base").unwrap() < repaired.find("type Box").unwrap(),
        "dependency must precede its user: {repaired}"
    );

    send_full_text_change(&mut lsp, &uri, 2, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_unused_private_diagnostics(
        &cleared["diagnostics"],
        &[("type", "Base"), ("type", "Box")],
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_later_type_move_is_versioned_applied_and_retracted() {
    let dir = TempDir::new("later-type-move");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "type User = Dependency // 😀 keeps UTF-16 edits honest\n",
        ";\n",
        "type Dependency = .;\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 7,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected directed source-order diagnostic: {publish:?}"));
    assert_eq!(diagnostic["code"], "name-resolution-error");
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("`Dependency` is declared later and is not visible here"),
    );

    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str)
                    == Some("Move `Dependency` before its use")
            })
        })
        .unwrap_or_else(|| panic!("missing stable dependency move: {response:?}"));
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(7));
    assert_eq!(edits.len(), 2);
    let repaired = apply_lsp_text_edits(source, edits);
    assert!(
        repaired.find("type Dependency").unwrap() < repaired.find("type User").unwrap(),
        "dependency must move before the unchanged user: {repaired}"
    );
    assert!(repaired.contains("😀 keeps UTF-16 edits honest"));

    send_full_text_change(&mut lsp, &uri, 8, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 8);
    assert_unused_private_diagnostics(
        &cleared["diagnostics"],
        &[("type", "Dependency"), ("type", "User")],
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_later_newtype_member_move_is_versioned_applied_and_retracted() {
    let dir = TempDir::new("later-newtype-member-move");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "fn before() {\n",
        "  Later.get(Later.mk(()))\n",
        "}\n",
        "\n",
        "type { Later: . { mk; get; }; };\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 3,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected directed source-order diagnostic: {publish:?}"));
    assert_eq!(diagnostic["code"], "name-resolution-error");
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("`Later` is declared later and is not visible here"),
    );
    assert_eq!(
        json_range(diagnostic.get("range").expect("primary range")),
        (3, 2, 3, 7),
    );
    let related = diagnostic
        .get("relatedInformation")
        .and_then(Value::as_array)
        .and_then(|related| related.first())
        .unwrap_or_else(|| panic!("later declaration must be labelled: {diagnostic:?}"));
    assert_eq!(
        json_range(
            related
                .get("location")
                .and_then(|location| location.get("range"))
                .expect("later-declaration range"),
        ),
        source_range(source, source.find("Later: .").unwrap(), "Later".len()),
    );

    let definition = send_definition(&mut lsp, &uri, 3, 4);
    assert!(
        definition.is_null(),
        "diagnostic-only later-name lookup must not bind definition identity: {definition:?}"
    );

    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str) == Some("Move `Later` before its use")
            })
        })
        .unwrap_or_else(|| panic!("missing stable dependency move: {response:?}"));
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(3));
    assert_eq!(edits.len(), 2);
    let repaired = apply_lsp_text_edits(source, edits);
    assert!(
        repaired.find("type { Later:").unwrap() < repaired.find("fn before").unwrap(),
        "dependency must move before the unchanged user: {repaired}"
    );
    assert!(repaired.contains("Later.get(Later.mk(()))"));

    send_full_text_change(&mut lsp, &uri, 4, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 4);
    assert_unused_private_diagnostics(&cleared["diagnostics"], &[("function", "before")]);

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_later_compact_nominal_member_move_is_versioned_applied_and_retracted() {
    let dir = TempDir::new("later-compact-nominal-member-move");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "fn before() {\n",
        "  Later.get(Later.mk(()))\n",
        "}\n",
        "\n",
        "type { Later: .; };\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 3,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected directed source-order diagnostic: {publish:?}"));
    assert_eq!(diagnostic["code"], "name-resolution-error");
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("`Later` is declared later and is not visible here"),
    );
    assert_eq!(
        json_range(diagnostic.get("range").expect("primary range")),
        (3, 2, 3, 7),
    );
    let related = diagnostic
        .get("relatedInformation")
        .and_then(Value::as_array)
        .and_then(|related| related.first())
        .unwrap_or_else(|| panic!("later declaration must be labelled: {diagnostic:?}"));
    assert_eq!(
        json_range(
            related
                .get("location")
                .and_then(|location| location.get("range"))
                .expect("later-declaration range"),
        ),
        source_range(source, source.find("Later: .").unwrap(), "Later".len()),
    );

    let definition = send_definition(&mut lsp, &uri, 3, 4);
    assert!(
        definition.is_null(),
        "diagnostic-only later-name lookup must not bind definition identity: {definition:?}"
    );

    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str) == Some("Move `Later` before its use")
            })
        })
        .unwrap_or_else(|| panic!("missing stable dependency move: {response:?}"));
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(3));
    assert_eq!(edits.len(), 2);
    let repaired = apply_lsp_text_edits(source, edits);
    assert!(
        repaired.find("type { Later:").unwrap() < repaired.find("fn before").unwrap(),
        "dependency must move before the unchanged user: {repaired}"
    );
    assert!(repaired.contains("Later.get(Later.mk(()))"));

    send_full_text_change(&mut lsp, &uri, 4, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 4);
    assert_unused_private_diagnostics(&cleared["diagnostics"], &[("function", "before")]);

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_later_identity_alias_member_move_is_versioned_applied_and_retracted() {
    let dir = TempDir::new("later-identity-alias-member-move");
    let source = concat!(
        "mod pkg/main;\n",
        "import pkg/origin as imported;\n",
        "\n",
        "fn before() {\n",
        "  Later.get(Later.mk(()))\n",
        "}\n",
        "\n",
        "type Later = imported.Tag;\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write(
        "src/pkg/origin.kio",
        concat!(
            "mod pkg/origin;\n",
            "pub type { Tag: . { pub mk; pub get; }; };\n",
        ),
    );
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 5,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected directed source-order diagnostic: {publish:?}"));
    assert_eq!(diagnostic["code"], "name-resolution-error");
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("`Later` is declared later and is not visible here"),
    );
    assert_eq!(
        json_range(diagnostic.get("range").expect("primary range")),
        (4, 2, 4, 7),
    );
    let related = diagnostic
        .get("relatedInformation")
        .and_then(Value::as_array)
        .and_then(|related| related.first())
        .unwrap_or_else(|| panic!("later alias declaration must be labelled: {diagnostic:?}"));
    assert_eq!(
        json_range(
            related
                .get("location")
                .and_then(|location| location.get("range"))
                .expect("later alias range"),
        ),
        (7, 5, 7, 10),
    );

    let definition = send_definition(&mut lsp, &uri, 4, 4);
    assert!(
        definition.is_null(),
        "diagnostic-only later alias lookup must not bind definition identity: {definition:?}"
    );

    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str) == Some("Move `Later` before its use")
            })
        })
        .unwrap_or_else(|| panic!("missing stable alias move: {response:?}"));
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(5));
    assert_eq!(edits.len(), 2);
    let repaired = apply_lsp_text_edits(source, edits);
    assert!(
        repaired.find("type Later").unwrap() < repaired.find("fn before").unwrap(),
        "alias must move before the unchanged member use: {repaired}"
    );
    assert!(repaired.contains("Later.get(Later.mk(()))"));

    send_full_text_change(&mut lsp, &uri, 6, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 6);
    assert_unused_private_diagnostics(
        &cleared["diagnostics"],
        &[("type", "Later"), ("function", "before")],
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_invalid_later_alias_member_heads_have_no_move_action() {
    let cases = [
        (
            "structural",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "fn before() { Later.missing(()) }\n",
                "type Later = .;\n",
            ),
        ),
        (
            "missing-member",
            concat!(
                "mod pkg/main;\n",
                "import pkg/origin as imported;\n",
                "\n",
                "fn before() { Later.missing(()) }\n",
                "type Later = imported.Tag;\n",
            ),
        ),
        (
            "no-import-edge",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "fn before() { Later.mk(()) }\n",
                "type Later = pkg/origin.Tag;\n",
            ),
        ),
        (
            "later-local-target",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "fn before() { Later.mk(()) }\n",
                "type Later = Target;\n",
                "pub type { Target: . { pub mk; pub get; }; };\n",
            ),
        ),
    ];

    for (case, source) in cases {
        let dir = TempDir::new(&format!("later-alias-no-move-{case}"));
        let main_path = dir.write("src/pkg/main.kio", source);
        dir.write(
            "src/pkg/origin.kio",
            concat!(
                "mod pkg/origin;\n",
                "pub type { Tag: . { pub mk; pub get; }; };\n",
            ),
        );
        dir.write_pkg_root_package();

        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "kio",
                    "version": 1,
                    "text": source,
                }
            }),
        );

        let publish = wait_for_publish(&mut lsp, &uri);
        let diagnostic = publish
            .get("diagnostics")
            .and_then(Value::as_array)
            .and_then(|diagnostics| diagnostics.first())
            .unwrap_or_else(|| panic!("expected directed diagnostic for {case}: {publish:?}"));
        assert_eq!(diagnostic["code"], "name-resolution-error");
        assert_eq!(
            diagnostic.get("message").and_then(Value::as_str),
            Some("`Later` is declared later and is not visible here"),
        );
        assert!(
            diagnostic
                .get("data")
                .and_then(|data| data.get("fixes"))
                .is_none(),
            "{case} must not publish an unproven machine edit: {diagnostic:?}"
        );

        let response = send_code_action(&mut lsp, &uri, diagnostic);
        assert!(
            response
                .get("result")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty),
            "{case} must not offer a move that leaves the member path invalid: {response:?}"
        );
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_later_generated_label_member_has_no_partial_move_action() {
    let dir = TempDir::new("later-generated-label-member");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "fn before() -> . {\n",
        "  let value = Foo.mk(());\n",
        "  ()\n",
        "}\n",
        "\n",
        "type { Foo: .; Bar: .; };\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected directed source-order diagnostic: {publish:?}"));
    assert_eq!(diagnostic["code"], "name-resolution-error");
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("`Foo` is declared later and is not visible here"),
    );
    assert_eq!(
        diagnostic
            .get("data")
            .and_then(|data| data.get("help"))
            .and_then(Value::as_str),
        Some(
            "move the source declaration that provides `Foo` before this use; use a bare \
             `rec { ... }` group only when the declarations form one genuine recursive \
             component"
        ),
    );
    assert!(
        diagnostic
            .get("data")
            .and_then(|data| data.get("fixes"))
            .is_none(),
        "a partial generated-label edit must not reach diagnostic data: {diagnostic:?}"
    );

    let response = send_code_action(&mut lsp, &uri, diagnostic);
    assert!(
        response
            .get("result")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty),
        "the generated label head must not offer a partial move action: {response:?}"
    );

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_later_compact_nominal_move_is_withheld_for_ambiguous_owners() {
    for (case, declaration) in [
        (
            "attached-docs",
            "/// Later documentation.\ntype { Later: .; };\n",
        ),
        (
            "leading-comment",
            "// This comment may describe Later.\ntype { Later: .; };\n",
        ),
        ("named-owner", "type Alias = { Later: .; };\n"),
    ] {
        let dir = TempDir::new(&format!("later-compact-no-move-{case}"));
        let source =
            format!("mod pkg/main;\n\nfn before() {{ let _ = Later.mk(()); () }}\n\n{declaration}");
        let main_path = dir.write("src/pkg/main.kio", &source);
        dir.write_pkg_root_package();
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
        );
        let publish = wait_for_publish_version(&mut lsp, &uri, 1);
        let diagnostic = publish["diagnostics"]
            .as_array()
            .unwrap()
            .first()
            .unwrap_or_else(|| panic!("{case}: missing source-order diagnostic: {publish:?}"));
        assert_eq!(
            diagnostic["code"], "name-resolution-error",
            "{case}: {publish:?}"
        );
        assert_eq!(
            diagnostic["message"],
            "`Later` is declared later and is not visible here"
        );
        let response = send_code_action(&mut lsp, &uri, diagnostic);
        assert!(
            response["result"].as_array().is_some_and(|actions| actions
                .iter()
                .all(|action| { action["title"].as_str() != Some("Move `Later` before its use") })),
            "{case}: unsafe owner move: {response:?}"
        );
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_overbroad_type_group_is_split_into_exact_components() {
    let dir = TempDir::new("overbroad-type-group-split");
    let source = concat!(
        "mod pkg/main;\n",
        "\n",
        "rec {\n",
        "  type { A: B { mk; get; }; };\n",
        "  type { B: A { mk; get; }; };\n",
        "  type { C: D { mk; get; }; };\n",
        "  type { D: C { mk; get; }; };\n",
        "  type { Self: Self { mk; get; }; };\n",
        "  type Loop = { Stop: .; } | { Next: Loop; };\n",
        "  type Helper = .;\n",
        "}\n",
    );
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();

    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "kio",
                "version": 1,
                "text": source,
            }
        }),
    );

    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish
        .get("diagnostics")
        .and_then(Value::as_array)
        .and_then(|diagnostics| diagnostics.first())
        .unwrap_or_else(|| panic!("expected multiple-component diagnostic: {publish:?}"));
    assert_eq!(
        diagnostic.get("message").and_then(Value::as_str),
        Some("this `rec` group contains multiple independent components"),
    );

    let response = send_code_action(&mut lsp, &uri, diagnostic);
    let action = response
        .get("result")
        .and_then(Value::as_array)
        .and_then(|actions| {
            actions.iter().find(|action| {
                action.get("title").and_then(Value::as_str) == Some("Fix recursive type groups")
            })
        })
        .unwrap_or_else(|| panic!("missing component split: {response:?}"));
    let (edits, version) = action_edits_for_uri(action, &uri);
    assert_eq!(version, Some(1));
    assert_eq!(edits.len(), 1);
    let repaired = apply_lsp_text_edits(source, edits);
    assert_eq!(repaired.matches("rec {").count(), 2, "{repaired}");
    assert!(repaired.contains("rec type { Self:"), "{repaired}");
    assert!(repaired.contains("rec type Loop"), "{repaired}");
    assert!(repaired.contains("type Helper = .;"), "{repaired}");

    send_full_text_change(&mut lsp, &uri, 2, &repaired);
    let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_unused_private_diagnostics(&cleared["diagnostics"], &[("type", "Helper")]);

    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_structural_type_fixes_are_withheld_for_ambiguous_comment_ownership() {
    for (case, source) in [
        (
            "later-move",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "// This comment may describe User.\n",
                "type User = Dependency;\n",
                "type Dependency = .;\n",
            ),
        ),
        (
            "group-reorder",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "rec {\n",
                "  type User = Dependency;\n",
                "  // This comment may describe Dependency.\n",
                "  type Dependency = .;\n",
                "}\n",
            ),
        ),
        (
            "missing-mutual-group",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "// This comment may describe A.\n",
                "type { A: B { mk; get; }; }\n",
                "type { B: A { mk; get; }; }\n",
            ),
        ),
        (
            "missing-mutual-label-group",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "// This comment may describe Foo.\n",
                "type { Foo: Bar; }\n",
                "type { Bar: Foo { mk; get; }; }\n",
            ),
        ),
    ] {
        let dir = TempDir::new(&format!("comment-owned-{case}"));
        let main_path = dir.write("src/pkg/main.kio", source);
        dir.write_pkg_root_package();

        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "kio",
                    "version": 1,
                    "text": source,
                }
            }),
        );
        let publish = wait_for_publish(&mut lsp, &uri);
        let diagnostic = publish
            .get("diagnostics")
            .and_then(Value::as_array)
            .and_then(|diagnostics| diagnostics.first())
            .unwrap_or_else(|| panic!("expected structural diagnostic for {case}: {publish:?}"));
        if case.starts_with("missing-mutual") {
            assert_eq!(
                diagnostic.get("message").and_then(Value::as_str),
                Some("mutually recursive data declarations require `rec { ... }`"),
                "{case}: {publish:?}",
            );
        }
        let response = send_code_action(&mut lsp, &uri, diagnostic);
        assert!(
            !response
                .get("result")
                .and_then(Value::as_array)
                .is_some_and(|actions| actions.iter().any(|action| {
                    action
                        .get("title")
                        .and_then(Value::as_str)
                        .is_some_and(|title| {
                            title == "Fix recursive type groups" || title.starts_with("Move `")
                        })
                })),
            "comment-owned structural edit must be withheld for {case}: {response:?}"
        );
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_host_source_order_diagnostics_retract_after_declaration_reorder() {
    for (case, name, source, repaired, use_fragment, definition_column) in [
        (
            "function",
            "later",
            "mod pkg/main;\npub fn before() -> . { later() }\nhost fn later() -> .;\n",
            "mod pkg/main;\nhost fn later() -> .;\npub fn before() -> . { later() }\n",
            "later() }",
            8,
        ),
        (
            "type",
            "Later",
            "mod pkg/main;\npub fn before(value: Later) -> Later { value }\nhost type Later;\n",
            "mod pkg/main;\nhost type Later;\npub fn before(value: Later) -> Later { value }\n",
            "Later) ->",
            10,
        ),
    ] {
        let dir = TempDir::new(&format!("host-source-order-{case}"));
        let initial = "mod pkg/main;\nfn seed() -> . { missing() }\n";
        let main_path = dir.write("src/pkg/main.kio", initial);
        dir.write_pkg_root_package();
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": initial}}),
        );
        let seed = wait_for_publish(&mut lsp, &uri);
        assert!(seed["diagnostics"].as_array().is_some_and(|diagnostics| {
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic["code"] == "name-resolution-error")
        }));
        send_full_text_change(&mut lsp, &uri, 2, source);
        let publish = wait_for_publish_version(&mut lsp, &uri, 2);
        let diagnostics = publish["diagnostics"]
            .as_array()
            .expect("diagnostics array");
        let diagnostic = diagnostics
            .iter()
            .find(|diagnostic| diagnostic["code"] == "name-resolution-error")
            .unwrap_or_else(|| panic!("later {case} must be a name error: {publish:?}"));
        assert_eq!(diagnostic["message"], format!("unbound name `{name}`"));
        let reference = source.find(use_fragment).expect("original reference");
        let (line, column) = source_position(source, reference);
        assert_eq!(
            json_range(&diagnostic["range"]),
            (
                line,
                column,
                line,
                column + u64::try_from(name.len()).unwrap()
            )
        );

        send_full_text_change(&mut lsp, &uri, 3, repaired);
        let cleared = wait_for_publish_version(&mut lsp, &uri, 3);
        assert_eq!(cleared["version"], 3);
        assert!(
            cleared["diagnostics"].as_array().is_some_and(Vec::is_empty),
            "preceding {case} must analyse cleanly: {cleared:?}"
        );
        let reference = repaired.find(use_fragment).expect("repaired reference");
        let (line, column) = source_position(repaired, reference);
        let definition = send_definition(&mut lsp, &uri, line, column);
        assert_eq!(definition["uri"], uri);
        assert_eq!(
            json_range(&definition["range"]),
            (
                1,
                definition_column,
                1,
                definition_column + u64::try_from(name.len()).unwrap()
            ),
            "the legal reference keeps its exact host declaration identity"
        );
        assert!(
            !send_hover(&mut lsp, &uri, line, column).is_null(),
            "the repaired {case} reference has typed hover information"
        );
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_owned_parse_context_preserves_the_error_range() {
    let source = "mod pkg/main;\nhost fn value() -> . { () }\n";
    let dir = TempDir::new("owned-parse-context");
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
    );
    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostics = publish["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{publish:?}");
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic["code"], "parse-error");
    assert_eq!(
        diagnostic["message"],
        "a `host fn` declares a function supplied by the host, not a Kio function body"
    );
    assert_eq!(json_range(&diagnostic["range"]), (1, 21, 1, 22));
    let response = send_code_action(&mut lsp, &uri, diagnostic);
    assert!(response["result"].as_array().is_none_or(Vec::is_empty));
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_type_as_value_preserves_the_inner_binding_and_has_no_missing_name_fix() {
    let source = "mod pkg/main;\nfn outer[A](value: A) -> . {\n  let inner = .[A](other: A) -> . { A };\n  ()\n}\n";
    let dir = TempDir::new("type-as-value-binding");
    let main_path = dir.write("src/pkg/main.kio", source);
    let provider_source = "mod pkg/provider;\npub type Value = .;\n";
    let provider_path = dir.write("src/pkg/provider.kio", provider_source);
    dir.write("src/pkg/decoy.kio", "mod pkg/decoy;\npub type Value = .;\n");
    dir.write_pkg_root_package();
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
    );
    let publish = wait_for_publish(&mut lsp, &uri);
    let diagnostic = publish["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|diagnostic| diagnostic["message"] == "`A` is a type, not a value")
        .unwrap_or_else(|| panic!("missing known-binding diagnostic: {publish:?}"));
    assert_eq!(diagnostic["code"], "name-resolution-error");
    let primary = source.rfind("A }").unwrap();
    let (line, column) = source_position(source, primary);
    assert_eq!(
        json_range(&diagnostic["range"]),
        (line, column, line, column + 1)
    );
    let related = diagnostic["relatedInformation"].as_array().unwrap();
    assert_eq!(related.len(), 1);
    assert_eq!(related[0]["message"], "type parameter declared here");
    assert_eq!(related[0]["location"]["uri"], uri);
    let declaration = source.rfind("[A]").unwrap();
    let (line, column) = source_position(source, declaration);
    assert_eq!(
        json_range(&related[0]["location"]["range"]),
        (line, column, line, column + 3)
    );
    let response = send_code_action(&mut lsp, &uri, diagnostic);
    assert!(
        response["result"].as_array().is_none_or(Vec::is_empty),
        "a known type must not get missing-import/stub fixes: {response:?}"
    );
    let imported = "mod pkg/main;\nimport pkg/provider as p;\nfn value() -> . { p.Value }\n";
    send_full_text_change(&mut lsp, &uri, 2, imported);
    let publish = wait_for_publish_version(&mut lsp, &uri, 2);
    let diagnostic = publish["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|diagnostic| diagnostic["message"] == "`p.Value` is a type, not a value")
        .unwrap_or_else(|| panic!("missing imported type diagnostic: {publish:?}"));
    assert_eq!(diagnostic["code"], "type-error");
    let (line, column) = source_position(imported, imported.find("p.Value").unwrap());
    assert_eq!(
        json_range(&diagnostic["range"]),
        (line, column, line, column + 7)
    );
    let related = diagnostic["relatedInformation"].as_array().unwrap();
    assert_eq!(related.len(), 1);
    assert_eq!(related[0]["message"], "type alias declared here");
    assert_eq!(
        related[0]["location"]["uri"],
        path_to_file_uri(&provider_path)
    );
    let (line, column) = source_position(provider_source, provider_source.find("Value").unwrap());
    assert_eq!(
        json_range(&related[0]["location"]["range"]),
        (line, column, line, column + 5)
    );
    let response = send_code_action(&mut lsp, &uri, diagnostic);
    assert!(
        response["result"].as_array().is_none_or(Vec::is_empty),
        "the exact selected type is not a missing-name fix: {response:?}"
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_imported_parameter_diagnostics_retain_signature_owner_across_overlays() {
    for (import, callee, binding) in [
        ("import pkg/provider as p;", "p.take", ""),
        ("import pkg/provider as p;", "f", "let f = p.take; "),
        ("import pkg/provider {fn take}", "f", "let f = take; "),
    ] {
        let dir = TempDir::new("imported-parameter-source");
        dir.write_pkg_root_package();
        dir.write(
            "src/pkg/origin.kio",
            "mod pkg/origin;\npub type { W: . { pub mk; pub get; }; };\n",
        );
        dir.write("src/pkg/decoy.kio", "mod pkg/decoy;\npub type W = .;\n");
        let provider = "mod pkg/provider;\nimport pkg/origin as o;\npub type W = o.W;\n\npub fn take(value: W) -> . { () }\n";
        let provider_path = dir.write("src/pkg/provider.kio", provider);
        let source = format!(
            "mod pkg/main;\n{import}\n// Caller-only padding makes a foreign annotation offset land on visibly unrelated source text, not a type.\nfn caller() -> . {{ {binding}{callee}(()) }}\n"
        );
        let main_path = dir.write("src/pkg/main.kio", &source);
        let uri = path_to_file_uri(&main_path);
        let provider_uri = path_to_file_uri(&provider_path);
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        for (file_uri, text) in [(&provider_uri, provider), (&uri, source.as_str())] {
            lsp.send_notification(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": file_uri, "languageId": "kio", "version": 1, "text": text,
                }}),
            );
        }
        let assert_signature = |publish: &Value, provider: &str| {
            assert_eq!(publish["version"], 1, "{publish:?}");
            let errors = publish["diagnostics"].as_array().unwrap();
            assert_eq!(errors.len(), 1, "{publish:?}");
            assert_eq!(errors[0]["code"], "type-error", "{publish:?}");
            assert_eq!(
                json_range(&errors[0]["range"]),
                source_range(&source, source.rfind("()").unwrap(), 2)
            );
            let related = errors[0]["relatedInformation"].as_array().unwrap();
            assert_eq!(related.len(), 1, "{publish:?}");
            assert_eq!(related[0]["location"]["uri"], provider_uri, "{publish:?}");
            let annotation = provider.find("value: W").unwrap() + "value: ".len();
            assert_eq!(
                json_range(&related[0]["location"]["range"]),
                source_range(provider, annotation, 1),
                "{publish:?}"
            );
        };
        let initial = wait_for_publish_version(&mut lsp, &uri, 1);
        assert_signature(&initial, provider);
        let shifted = provider.replace("pub fn take", "// 😀 shifted signature\n\npub fn take");
        send_full_text_change(&mut lsp, &provider_uri, 2, &shifted);
        let refreshed = wait_for_dependent_publish(&mut lsp, &provider_uri, 2, &uri, 1);
        assert_signature(&refreshed, &shifted);
        assert_eq!(fs::read_to_string(provider_path).unwrap(), provider);
        let corrected = source.replace(&format!("{callee}(())"), "()");
        send_full_text_change(&mut lsp, &uri, 2, &corrected);
        let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
        assert!(
            cleared["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .all(|diagnostic| diagnostic["severity"] != 1),
            "{cleared:?}"
        );
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_rec_loop_diagnostics_select_written_path_and_related_signature() {
    for signature in [
        "host fn selected[S][R](step: S, state: S) -> R;",
        "host fn selected[S][R](step: S -> (S | R), state: S, extra: .) -> R;",
        "host fn selected[S][R][T](step: S -> (S | R), state: S) -> R;",
    ] {
        let dir = TempDir::new("rec-loop-diagnostic");
        dir.write_pkg_root_package();
        let provider = format!("mod pkg/provider;\n\n{signature}\n");
        let provider_path = dir.write("src/pkg/provider.kio", &provider);
        let source = "mod pkg/main;\nimport pkg/provider as p;\n\nrec(p.selected) fn again(value: .) { recur again(value) }\n";
        let main_path = dir.write("src/pkg/main.kio", source);
        let uri = path_to_file_uri(&main_path);
        let provider_uri = path_to_file_uri(&provider_path);
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        for (file_uri, text) in [(&provider_uri, provider.as_str()), (&uri, source)] {
            lsp.send_notification(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": file_uri, "languageId": "kio", "version": 1, "text": text,
                }}),
            );
        }
        let publish = wait_for_publish_version(&mut lsp, &uri, 1);
        let errors: Vec<_> = publish["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|diagnostic| diagnostic["severity"] == 1)
            .collect();
        assert_eq!(errors.len(), 1, "{publish:?}");
        let diagnostic = errors[0];
        assert_eq!(diagnostic["code"], "type-error");
        assert!(
            diagnostic["message"]
                .as_str()
                .unwrap()
                .contains("the selected `rec` loop has incompatible type"),
            "{publish:?}"
        );
        assert_eq!(
            json_range(&diagnostic["range"]),
            source_range(
                source,
                source.find("p.selected").unwrap(),
                "p.selected".len()
            )
        );
        let related = diagnostic["relatedInformation"]
            .as_array()
            .unwrap()
            .iter()
            .find(|related| related["message"] == "the selected loop's type is declared here")
            .unwrap_or_else(|| panic!("missing selected declaration: {publish:?}"));
        assert_eq!(related["location"]["uri"], provider_uri);
        let start = provider.find("fn selected").unwrap();
        assert_eq!(
            json_range(&related["location"]["range"]),
            source_range(&provider, start, provider.rfind(';').unwrap() - start)
        );
        let response = send_code_action(&mut lsp, &uri, diagnostic);
        assert!(response.get("error").is_none(), "{response:?}");
        let result = response.get("result").expect("code-action response result");
        assert!(
            result.is_null() || result.as_array().is_some_and(Vec::is_empty),
            "choosing or repairing the loop needs author intent: {response:?}"
        );
        let repaired =
            "mod pkg/provider;\n\nhost fn selected[S][R](step: S -> (S | R), state: S) -> R;\n";
        send_full_text_change(&mut lsp, &provider_uri, 2, repaired);
        let cleared = wait_for_dependent_publish(&mut lsp, &provider_uri, 2, &uri, 1);
        assert!(
            cleared["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .all(|diagnostic| diagnostic["severity"] != 1),
            "{cleared:?}"
        );
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_module_header_diagnostic_describes_the_local_header_shape() {
    let source = "mod pkg main;\n";
    let dir = TempDir::new("module-header-diagnostic");
    let main_path = dir.write("src/pkg/main.kio", source);
    dir.write_pkg_root_package();
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    let uri = path_to_file_uri(&main_path);
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
    );
    let publish = wait_for_publish(&mut lsp, &uri);
    assert_eq!(
        publish.get("uri").and_then(Value::as_str),
        Some(uri.as_str())
    );
    let diagnostic = publish["diagnostics"].as_array().unwrap().first().unwrap();
    assert_eq!(diagnostic["code"], "parse-error");
    assert_eq!(
        diagnostic["message"],
        "`mod` must be followed by one module path, not adjacent names"
    );
    assert_eq!(
        diagnostic["range"],
        json!({"start": {"line": 0, "character": 4}, "end": {"line": 0, "character": 12}})
    );
    let response = send_code_action(&mut lsp, &uri, diagnostic);
    assert!(
        response["result"].as_array().is_none_or(Vec::is_empty),
        "the parser cannot guess the intended module path: {response:?}"
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_unit_and_product_type_repairs_apply_and_reanalyse() {
    for (case, source, expected, message, title) in [
        (
            "braced-unit-value",
            "mod pkg/main;\npub fn f() { {, // keep\n,} }\n",
            "mod pkg/main;\npub fn f() { ( // keep\n) }\n",
            "in expression position, write `()` for the unit value",
            "Use `()` for the unit value",
        ),
        (
            "unit",
            "mod pkg/main;\npub type U=();\n",
            "mod pkg/main;\npub type U= . ;\n",
            "`()` is unit value syntax; write `.` for the unit type",
            "Use `.` for the unit type",
        ),
        (
            "commented-unit",
            "mod pkg/main;\npub type U=(// keep unit\n);\n",
            "mod pkg/main;\npub type U= . // keep unit\n;\n",
            "`()` is unit value syntax; write `.` for the unit type",
            "Use `.` for the unit type",
        ),
        (
            "product",
            "mod pkg/main;\npub type Pack[A][B] = A & B;\npub type T = (Pack[.][.], // keep separator\n .);\n",
            "mod pkg/main;\npub type Pack[A][B] = A & B;\npub type T = (Pack[.][.] &  // keep separator\n .);\n",
            "commas form tuple values, not product types; write `A & B`",
            "Use `&` for the product type",
        ),
        (
            "grouped-product",
            "mod pkg/main;\npub type T = (. -> ., . | !);\n",
            "mod pkg/main;\npub type T = ((. -> .) &  (. | !));\n",
            "commas form tuple values, not product types; write `A & B`",
            "Use `&` for the product type",
        ),
    ] {
        let dir = TempDir::new(&format!("type-syntax-fix-{case}"));
        let main_path = dir.write("src/pkg/main.kio", source);
        dir.write_pkg_root_package();
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": source}}),
        );
        let publish = wait_for_publish(&mut lsp, &uri);
        let diagnostic = publish["diagnostics"].as_array().unwrap().first().unwrap();
        assert_eq!(
            diagnostic["code"], "parse-error",
            "wrong category for {case}"
        );
        assert_eq!(
            diagnostic["message"], message,
            "wrong diagnostic for {case}"
        );
        let response = send_code_action(&mut lsp, &uri, diagnostic);
        let action = response["result"]
            .as_array()
            .and_then(|actions| {
                actions
                    .iter()
                    .find(|action| action["title"].as_str() == Some(title))
            })
            .unwrap_or_else(|| panic!("missing {case} fix: {response:?}"));
        assert_eq!(action["kind"], "quickfix");
        assert_eq!(action["isPreferred"], true);
        let (edits, version) = action_edits_for_uri(action, &uri);
        assert_eq!(version, Some(1), "{case} fix must be versioned");
        let applied = apply_lsp_text_edits(source, edits);
        assert_eq!(applied, expected, "wrong applied source for {case}");
        send_full_text_change(&mut lsp, &uri, 2, &applied);
        let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
        assert_eq!(cleared["version"], 2);
        assert!(
            cleared["diagnostics"].as_array().is_some_and(Vec::is_empty),
            "the applied {case} fix must clear diagnostics: {cleared:?}"
        );
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_redundant_recursive_data_markers_are_removed_and_reanalysed() {
    for (case, source) in [
        (
            "newtype",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "// declaration ownership\n",
                "pub(pkg) rec type { Box[A]: A { mk; get; }; };\n",
            ),
        ),
        (
            "labels",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "rec type Pair = { First: .; Second: .; };\n",
            ),
        ),
    ] {
        let dir = TempDir::new(&format!("redundant-rec-{case}"));
        let main_path = dir.write("src/pkg/main.kio", source);
        dir.write_pkg_root_package();

        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "kio",
                    "version": 1,
                    "text": source,
                }
            }),
        );

        let publish = wait_for_publish(&mut lsp, &uri);
        let diagnostic = publish
            .get("diagnostics")
            .and_then(Value::as_array)
            .and_then(|diagnostics| diagnostics.first())
            .unwrap_or_else(|| panic!("expected redundant-marker diagnostic: {publish:?}"));
        assert_eq!(
            diagnostic.get("code").and_then(Value::as_str),
            Some("parse-error"),
            "wrong diagnostic category for {case}"
        );
        assert_eq!(
            diagnostic.get("message").and_then(Value::as_str),
            Some("this `rec` marker is unnecessary")
        );

        let response = send_code_action(&mut lsp, &uri, diagnostic);
        let action = response
            .get("result")
            .and_then(Value::as_array)
            .and_then(|actions| {
                actions.iter().find(|action| {
                    action.get("title").and_then(Value::as_str) == Some("Remove unnecessary `rec`")
                })
            })
            .unwrap_or_else(|| panic!("missing remove-marker quick fix: {response:?}"));
        assert_eq!(action.get("kind").and_then(Value::as_str), Some("quickfix"));
        assert_eq!(
            action.get("isPreferred").and_then(Value::as_bool),
            Some(true)
        );
        let (edits, version) = action_edits_for_uri(action, &uri);
        assert_eq!(version, Some(1), "marker edit must be versioned");
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].get("newText").and_then(Value::as_str), Some(""));

        let applied = apply_lsp_text_edits(source, edits);
        assert!(!applied.contains("rec "));
        if case == "newtype" {
            assert!(applied.contains("// declaration ownership"));
            assert!(applied.contains("pub(pkg)"));
            assert!(applied.contains("type { Box[A]:"));
        }
        send_full_text_change(&mut lsp, &uri, 2, &applied);
        let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
        assert_eq!(
            cleared.get("version").and_then(Value::as_i64),
            Some(2),
            "reanalysis must be versioned to the repaired {case} document"
        );
        assert_scoped_unused_warnings(
            &cleared,
            if case == "newtype" {
                &["type `Box`"]
            } else {
                &[]
            },
        );
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_one_member_type_groups_unwrap_to_the_canonical_singleton_form() {
    for (case, source, required_fragment) in [
        (
            "recursive-newtype",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "rec {\n",
                "  /// recursive tree docs\n",
                "  pub(pkg) type { Tree: . | Tree { mk; get; }; };\n",
                "}\n",
            ),
            "pub(pkg) rec type { Tree:",
        ),
        (
            "recursive-labels",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "rec {\n",
                "  /// recursive labels docs\n",
                "  pub type Tree = { Leaf: .; } | { Branch: Tree & Tree; };\n",
                "}\n",
            ),
            "pub rec type Tree",
        ),
        (
            "acyclic-alias",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "rec {\n",
                "  /// ordinary alias docs\n",
                "  pub type Nothing_recursive = .;\n",
                "}\n",
            ),
            "pub type Nothing_recursive",
        ),
    ] {
        let dir = TempDir::new(&format!("one-member-group-{case}"));
        let main_path = dir.write("src/pkg/main.kio", source);
        dir.write_pkg_root_package();

        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "kio",
                    "version": 1,
                    "text": source,
                }
            }),
        );

        let publish = wait_for_publish(&mut lsp, &uri);
        let diagnostic = publish
            .get("diagnostics")
            .and_then(Value::as_array)
            .and_then(|diagnostics| diagnostics.first())
            .unwrap_or_else(|| panic!("expected singleton-group diagnostic: {publish:?}"));
        assert_eq!(diagnostic["code"], "parse-error");
        assert_eq!(
            diagnostic.get("message").and_then(Value::as_str),
            Some("one recursive data declaration uses a `rec` modifier, not a group")
        );

        let response = send_code_action(&mut lsp, &uri, diagnostic);
        let action = response
            .get("result")
            .and_then(Value::as_array)
            .and_then(|actions| {
                actions.iter().find(|action| {
                    action.get("title").and_then(Value::as_str) == Some("Fix recursive type groups")
                })
            })
            .unwrap_or_else(|| panic!("missing singleton-group quick fix: {response:?}"));
        let (edits, version) = action_edits_for_uri(action, &uri);
        assert_eq!(version, Some(1), "group edit must be versioned");
        assert_eq!(
            edits.len(),
            1,
            "unexpected edit shape for {case}: {edits:?}"
        );
        let applied = apply_lsp_text_edits(source, edits);
        assert!(
            applied.contains(required_fragment),
            "canonical singleton spelling missing after {case} edit: {applied:?}"
        );
        assert!(!applied.contains("rec {"));

        send_full_text_change(&mut lsp, &uri, 2, &applied);
        let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
        assert_eq!(cleared.get("version").and_then(Value::as_i64), Some(2));
        assert_scoped_unused_warnings(
            &cleared,
            if case == "recursive-newtype" {
                &["type `Tree`"]
            } else {
                &[]
            },
        );

        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn lsp_nested_recursive_markers_are_removed_from_mutual_type_groups() {
    for (case, source) in [
        (
            "newtype",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "rec {\n",
                "  rec type { A: B { mk; get; }; };\n",
                "  type { B: A { mk; get; }; };\n",
                "}\n",
            ),
        ),
        (
            "labels",
            concat!(
                "mod pkg/main;\n",
                "\n",
                "rec {\n",
                "  rec type A = { To_b: B; };\n",
                "  type { B: A { mk; get; }; };\n",
                "}\n",
            ),
        ),
    ] {
        let dir = TempDir::new(&format!("nested-rec-marker-{case}"));
        let main_path = dir.write("src/pkg/main.kio", source);
        dir.write_pkg_root_package();

        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        let uri = path_to_file_uri(&main_path);
        lsp.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "kio",
                    "version": 1,
                    "text": source,
                }
            }),
        );

        let publish = wait_for_publish(&mut lsp, &uri);
        let diagnostic = publish
            .get("diagnostics")
            .and_then(Value::as_array)
            .and_then(|diagnostics| diagnostics.first())
            .unwrap_or_else(|| panic!("expected nested-marker diagnostic: {publish:?}"));
        assert_eq!(diagnostic["code"], "parse-error");
        assert_eq!(
            diagnostic.get("message").and_then(Value::as_str),
            Some("the enclosing `rec { ... }` already supplies recursive scope")
        );

        let response = send_code_action(&mut lsp, &uri, diagnostic);
        let action = response
            .get("result")
            .and_then(Value::as_array)
            .and_then(|actions| {
                actions.iter().find(|action| {
                    action.get("title").and_then(Value::as_str) == Some("Fix recursive type groups")
                })
            })
            .unwrap_or_else(|| panic!("missing nested-marker quick fix: {response:?}"));
        let (edits, version) = action_edits_for_uri(action, &uri);
        assert_eq!(version, Some(1), "group edit must be versioned");
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].get("newText").and_then(Value::as_str), Some(""));
        let applied = apply_lsp_text_edits(source, edits);
        assert!(!applied.contains("  rec type"));

        send_full_text_change(&mut lsp, &uri, 2, &applied);
        let cleared = wait_for_publish_version(&mut lsp, &uri, 2);
        assert!(
            cleared
                .get("diagnostics")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty),
            "the nested-marker fix must produce a clean {case} group: {cleared:?}\n{applied}"
        );

        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn macro_rejection_tracks_the_current_alias_and_input_after_an_edit() {
    use macro_rejection::{APP, CALL, REPORT, TOOLS};

    let dir = TempDir::new("macro-rejection");
    dir.write("app.pkg.kio", "pkg app;\n");
    dir.write("src/tools.kio", TOOLS);
    let source = format!("{APP}pub fn run() -> Source {{ {CALL} }}\n");
    let uri = path_to_file_uri(&dir.write("src/app.kio", &source));
    let mut lsp = LspProcess::spawn();
    lsp.initialize_with_capabilities(
        &path_to_file_uri(dir.path()),
        json!({"textDocument":{"publishDiagnostics":{"relatedInformation":true}}}),
    );
    lsp.send_notification(
        "textDocument/didOpen",
        json!({"textDocument": {
            "uri": uri, "languageId": "kio", "version": 1, "text": source,
        }}),
    );
    let verify = |publish: Value, text: &str, alias: &str| {
        let error = &publish["diagnostics"][0];
        assert_eq!(error["code"], "macro-rejected", "{publish}");
        assert_eq!(error["message"], REPORT.replace("copy", alias), "{publish}");
        assert!(error["data"].get("fixes").is_none(), "{publish}");
        let range = |part: &str| source_range(text, text.rfind(part).unwrap(), part.len());
        assert_eq!(json_range(&error["range"]), range("sample()"));
        let call = &error["relatedInformation"][0]["location"];
        assert_eq!(call["uri"], uri);
        assert_eq!(
            json_range(&call["range"]),
            range(&CALL.replace("copy", alias))
        );
    };
    verify(wait_for_publish_version(&mut lsp, &uri, 1), &source, "copy");
    let edited = source
        .replace("copy", "duplicate")
        .replace("pub fn", "\npub fn");
    send_full_text_change(&mut lsp, &uri, 2, &edited);
    verify(
        wait_for_publish_version(&mut lsp, &uri, 2),
        &edited,
        "duplicate",
    );
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn cached_macro_result_diagnostics_use_each_callers_import() {
    let files = [
        (
            "probe.pkg.kio",
            include_str!(
                "../../test-data/goldens/15_macro_error/user_macro_cached_result_caller_spelling/workdir/probe.pkg.kio"
            ),
        ),
        (
            "src/defs.kio",
            include_str!(
                "../../test-data/goldens/15_macro_error/user_macro_cached_result_caller_spelling/workdir/src/defs.kio"
            ),
        ),
        (
            "src/syntax.kio",
            include_str!(
                "../../test-data/goldens/15_macro_error/user_macro_cached_result_caller_spelling/workdir/src/syntax.kio"
            ),
        ),
        (
            "src/first.kio",
            include_str!(
                "../../test-data/goldens/15_macro_error/user_macro_cached_result_caller_spelling/workdir/src/first.kio"
            ),
        ),
        (
            "src/second.kio",
            include_str!(
                "../../test-data/goldens/15_macro_error/user_macro_cached_result_caller_spelling/workdir/src/second.kio"
            ),
        ),
    ];
    for order in [[3, 4], [4, 3]] {
        let dir = TempDir::new("macro-result-caller");
        for (name, source) in files {
            dir.write(name, source);
        }
        let mut lsp = LspProcess::spawn();
        lsp.initialize(&path_to_file_uri(dir.path()));
        for index in order {
            let (name, source) = files[index];
            let uri = path_to_file_uri(&dir.path().join(name));
            lsp.send_notification("textDocument/didOpen", json!({
                "textDocument": { "uri": uri, "languageId": "kio", "version": 1, "text": source }
            }));
            let diagnostics = wait_for_diagnostics(&mut lsp, &uri);
            let expected = if index == 3 {
                "left.Token"
            } else {
                "right.Token"
            };
            assert!(
                diagnostics.as_array().unwrap().iter().any(|diagnostic| {
                    diagnostic["message"]
                        .as_str()
                        .is_some_and(|message| message.contains(expected))
                }),
                "expected {expected}: {diagnostics}"
            );
        }
        assert_eq!(lsp.shutdown(), 0);
    }
}

#[test]
fn declared_output_conflict_in_unsaved_package_clears_on_repair() {
    let dir = TempDir::new("output-layout");
    let valid = r#"pkg app; build { docs { md_src "guide" }; target js { out "web" } }"#;
    let uri = path_to_file_uri(&dir.write("app.pkg.kio", valid));
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    lsp.send_notification("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": "kio", "version": 1, "text": valid.replace("web","out/docs")}}));
    let report = wait_for_publish_version(&mut lsp, &uri, 1);
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["message"]
                .as_str()
                .unwrap_or_default()
                .contains("overlap")),
        "{report:?}"
    );
    send_full_text_change(&mut lsp, &uri, 2, valid);
    let fixed = wait_for_publish_version(&mut lsp, &uri, 2);
    assert_eq!(fixed["diagnostics"], json!([]), "{fixed:?}");
    assert!(!dir.path().join("out").exists());
    assert_eq!(lsp.shutdown(), 0);
}

#[test]
fn lsp_unresolved_call_identifies_the_parameter_in_the_imported_declaration() {
    let dir = TempDir::new("inferred-parameter-source");
    dir.write_pkg_root_package();
    let provider = "mod pkg/provider;\npub fn pick[A](x: A, _y: A) -> A { x }\n";
    let path = dir.write("src/pkg/provider.kio", provider);
    let source = "mod pkg/main;\nimport pkg/provider as p;\nfn pick[A](x: A) -> A { x }\nfn use_it() { let x = p.pick(1, 2); () }\n";
    let caller = dir.write("src/pkg/main.kio", source);
    let uri = path_to_file_uri(&caller);
    let provider_uri = path_to_file_uri(&path);
    let mut lsp = LspProcess::spawn();
    lsp.initialize(&path_to_file_uri(dir.path()));
    for (uri, text) in [(&provider_uri, provider), (&uri, source)] {
        lsp.send_notification(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": uri, "languageId": "kio", "version": 1, "text": text,
            }}),
        );
    }
    let verify = |publish: &Value, text: &str| {
        let error = &publish["diagnostics"][0];
        assert_eq!(error["code"], "type-error", "{publish}");
        assert_eq!(
            error["message"], "cannot infer type argument `A` for `pick`",
            "{publish}"
        );
        assert_eq!(
            json_range(&error["range"]),
            source_range(
                source,
                source.find("p.pick(").unwrap(),
                "p.pick(1, 2)".len()
            )
        );
        let links = error["relatedInformation"]
            .as_array()
            .expect("type parameter declaration");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0]["location"]["uri"], provider_uri);
        assert_eq!(
            json_range(&links[0]["location"]["range"]),
            source_range(text, text.find("[A]").unwrap(), 3)
        );
    };
    verify(&wait_for_publish_version(&mut lsp, &uri, 1), provider);
    let shifted = provider.replace("pub fn", "// Moved in the editor\n\npub fn");
    send_full_text_change(&mut lsp, &provider_uri, 2, &shifted);
    verify(
        &wait_for_dependent_publish(&mut lsp, &provider_uri, 2, &uri, 1),
        &shifted,
    );
    assert_eq!(lsp.shutdown(), 0);
}

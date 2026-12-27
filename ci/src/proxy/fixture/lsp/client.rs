use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

const SERVER_TIMEOUT: Duration = Duration::from_secs(15);

struct WriteRequest {
    frames: Vec<u8>,
    written: Sender<io::Result<()>>,
}

pub(super) struct Client {
    child: Child,
    writes: Option<Sender<WriteRequest>>,
    replies: Receiver<Result<Value, String>>,
    next_id: u32,
    deadline: Instant,
}

impl Client {
    pub(super) fn run(
        root_uri: &str,
        exercise: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut client = Self::start()?;
        client.request(
            "initialize",
            json!({"rootUri": root_uri, "capabilities": {}}),
        )?;
        client.notify(notification("initialized", json!({})))?;
        exercise(&mut client)?;
        client.request("shutdown", Value::Null)?;
        client.notify(notification("exit", Value::Null))?;

        // Keep stdin open after exit to check that the server honors the
        // protocol instead of stopping only after reading EOF.
        let status = wait_until(&mut client.child, client.deadline)
            .map_err(|error| format!("waiting for the LSP process: {error}"))?
            .ok_or_else(|| timeout("waiting for the server to exit"))?;
        if !status.success() {
            return Err(format!("LSP server exited with {status}"));
        }
        Ok(())
    }

    fn start() -> Result<Self, String> {
        let compiler = env::var_os("KIO_BIN").ok_or("KIO_BIN is required for the LSP fixture")?;
        let mut child = Command::new(compiler)
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| format!("starting KIO_BIN lsp: {error}"))?;
        let deadline = Instant::now() + SERVER_TIMEOUT;
        let mut stdin = child.stdin.take().expect("piped LSP stdin");
        let stdout = child.stdout.take().expect("piped LSP stdout");
        let (writes, outgoing) = mpsc::channel::<WriteRequest>();
        let (incoming, replies) = mpsc::channel();
        let client = Self {
            child,
            writes: Some(writes),
            replies,
            next_id: 0,
            deadline,
        };

        // A proxy or its child can retain a pipe after the session fails.
        // Bound both directions without waiting on a blocked pipe worker.
        thread::Builder::new()
            .name("LSP input".into())
            .spawn(move || {
                for WriteRequest { frames, written } in outgoing {
                    let result = stdin.write_all(&frames);
                    let failed = result.is_err();
                    if written.send(result).is_err() || failed {
                        break;
                    }
                }
            })
            .map_err(|error| format!("starting LSP input worker: {error}"))?;
        thread::Builder::new()
            .name("LSP output".into())
            .spawn(move || {
                let mut stdout = BufReader::new(stdout);
                loop {
                    let result = read_message(&mut stdout);
                    let failed = result.is_err();
                    if incoming.send(result).is_err() || failed {
                        break;
                    }
                }
            })
            .map_err(|error| format!("starting LSP output worker: {error}"))?;
        Ok(client)
    }

    pub(super) fn open(uri: &str, version: u32, text: &str) -> Value {
        notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {"uri": uri, "languageId": "kio", "version": version, "text": text},
            }),
        )
    }

    pub(super) fn change(uri: &str, version: u32, text: &str) -> Value {
        notification(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": uri, "version": version},
                "contentChanges": [{"text": text}],
            }),
        )
    }

    pub(super) fn close(uri: &str) -> Value {
        notification(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        )
    }

    pub(super) fn notify(&mut self, message: Value) -> Result<(), String> {
        self.notify_batch(&[message])
    }

    pub(super) fn notify_batch(&mut self, messages: &[Value]) -> Result<(), String> {
        let frames = frame_messages(messages)?;
        let (written, result) = mpsc::channel();
        self.writes
            .as_ref()
            .expect("live LSP input worker")
            .send(WriteRequest { frames, written })
            .map_err(|_| "LSP input worker stopped while sending a message")?;
        receive_before(&result, self.deadline, "sending an LSP message")?
            .map_err(|error| format!("writing LSP messages: {error}"))
    }

    pub(super) fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        let mut message = notification(method, params);
        message["id"] = json!(id);
        self.notify(message)
            .map_err(|error| format!("sending {method}: {error}"))?;
        loop {
            let mut reply = self
                .receive()
                .map_err(|error| format!("awaiting {method}: {error}"))?;
            if reply["id"] == id {
                if reply.get("error").is_some() {
                    return Err(format!("{method} returned a JSON-RPC error: {reply}"));
                }
                return reply
                    .as_object_mut()
                    .and_then(|object| object.remove("result"))
                    .ok_or_else(|| format!("{method} reply lacked a result: {reply}"));
            }
        }
    }

    pub(super) fn diagnostic(
        &mut self,
        uri: &str,
        version: u32,
        expected: &str,
        matches: impl Fn(&Value) -> bool,
    ) -> Result<Value, String> {
        loop {
            let (actual_uri, diagnostics) = self.diagnostics(version).map_err(|error| {
                format!("awaiting {expected} for {uri} at version {version}: {error}")
            })?;
            if actual_uri == uri
                && let Some(item) = diagnostics.into_iter().find(&matches)
            {
                return Ok(item);
            }
        }
    }

    pub(super) fn expect_diagnostics(
        &mut self,
        version: u32,
        expected: &[(&str, Option<&str>)],
    ) -> Result<(), String> {
        let mut pending = expected.to_vec();
        while !pending.is_empty() {
            let (uri, diagnostics) = self.diagnostics(version).map_err(|error| {
                format!("awaiting diagnostics at version {version} for {pending:?}: {error}")
            })?;
            if let Some(index) = pending.iter().position(|(target, _)| *target == uri) {
                let (_, name) = pending.swap_remove(index);
                let matched = match name {
                    Some(name) => diagnostics.iter().any(|item| super::unresolved(item, name)),
                    None => diagnostics.is_empty(),
                };
                if !matched {
                    return Err(format!(
                        "unexpected diagnostics for {uri} at version {version}, expected {name:?}: {diagnostics:?}"
                    ));
                }
            }
        }
        Ok(())
    }

    fn diagnostics(&mut self, version: u32) -> Result<(String, Vec<Value>), String> {
        loop {
            let mut message = self.receive()?;
            if message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["version"] == version
            {
                let params = &mut message["params"];
                let uri = params["uri"]
                    .as_str()
                    .ok_or_else(|| format!("diagnostics lacked a URI: {params}"))?
                    .to_owned();
                let Value::Array(items) = params["diagnostics"].take() else {
                    return Err(format!("expected an array of diagnostics for {uri}"));
                };
                return Ok((uri, items));
            }
        }
    }

    fn receive(&self) -> Result<Value, String> {
        receive_before(&self.replies, self.deadline, "awaiting an LSP message")?
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.writes.take();
        if self.child.try_wait().ok().flatten().is_some() {
            return;
        }
        #[cfg(unix)]
        {
            // The Unix compiler proxy forwards TERM to its compiler. Keep
            // the child in the process group Brush owns for the whole script.
            use nix::{
                sys::signal::{Signal, kill},
                unistd::Pid,
            };
            if kill(Pid::from_raw(self.child.id() as i32), Signal::SIGTERM).is_ok()
                && wait_until(&mut self.child, Instant::now() + Duration::from_millis(250))
                    .ok()
                    .flatten()
                    .is_some()
            {
                return;
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn wait_until(child: &mut Child, deadline: Instant) -> io::Result<Option<ExitStatus>> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        thread::sleep(remaining.min(Duration::from_millis(10)));
    }
}

fn timeout(activity: &str) -> String {
    format!(
        "LSP timed out after {}s while {activity}",
        SERVER_TIMEOUT.as_secs()
    )
}

fn receive_before<T>(
    receiver: &Receiver<T>,
    deadline: Instant,
    activity: &str,
) -> Result<T, String> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(timeout(activity));
    }
    receiver
        .recv_timeout(remaining)
        .map_err(|error| match error {
            RecvTimeoutError::Timeout => timeout(activity),
            RecvTimeoutError::Disconnected => format!("LSP worker stopped while {activity}"),
        })
}

fn frame_messages(messages: &[Value]) -> Result<Vec<u8>, String> {
    let mut frames = Vec::new();
    for message in messages {
        let body = serde_json::to_vec(message)
            .map_err(|error| format!("encoding LSP message: {error}"))?;
        write!(frames, "Content-Length: {}\r\n\r\n", body.len())
            .map_err(|error| error.to_string())?;
        frames.extend(body);
    }

    Ok(frames)
}

fn read_message(stdout: &mut impl BufRead) -> Result<Value, String> {
    let mut content_length = None;
    let mut line = String::new();
    loop {
        line.clear();
        if stdout
            .read_line(&mut line)
            .map_err(|error| format!("reading LSP headers: {error}"))?
            == 0
        {
            return Err("LSP closed its output before the expected message".into());
        }
        if line.trim().is_empty() {
            break;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| format!("invalid LSP header {line:?}"))?;
        if name.eq_ignore_ascii_case("Content-Length") {
            if content_length.is_some() {
                return Err("duplicate LSP Content-Length header".into());
            }
            content_length = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|error| format!("invalid LSP Content-Length: {error}"))?,
            );
        }
    }
    let length = content_length.ok_or("missing LSP Content-Length header")?;
    let mut body = Vec::new();
    stdout
        .by_ref()
        .take(length as u64)
        .read_to_end(&mut body)
        .map_err(|error| format!("reading LSP message body: {error}"))?;
    if body.len() != length {
        return Err(format!(
            "LSP message ended after {} of {length} bytes",
            body.len()
        ));
    }
    serde_json::from_slice(&body).map_err(|error| format!("decoding LSP message: {error}"))
}
fn notification(method: &str, params: Value) -> Value {
    let mut message = json!({"jsonrpc": "2.0", "method": method});
    if !params.is_null() {
        message["params"] = params;
    }
    message
}

pub(super) fn file_uri(path: &Path) -> Result<String, String> {
    let absolute =
        fs::canonicalize(path).map_err(|error| format!("resolving {}: {error}", path.display()))?;
    let path = absolute
        .to_str()
        .ok_or_else(|| format!("file URI requires a Unicode path: {}", absolute.display()))?;
    encode_file_uri(path, cfg!(windows))
}

fn encode_file_uri(path: &str, windows: bool) -> Result<String, String> {
    let mut uri = String::from("file://");
    if windows {
        let path = path
            .strip_prefix(r"\\?\")
            .unwrap_or(path)
            .replace('\\', "/");
        if let Some(unc) = path
            .strip_prefix("UNC/")
            .or_else(|| path.strip_prefix("unc/"))
            .or_else(|| path.strip_prefix("//"))
        {
            let (host, local) = unc
                .split_once('/')
                .ok_or_else(|| format!("missing share in UNC path {path:?}"))?;
            append_uri(&mut uri, host, false);
            uri.push('/');
            append_uri(&mut uri, local, true);
        } else {
            uri.push('/');
            append_uri(&mut uri, &path, true);
        }
    } else {
        append_uri(&mut uri, path, true);
    }
    Ok(uri)
}

fn append_uri(uri: &mut String, path: &str, allow_colon: bool) {
    const HEX: &[u8] = b"0123456789ABCDEF";
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) || (allow_colon && byte == b':')
        {
            uri.push(char::from(byte));
        } else {
            uri.push('%');
            uri.push(char::from(HEX[usize::from(byte >> 4)]));
            uri.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_split_consecutive_json_messages_at_byte_lengths() {
        let messages = [json!({"text": "á\n雪"}), json!({"id": 2, "result": null})];
        let frames = frame_messages(&messages).unwrap();
        let mut input = frames.as_slice();
        for expected in messages {
            assert_eq!(read_message(&mut input).unwrap(), expected);
        }
        assert!(input.is_empty());
    }

    #[test]
    fn accepts_additional_headers_and_reports_truncated_message_bodies() {
        let mut input = &b"Content-Type: application/vscode-jsonrpc; charset=utf-8\r\ncOnTeNt-LeNgTh: 3\r\n\r\n{}"[..];
        let error = read_message(&mut input).unwrap_err();
        assert!(error.contains("ended after 2 of 3 bytes"), "{error}");
    }

    #[test]
    fn escapes_uri_syntax_and_normalizes_windows_roots() {
        assert_eq!(
            encode_file_uri("/tmp/with space/#%雪?.kio", false).unwrap(),
            "file:///tmp/with%20space/%23%25%E9%9B%AA%3F.kio"
        );
        assert_eq!(
            encode_file_uri(r"\\?\C:\with space\a.kio", true).unwrap(),
            "file:///C:/with%20space/a.kio"
        );
        assert_eq!(
            encode_file_uri(r"\\?\UNC\server\share\a#b.kio", true).unwrap(),
            "file://server/share/a%23b.kio"
        );
    }
}

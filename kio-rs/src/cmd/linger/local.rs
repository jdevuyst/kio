//! A per-user local socket, shared by one project and one installation.
//! The socket only accepts the bytes of files the caller has already read.
//! It never reads the project, writes package caches, or evaluates code.
use super::IdleTimeout;
use crate::pass::{parser, tree_skeleton::SkeletonFile};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

// These bounds only govern reuse. Oversized inputs and trees go through
// the ordinary parser, as do lexical failures and interrupted replies.
const MAX_INPUT: usize = 1024 * 1024;
const MAX_REPLY: usize = 8 * MAX_INPUT;
const CAPACITY: usize = 64 * MAX_INPUT;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

#[cfg(unix)]
fn private_dir() -> io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let user = rustix::process::geteuid().as_raw();
    // Even the platform temporary directory can exceed sockaddr_un on macOS.
    let path = PathBuf::from(format!("/tmp/kio-{user}"));
    match fs::DirBuilder::new().mode(0o700).create(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let metadata = path.symlink_metadata()?;
    if !metadata.is_dir() || metadata.uid() != user || metadata.mode() & 0o077 != 0 {
        return Err(io::Error::other(format!(
            "{} must be a private directory owned by this user",
            path.display()
        )));
    }
    Ok(path)
}

#[cfg(windows)]
fn private_dir() -> io::Result<PathBuf> {
    // Windows known folders inherit the user's profile ACL.
    let path = dirs::data_local_dir()
        .ok_or_else(|| io::Error::other("cannot locate local application data"))?
        .join("kio");
    fs::create_dir_all(&path)?;
    Ok(path)
}

fn address(project: &[u8; blake3::OUT_LEN], exe: &Path) -> io::Result<PathBuf> {
    let mut hash = blake3::Hasher::new();
    hash.update(project);
    hash.update(exe.canonicalize()?.as_os_str().as_encoded_bytes());
    let id = file_id::get_file_id(exe)?;
    let changed = exe.metadata()?.modified()?;
    hash.update(format!("{id:?} {changed:?}").as_bytes());
    hash.update(crate::cache::identity::COMPILER_CACHE_ID.as_bytes());
    let name = hash.finalize().to_hex();
    Ok(private_dir()?.join(format!("{}.sock", &name[..32])))
}

// A parse receipt only says that the ordinary source walk succeeded for
// these exact paths and bytes. A typecheck still needs separate evidence.
const RECORD_PARSE: u32 = u32::MAX;
const DIGEST_LEN: usize = blake3::OUT_LEN * 2;

pub(super) struct Connection {
    stream: Mutex<Option<UnixStream>>,
    previous: [u8; DIGEST_LEN],
    pub(super) timings: Option<crate::timing::check::Recorder>,
}

fn handshake(mut stream: UnixStream, requested: Option<IdleTimeout>) -> io::Result<Connection> {
    stream.set_read_timeout(Some(CONNECT_TIMEOUT))?;
    stream.set_write_timeout(Some(CONNECT_TIMEOUT))?;
    let seconds = requested.map_or(0, |t| t.duration().as_secs());
    stream.write_all(&seconds.to_le_bytes())?;
    let mut reply = [0; 12];
    stream.read_exact(&mut reply)?;
    if tracing() {
        let pid = u32::from_le_bytes(reply[..4].try_into().unwrap());
        let timeout = u64::from_le_bytes(reply[4..].try_into().unwrap());
        eprintln!("linger session pid={pid} idle={timeout}s");
    }
    let mut previous = [0; DIGEST_LEN];
    stream.read_exact(&mut previous)?;
    Ok(Connection {
        stream: Mutex::new(Some(stream)),
        previous,
        timings: None,
    })
}

fn tracing() -> bool {
    std::env::var_os("KIO_DEBUG_LINGER").is_some()
}

pub(super) fn connect(root: &Path, requested: Option<IdleTimeout>) -> io::Result<Connection> {
    let exe = std::env::current_exe()?;
    let project = blake3::hash(root.canonicalize()?.as_os_str().as_encoded_bytes());
    let path = address(project.as_bytes(), &exe)?;
    if let Ok(stream) = UnixStream::connect(&path)
        && let Ok(connection) = handshake(stream, requested)
    {
        return Ok(connection);
    }
    // Only the first caller needs settings. Later bare requests leave the
    // current timeout unchanged, even if the settings file has changed.
    let timeout = match requested {
        Some(value) => value,
        None => IdleTimeout::configured()
            .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?,
    };
    let mut command = Command::new(exe);
    command
        .args(["debug", "serve-saved"])
        // An idle worker must not keep a handle on the user's project.
        .current_dir(private_dir()?)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    let mut child = command.spawn()?;
    let mut input = child.stdin.take().unwrap();
    input.write_all(&timeout.duration().as_secs().to_le_bytes())?;
    input.write_all(project.as_bytes())?;
    drop(input);
    // The child may outlive a check but exit between prompts of a REPL.
    thread::spawn(move || {
        let _ = child.wait();
    });
    let start = Instant::now();
    loop {
        let result = UnixStream::connect(&path).and_then(|s| handshake(s, requested));
        match result {
            Ok(connection) => return Ok(connection),
            Err(err) if start.elapsed() >= CONNECT_TIMEOUT => return Err(err),
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
}

impl Connection {
    pub(super) fn previous(&self) -> Option<&str> {
        (self.previous[0] != 0)
            .then(|| std::str::from_utf8(&self.previous).ok())
            .flatten()
    }

    pub(super) fn parsed(&self, digest: &str) {
        if digest.len() != DIGEST_LEN {
            return;
        }
        let _ = self.request(|client| {
            client.write_all(&RECORD_PARSE.to_le_bytes())?;
            client.write_all(digest.as_bytes())?;
            client.read_exact(&mut [0])
        });
    }

    // Include time queued on the connection, even when a failed exchange
    // sends us back to local parsing. Never reuse a stream after losing framing.
    fn request<T>(&self, send: impl FnOnce(&mut UnixStream) -> io::Result<T>) -> Option<T> {
        let start = self.timings.as_ref().map(|_| Instant::now());
        let result = self.stream.lock().ok().and_then(|mut connection| {
            let result = send(connection.as_mut()?);
            if result.is_err() {
                *connection = None;
            }
            result.ok()
        });
        if let (Some(observer), Some(start)) = (&self.timings, start) {
            let elapsed = start.elapsed();
            observer.access(|d| *d.exchanges.get_or_insert(Duration::ZERO) += elapsed);
        }
        result
    }

    pub(super) fn syntax(&self, source: &str) -> Option<SkeletonFile> {
        if source.len() > MAX_INPUT {
            return None;
        }
        let (data, hit) = self.request(|client| exchange(client, source))?;
        let decoded = postcard::from_bytes(&data).ok()?;
        if let Some(observer) = &self.timings {
            observer.access(|d| {
                if hit {
                    d.syntax_reused += 1;
                } else {
                    d.syntax_parsed += 1;
                }
            });
        }
        Some(decoded)
    }
}

fn exchange(stream: &mut UnixStream, source: &str) -> io::Result<(Vec<u8>, bool)> {
    stream.write_all(&(source.len() as u32).to_le_bytes())?;
    stream.write_all(source.as_bytes())?;
    let mut header = [0; 5];
    stream.read_exact(&mut header)?;
    let len = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
    if len > MAX_REPLY {
        return Err(io::Error::other("oversized syntax tree"));
    }
    let mut data = vec![0; len];
    stream.read_exact(&mut data)?;
    if tracing() {
        let event = match header[4] {
            1 => "hit",
            0 if len != 0 => "miss",
            _ => "bypass",
        };
        eprintln!("linger syntax {event}");
    }
    Ok((data, header[4] == 1))
}

#[derive(Default)]
struct Trees {
    previous: Option<[u8; DIGEST_LEN]>,
    entries: HashMap<String, Arc<[u8]>>,
    bytes: usize,
}

impl Trees {
    fn lookup(&self, source: &str) -> Option<Arc<[u8]>> {
        self.entries.get(source).cloned()
    }

    fn insert(&mut self, source: String, tree: Arc<[u8]>) {
        let cost = source.len() + tree.len() + 128;
        if self.bytes + cost > CAPACITY {
            *self = Self::default();
        }
        if let std::collections::hash_map::Entry::Vacant(slot) = self.entries.entry(source) {
            slot.insert(tree);
            self.bytes += cost;
        }
    }
}

fn wire_depth_ok(nodes: &[crate::pass::tree_skeleton::SkeletonNode], depth: usize) -> bool {
    use crate::pass::tree_skeleton::SkeletonNode;
    depth < 128
        && nodes.iter().all(|node| match node {
            SkeletonNode::Leaf(_) => true,
            SkeletonNode::Group { children, .. } => wire_depth_ok(children, depth + 1),
        })
}

fn encode(source: &str) -> Option<Arc<[u8]>> {
    let syntax = parser::lex_and_build(source).ok()?;
    // The wire codec is recursive. Do not add a nesting limit to Kio
    // itself. Deep inputs go back to the ordinary in-process parser.
    if !wire_depth_ok(&syntax.children, 0) {
        return None;
    }
    let bytes = postcard::to_allocvec(&syntax).ok()?;
    (bytes.len() <= MAX_REPLY).then(|| bytes.into())
}

fn respond(mut client: UnixStream, trees: &Mutex<Trees>) -> io::Result<()> {
    loop {
        let mut header = [0; 4];
        client.read_exact(&mut header)?;
        if u32::from_le_bytes(header) == RECORD_PARSE {
            let mut digest = [0; DIGEST_LEN];
            client.read_exact(&mut digest)?;
            trees.lock().unwrap().previous = Some(digest);
            client.write_all(&[1])?;
            continue;
        }
        let len = u32::from_le_bytes(header) as usize;
        if len > MAX_INPUT {
            return Err(io::Error::other("oversized source"));
        }
        let mut data = vec![0; len];
        client.read_exact(&mut data)?;
        let source = String::from_utf8(data).map_err(io::Error::other)?;
        let found = trees.lock().unwrap().lookup(&source);
        let hit = found.is_some();
        let body = found
            .or_else(|| {
                let body = encode(&source)?;
                trees.lock().unwrap().insert(source, Arc::clone(&body));
                Some(body)
            })
            .unwrap_or_default();
        let mut reply = [0; 5];
        reply[..4].copy_from_slice(&(body.len() as u32).to_le_bytes());
        reply[4] = u8::from(hit);
        client.write_all(&reply)?;
        client.write_all(&body)?;
    }
}

enum Event {
    Open(UnixStream, u64),
    Done,
    Failed(io::Error),
}

struct Finish(mpsc::Sender<Event>);

impl Drop for Finish {
    fn drop(&mut self) {
        let _ = self.0.send(Event::Done);
    }
}

fn accept(listener: UnixListener, tx: mpsc::Sender<Event>) {
    loop {
        let mut stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                let _ = tx.send(Event::Failed(e));
                return;
            }
        };
        let mut header = [0; 8];
        if stream.set_read_timeout(Some(CONNECT_TIMEOUT)).is_err()
            || stream.read_exact(&mut header).is_err()
            || stream.set_read_timeout(None).is_err()
        {
            continue;
        }
        if tx
            .send(Event::Open(stream, u64::from_le_bytes(header)))
            .is_err()
        {
            break;
        }
    }
}

fn run(listener: UnixListener, timeout: Duration) -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    let requests = tx.clone();
    thread::spawn(move || accept(listener, requests));
    let trees = Arc::new(Mutex::new(Trees::default()));
    let mut idle = super::idle::Idle::new(timeout, Instant::now());
    loop {
        let event = if let Some(remaining) = idle.remaining(Instant::now()) {
            if remaining.is_zero() {
                return Ok(());
            }
            // Never add an arbitrary user-supplied u64 to a platform clock.
            match rx.recv_timeout(remaining.min(Duration::from_secs(86400))) {
                Ok(event) => event,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            }
        } else {
            rx.recv().map_err(io::Error::other)?
        };
        match event {
            Event::Failed(err) => return Err(err),
            Event::Done => idle.finish(Instant::now()),
            Event::Open(mut stream, seconds) => {
                let timeout = idle.start(seconds);
                let done = Finish(tx.clone());
                let trees = Arc::clone(&trees);
                thread::Builder::new()
                    .stack_size(crate::worker_stack_bytes())
                    .spawn(move || {
                        let _done = done;
                        let mut reply = [0; 12];
                        reply[..4].copy_from_slice(&std::process::id().to_le_bytes());
                        reply[4..].copy_from_slice(&timeout.as_secs().to_le_bytes());
                        let previous = trees.lock().unwrap().previous.unwrap_or([0; DIGEST_LEN]);
                        if stream
                            .write_all(&reply)
                            .and_then(|_| stream.write_all(&previous))
                            .is_ok()
                        {
                            let _ = respond(stream, &trees);
                        }
                    })?;
            }
        }
    }
}

fn remove_socket(path: &Path) -> io::Result<()> {
    let metadata = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    #[cfg(unix)]
    let socket = std::os::unix::fs::FileTypeExt::is_socket(&metadata.file_type());
    #[cfg(windows)]
    let socket = {
        use std::os::windows::fs::MetadataExt;
        // Windows represents an AF_UNIX socket by a non-link reparse point.
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            && !metadata.is_symlink()
            && !metadata.is_dir()
    };
    if !socket {
        return Err(io::Error::other("unexpected file at session address"));
    }
    fs::remove_file(path)
}

pub(super) fn serve() -> io::Result<()> {
    let mut bytes = [0; 8];
    io::stdin().read_exact(&mut bytes)?;
    let timeout = Duration::from_secs(u64::from_le_bytes(bytes));
    if timeout.is_zero() {
        return Err(io::Error::other("empty timeout"));
    }
    let mut project = [0; blake3::OUT_LEN];
    io::stdin().read_exact(&mut project)?;
    let path = address(&project, &std::env::current_exe()?)?;
    // Concurrent starters elect one owner. Only it can reclaim a socket
    // left by an interrupted process. Different builds use disjoint paths.
    let lock = path.with_extension("lock");
    let mut options = fs::File::options();
    options.read(true).write(true);
    let (owner, existing) = match options.create_new(true).open(&lock) {
        Ok(file) => (file, None),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            if !lock.symlink_metadata()?.is_file() {
                return Err(io::Error::other("unexpected session lock"));
            }
            let id = file_id::get_file_id(&lock)?;
            (options.create_new(false).open(&lock)?, Some(id))
        }
        Err(err) => return Err(err),
    };
    match owner.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Ok(()),
        Err(fs::TryLockError::Error(e)) => return Err(e),
    }
    // A departing owner may have unlinked this lock while we were
    // opening it. Never reclaim a new owner's endpoint using an old lock.
    if let Some(id) = existing
        && file_id::get_file_id(&lock)? != id
    {
        return Ok(());
    }
    if owner.metadata()?.len() != 0 {
        return Err(io::Error::other("unexpected session lock"));
    }
    remove_socket(&path)?;
    let listener = UnixListener::bind(&path)?;
    let result = run(listener, timeout);
    let _ = remove_socket(&path);
    let _ = fs::remove_file(&lock);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_replies_record_waits_without_claiming_reuse() {
        let dir = tempfile::tempdir_in(private_dir().unwrap()).unwrap();
        let path = dir.path().join("test.sock");
        let listener = UnixListener::bind(&path).unwrap();
        for record in [true, false] {
            let client = UnixStream::connect(&path).unwrap();
            let (peer, _) = listener.accept().unwrap();
            drop(peer);
            let observer = crate::timing::check::Recorder::default();
            let connection = Connection {
                stream: Mutex::new(Some(client)),
                previous: [0; DIGEST_LEN],
                timings: Some(observer.clone()),
            };
            if record {
                connection.parsed(&"a".repeat(DIGEST_LEN));
            } else {
                assert!(connection.syntax("()").is_none());
            }
            assert!(connection.stream.lock().unwrap().is_none());
            observer.access(|data| {
                assert!(data.exchanges.take().is_some());
                assert_eq!((data.syntax_reused, data.syntax_parsed), (0, 0));
            });
            // A second parser can already be waiting when the first loses
            // the stream. Its request must account for the wait as well.
            assert!(connection.syntax("()").is_none());
            assert!(observer.access(|data| data.exchanges.is_some()));
        }
    }

    #[test]
    fn socket_cleanup_leaves_regular_files_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("project.sock");
        fs::write(&path, b"keep").unwrap();
        assert!(remove_socket(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"keep");
    }

    #[test]
    fn deep_input_bypasses_the_wire_codec() {
        let source = format!("{}{}", "(".repeat(200), ")".repeat(200));
        assert!(parser::lex_and_build(&source).is_ok());
        assert!(encode(&source).is_none());
        assert!(encode("()").is_some());
    }
}

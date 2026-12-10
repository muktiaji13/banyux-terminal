use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum IpcRequest {
    Ping,
    ListTabs,
    NewTab {
        cwd: Option<String>,
        profile: Option<String>,
        title: Option<String>,
    },
    SplitPane {
        axis: String,
        cwd: Option<String>,
    },
    FocusTab {
        index: usize,
    },
    SetTheme {
        theme: String,
    },
    ReloadConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IpcTabInfo {
    pub index: usize,
    pub title: String,
    pub active: bool,
    pub pane_count: usize,
    pub cwd: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IpcResponse {
    pub ok: bool,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tabs: Option<Vec<IpcTabInfo>>,
}

impl IpcResponse {
    pub fn success(msg: impl Into<String>) -> Self {
        Self {
            ok: true,
            message: msg.into(),
            tabs: None,
        }
    }

    pub fn error(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: msg.into(),
            tabs: None,
        }
    }
}

pub struct PendingIpcCall {
    pub request: IpcRequest,
    pub reply_tx: mpsc::Sender<IpcResponse>,
}

pub struct IpcServer {
    socket_path: PathBuf,
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<PendingIpcCall>,
    handle: Option<JoinHandle<()>>,
}

impl IpcServer {
    pub fn default_socket_path() -> PathBuf {
        let uid = unsafe { libc::geteuid() };
        if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
            let base = PathBuf::from(xdg);
            if base.is_dir() {
                return base.join("banyux-terminal").join("control.sock");
            }
        }
        PathBuf::from(format!("/tmp/banyux-terminal-{uid}")).join("control.sock")
    }

    pub fn bind(
        socket_path: PathBuf,
        wakeup: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, String> {
        if let Some(parent) = socket_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create IPC socket directory: {e}"))?;
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
                .map_err(|e| format!("Failed to secure IPC directory permissions: {e}"))?;
        }
        if socket_path.exists() {
            let _ = fs::remove_file(&socket_path);
        }

        let listener = UnixListener::bind(&socket_path)
            .map_err(|e| format!("Failed to bind IPC socket {}: {e}", socket_path.display()))?;
        fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("Failed to set 0600 on IPC socket: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("Failed to set nonblocking IPC listener: {e}"))?;

        let (tx, rx) = mpsc::channel::<PendingIpcCall>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let expected_uid = unsafe { libc::geteuid() };

        let handle = thread::Builder::new()
            .name("banyux-term-ipc".into())
            .spawn(move || {
                while !stop_thread.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _addr)) => {
                            handle_ipc_client(stream, expected_uid, &tx, wakeup.as_ref());
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(25));
                        }
                        Err(_) => break,
                    }
                }
            })
            .map_err(|e| format!("Failed to spawn IPC server thread: {e}"))?;

        Ok(Self {
            socket_path,
            stop,
            rx,
            handle: Some(handle),
        })
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    pub fn try_recv(&self) -> Option<PendingIpcCall> {
        self.rx.try_recv().ok()
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = fs::remove_file(&self.socket_path);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

pub fn send_ipc_request(socket_path: &Path, req: &IpcRequest) -> Result<IpcResponse, String> {
    let mut stream = UnixStream::connect(socket_path).map_err(|e| {
        format!(
            "Could not connect to BANYUX Terminal IPC socket at {} ({e}). Ensure `enable_ipc_socket = true` or start with `--listen`.",
            socket_path.display()
        )
    })?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));

    let mut line =
        serde_json::to_string(req).map_err(|e| format!("Failed to encode IPC request: {e}"))?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|e| format!("Failed to send IPC request: {e}"))?;
    stream
        .flush()
        .map_err(|e| format!("Failed to flush IPC request: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut resp_line = String::new();
    reader
        .read_line(&mut resp_line)
        .map_err(|e| format!("Failed to read IPC response: {e}"))?;
    serde_json::from_str::<IpcResponse>(resp_line.trim())
        .map_err(|e| format!("Invalid IPC response payload: {e}"))
}

fn handle_ipc_client(
    mut stream: UnixStream,
    expected_uid: u32,
    tx: &mpsc::Sender<PendingIpcCall>,
    wakeup: Option<&Arc<dyn Fn() + Send + Sync>>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    if !verify_peer_uid(&stream, expected_uid) {
        let _ = write_json_line(
            &mut stream,
            &IpcResponse::error("Permission denied: UID mismatch"),
        );
        return;
    }

    let Ok(cloned) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(cloned);
    let mut raw = String::new();
    if reader.read_line(&mut raw).is_err() || raw.len() > 16 * 1024 {
        let _ = write_json_line(&mut stream, &IpcResponse::error("Malformed IPC request"));
        return;
    }

    let req = match serde_json::from_str::<IpcRequest>(raw.trim()) {
        Ok(r) => r,
        Err(e) => {
            let _ = write_json_line(
                &mut stream,
                &IpcResponse::error(format!("Invalid JSON: {e}")),
            );
            return;
        }
    };

    if req == IpcRequest::Ping {
        let _ = write_json_line(&mut stream, &IpcResponse::success("pong"));
        return;
    }

    let (reply_tx, reply_rx) = mpsc::channel();
    if tx
        .send(PendingIpcCall {
            request: req,
            reply_tx,
        })
        .is_err()
    {
        let _ = write_json_line(
            &mut stream,
            &IpcResponse::error("Terminal window shutting down"),
        );
        return;
    }
    if let Some(cb) = wakeup {
        cb();
    }

    match reply_rx.recv_timeout(Duration::from_secs(3)) {
        Ok(resp) => {
            let _ = write_json_line(&mut stream, &resp);
        }
        Err(_) => {
            let _ = write_json_line(
                &mut stream,
                &IpcResponse::error("Timed out waiting for UI thread"),
            );
        }
    }
}

fn verify_peer_uid(stream: &UnixStream, expected_uid: u32) -> bool {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast::<libc::c_void>(),
            &mut len,
        )
    };
    rc == 0 && cred.uid == expected_uid
}

fn write_json_line(stream: &mut UnixStream, resp: &IpcResponse) -> Result<(), std::io::Error> {
    if let Ok(mut s) = serde_json::to_string(resp) {
        s.push('\n');
        stream.write_all(s.as_bytes())?;
        stream.flush()?;
    }
    Ok(())
}

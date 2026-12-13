use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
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

fn ensure_owned_ipc_dir(dir: &Path, expected_uid: u32) -> Result<(), String> {
    if let Some(parent) = dir.parent() {
        if !parent.as_os_str().is_empty() && parent != Path::new("/") && !parent.exists() {
            fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(parent)
                .map_err(|e| format!("Failed to create IPC parent directory: {e}"))?;
        }
    }
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(format!(
                    "Refusing unsafe IPC socket directory (symlink or non-directory): {}",
                    dir.display()
                ));
            }
            if meta.uid() != expected_uid {
                return Err(format!(
                    "Refusing IPC socket directory owned by uid {} (expected {}): {}",
                    meta.uid(),
                    expected_uid,
                    dir.display()
                ));
            }
            if (meta.mode() & 0o777) != 0o700 {
                fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
                    .map_err(|e| format!("Failed to secure IPC directory permissions: {e}"))?;
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            match fs::DirBuilder::new().mode(0o700).create(dir) {
                Ok(()) => {}
                Err(create_err) if create_err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(create_err) => {
                    return Err(format!(
                        "Failed to create IPC socket directory: {create_err}"
                    ));
                }
            }
            let meta = fs::symlink_metadata(dir)
                .map_err(|err| format!("Failed to stat IPC socket directory: {err}"))?;
            if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != expected_uid {
                return Err(format!(
                    "IPC socket directory failed ownership verification: {}",
                    dir.display()
                ));
            }
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
                .map_err(|err| format!("Failed to secure IPC directory permissions: {err}"))?;
            Ok(())
        }
        Err(e) => Err(format!("Failed to inspect IPC socket directory: {e}")),
    }
}

impl IpcServer {
    pub fn default_socket_path() -> PathBuf {
        let uid = unsafe { libc::geteuid() };
        if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
            let base = PathBuf::from(xdg);
            if let Ok(meta) = fs::symlink_metadata(&base) {
                if !meta.file_type().is_symlink() && meta.is_dir() && meta.uid() == uid {
                    return base.join("banyux-terminal").join("control.sock");
                }
            }
        }
        PathBuf::from(format!("/tmp/banyux-terminal-{uid}")).join("control.sock")
    }

    pub fn bind(
        socket_path: PathBuf,
        wakeup: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, String> {
        let expected_uid = unsafe { libc::geteuid() };
        if let Some(parent) = socket_path.parent() {
            ensure_owned_ipc_dir(parent, expected_uid)?;
        }
        if let Ok(meta) = fs::symlink_metadata(&socket_path) {
            if meta.file_type().is_symlink() || meta.is_dir() {
                return Err(format!(
                    "Refusing to remove symlink or directory at IPC socket path: {}",
                    socket_path.display()
                ));
            }
            if !meta.file_type().is_socket() && !meta.is_file() {
                return Err(format!(
                    "Refusing unsupported file type at IPC socket path: {}",
                    socket_path.display()
                ));
            }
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
    let mut reader = BufReader::new(cloned.take((16 * 1024 + 1) as u64));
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
    let expected_len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let mut len = expected_len;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast::<libc::c_void>(),
            &mut len,
        )
    };
    rc == 0 && len == expected_len && cred.uid == expected_uid
}

fn write_json_line(stream: &mut UnixStream, resp: &IpcResponse) -> Result<(), std::io::Error> {
    if let Ok(mut s) = serde_json::to_string(resp) {
        s.push('\n');
        stream.write_all(s.as_bytes())?;
        stream.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::IpcServer;
    use std::os::unix::fs::symlink;

    #[test]
    fn ipc_server_refuses_symlinked_socket_parent_or_target() {
        let dir = tempfile::tempdir().expect("tempdir");
        let real_dir = dir.path().join("real");
        std::fs::create_dir_all(&real_dir).expect("mkdir real");
        let link_dir = dir.path().join("link_dir");
        symlink(&real_dir, &link_dir).expect("symlink dir");

        let err = IpcServer::bind(link_dir.join("control.sock"), None)
            .err()
            .expect("must reject symlinked IPC directory");
        assert!(err.contains("symlink"));

        let target = real_dir.join("outside.txt");
        std::fs::write(&target, b"keep").expect("write target");
        let sock_link = real_dir.join("control.sock");
        symlink(&target, &sock_link).expect("symlink sock");

        let err2 = IpcServer::bind(sock_link, None)
            .err()
            .expect("must reject symlinked socket path");
        assert!(err2.contains("symlink"));
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
    }
}

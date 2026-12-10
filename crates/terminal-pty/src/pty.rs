use std::collections::BTreeMap;
use std::ffi::CString;
use std::fs;
use std::os::fd::RawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::shell::SpawnSpec;

const READ_CHUNK_BYTES: usize = 16 * 1024;
const COALESCE_CAP_BYTES: usize = 64 * 1024;
const WRITER_QUEUE_DEPTH: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitInfo {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

impl ExitInfo {
    pub fn from_wait_status(status: i32) -> Self {
        if libc::WIFEXITED(status) {
            Self {
                code: Some(libc::WEXITSTATUS(status)),
                signal: None,
            }
        } else if libc::WIFSIGNALED(status) {
            Self {
                code: None,
                signal: Some(libc::WTERMSIG(status)),
            }
        } else {
            Self {
                code: Some(0),
                signal: None,
            }
        }
    }
}

#[derive(Debug)]
pub enum PtyEvent {
    Output(Vec<u8>),
    Exited(ExitInfo),
}

pub struct PtySession {
    master_fd: RawFd,
    child_pid: libc::pid_t,
    shell_program: String,
    writer_tx: Option<mpsc::SyncSender<Vec<u8>>>,
    event_rx: mpsc::Receiver<PtyEvent>,
    exited: Arc<AtomicBool>,
    reader_handle: Option<JoinHandle<()>>,
    writer_handle: Option<JoinHandle<()>>,
}

impl PtySession {
    pub fn spawn(
        spec: &SpawnSpec,
        wakeup: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, String> {
        let master_fd =
            unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
        if master_fd < 0 {
            return Err(format!(
                "posix_openpt failed: {}",
                std::io::Error::last_os_error()
            ));
        }

        if unsafe { libc::grantpt(master_fd) } != 0 {
            let err = std::io::Error::last_os_error();
            unsafe { libc::close(master_fd) };
            return Err(format!("grantpt failed: {err}"));
        }
        if unsafe { libc::unlockpt(master_fd) } != 0 {
            let err = std::io::Error::last_os_error();
            unsafe { libc::close(master_fd) };
            return Err(format!("unlockpt failed: {err}"));
        }

        let mut pts_buf = [0 as libc::c_char; 512];
        if unsafe { libc::ptsname_r(master_fd, pts_buf.as_mut_ptr(), pts_buf.len()) } != 0 {
            let err = std::io::Error::last_os_error();
            unsafe { libc::close(master_fd) };
            return Err(format!("ptsname_r failed: {err}"));
        }

        let ws = libc::winsize {
            ws_row: spec.rows.max(1),
            ws_col: spec.cols.max(2),
            ws_xpixel: spec.pixel_width,
            ws_ypixel: spec.pixel_height,
        };
        let _ = unsafe { libc::ioctl(master_fd, libc::TIOCSWINSZ, &ws) };

        let exe_c = to_cstring(&spec.program)?;
        let mut argv_c: Vec<CString> = Vec::with_capacity(1 + spec.args.len());
        argv_c.push(exe_c.clone());
        for arg in &spec.args {
            argv_c.push(to_cstring(arg)?);
        }
        let mut argv_ptrs: Vec<*const libc::c_char> = argv_c.iter().map(|c| c.as_ptr()).collect();
        argv_ptrs.push(std::ptr::null());

        let env_c = build_child_environment(&spec.env_overrides);
        let mut env_ptrs: Vec<*const libc::c_char> = env_c.iter().map(|c| c.as_ptr()).collect();
        env_ptrs.push(std::ptr::null());

        let cwd_c = to_cstring(&spec.cwd.to_string_lossy())
            .unwrap_or_else(|_| CString::new("/").unwrap_or_default());

        let pid = unsafe { libc::fork() };
        if pid < 0 {
            let err = std::io::Error::last_os_error();
            unsafe { libc::close(master_fd) };
            return Err(format!("fork failed: {err}"));
        }

        if pid == 0 {
            // Child process: strictly async-signal-safe POSIX operations before execvpe.
            unsafe {
                child_after_fork_exec(
                    master_fd,
                    pts_buf.as_ptr(),
                    cwd_c.as_ptr(),
                    exe_c.as_ptr(),
                    argv_ptrs.as_ptr(),
                    env_ptrs.as_ptr(),
                );
            }
        }

        let writer_fd = unsafe { libc::fcntl(master_fd, libc::F_DUPFD_CLOEXEC, 3) };
        if writer_fd < 0 {
            let err = std::io::Error::last_os_error();
            unsafe {
                libc::kill(pid, libc::SIGHUP);
                libc::close(master_fd);
            }
            return Err(format!("dup master_fd failed: {err}"));
        }
        let reader_fd = unsafe { libc::fcntl(master_fd, libc::F_DUPFD_CLOEXEC, 3) };
        if reader_fd < 0 {
            let err = std::io::Error::last_os_error();
            unsafe {
                libc::kill(pid, libc::SIGHUP);
                libc::close(writer_fd);
                libc::close(master_fd);
            }
            return Err(format!("dup reader_fd failed: {err}"));
        }

        let (event_tx, event_rx) = mpsc::channel::<PtyEvent>();
        let (writer_tx, writer_rx) = mpsc::sync_channel::<Vec<u8>>(WRITER_QUEUE_DEPTH);
        let exited = Arc::new(AtomicBool::new(false));
        let exited_reader = Arc::clone(&exited);

        let reader_handle = thread::Builder::new()
            .name("banyux-pty-rx".into())
            .spawn(move || {
                run_pty_reader(reader_fd, pid, event_tx, exited_reader, wakeup);
            })
            .map_err(|e| format!("Failed to spawn PTY reader thread: {e}"))?;

        let writer_handle = thread::Builder::new()
            .name("banyux-pty-tx".into())
            .spawn(move || {
                run_pty_writer(writer_fd, writer_rx);
            })
            .map_err(|e| format!("Failed to spawn PTY writer thread: {e}"))?;

        Ok(Self {
            master_fd,
            child_pid: pid,
            shell_program: spec.program.clone(),
            writer_tx: Some(writer_tx),
            event_rx,
            exited,
            reader_handle: Some(reader_handle),
            writer_handle: Some(writer_handle),
        })
    }

    pub fn child_pid(&self) -> i32 {
        self.child_pid
    }

    pub fn shell_program(&self) -> &str {
        &self.shell_program
    }

    pub fn is_exited(&self) -> bool {
        self.exited.load(Ordering::Acquire)
    }

    pub fn try_recv_event(&self) -> Option<PtyEvent> {
        self.event_rx.try_recv().ok()
    }

    pub fn recv_event_timeout(&self, timeout: Duration) -> Option<PtyEvent> {
        self.event_rx.recv_timeout(timeout).ok()
    }

    pub fn write_input(&self, data: &[u8]) -> Result<(), String> {
        if data.is_empty() || self.is_exited() {
            return Ok(());
        }
        let Some(tx) = &self.writer_tx else {
            return Err("PTY writer closed".into());
        };
        // Split large pastes into 16 KiB chunks so the bounded channel never deadlocks.
        for chunk in data.chunks(16 * 1024) {
            tx.send(chunk.to_vec())
                .map_err(|_| "PTY input stream closed".to_string())?;
        }
        Ok(())
    }

    pub fn resize(
        &self,
        cols: u16,
        rows: u16,
        pixel_width: u16,
        pixel_height: u16,
    ) -> Result<(), String> {
        if self.master_fd < 0 || self.is_exited() {
            return Ok(());
        }
        let ws = libc::winsize {
            ws_row: rows.max(1),
            ws_col: cols.max(2),
            ws_xpixel: pixel_width,
            ws_ypixel: pixel_height,
        };
        let rc = unsafe { libc::ioctl(self.master_fd, libc::TIOCSWINSZ, &ws) };
        if rc != 0 {
            return Err(format!(
                "TIOCSWINSZ failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    pub fn foreground_pgid(&self) -> Option<i32> {
        if self.master_fd < 0 || self.is_exited() {
            return None;
        }
        let pgid = unsafe { libc::tcgetpgrp(self.master_fd) };
        if pgid > 0 {
            Some(pgid)
        } else {
            None
        }
    }

    pub fn has_active_foreground_process(&self) -> bool {
        if self.is_exited() {
            return false;
        }
        match self.foreground_pgid() {
            Some(fg_pgid) => fg_pgid != self.child_pid,
            None => false,
        }
    }

    pub fn foreground_process_name(&self) -> Option<String> {
        let pid = self.foreground_pgid().unwrap_or(self.child_pid);
        let comm_path = format!("/proc/{pid}/comm");
        fs::read_to_string(comm_path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn current_working_directory(&self) -> Option<PathBuf> {
        if self.is_exited() {
            return None;
        }
        let pid = self.foreground_pgid().unwrap_or(self.child_pid);
        fs::read_link(format!("/proc/{pid}/cwd"))
            .or_else(|_| fs::read_link(format!("/proc/{}/cwd", self.child_pid)))
            .ok()
    }

    pub fn terminate(&mut self) {
        self.writer_tx.take();
        if !self.exited.load(Ordering::Acquire) {
            unsafe {
                let _ = libc::kill(-self.child_pid, libc::SIGHUP);
                let _ = libc::kill(self.child_pid, libc::SIGHUP);
            }
        }
        if self.master_fd >= 0 {
            unsafe {
                libc::close(self.master_fd);
            }
            self.master_fd = -1;
        }
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        self.terminate();
        if let Some(w) = self.writer_handle.take() {
            let _ = w.join();
        }
        // Reap promptly if reader thread hasn't finished yet; never leak zombies!
        if !self.exited.load(Ordering::Acquire) {
            let pid = self.child_pid;
            for _ in 0..25 {
                let mut status = 0;
                let rc = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
                if rc == pid || rc < 0 {
                    self.exited.store(true, Ordering::Release);
                    break;
                }
                thread::sleep(Duration::from_millis(2));
            }
            if !self.exited.load(Ordering::Acquire) {
                unsafe {
                    let _ = libc::kill(-pid, libc::SIGKILL);
                    let _ = libc::kill(pid, libc::SIGKILL);
                }
            }
        }
        if let Some(r) = self.reader_handle.take() {
            let _ = r.join();
        }
    }
}

unsafe fn child_after_fork_exec(
    master_fd: RawFd,
    slave_name: *const libc::c_char,
    cwd: *const libc::c_char,
    exe: *const libc::c_char,
    argv: *const *const libc::c_char,
    envp: *const *const libc::c_char,
) -> ! {
    let mut act: libc::sigaction = std::mem::zeroed();
    act.sa_sigaction = libc::SIG_DFL;
    libc::sigemptyset(&mut act.sa_mask);

    for &sig in &[
        libc::SIGINT,
        libc::SIGQUIT,
        libc::SIGTSTP,
        libc::SIGTTIN,
        libc::SIGTTOU,
        libc::SIGPIPE,
        libc::SIGCHLD,
        libc::SIGALRM,
        libc::SIGTERM,
        libc::SIGHUP,
        libc::SIGWINCH,
    ] {
        let _ = libc::sigaction(sig, &act, std::ptr::null_mut());
    }

    let mut empty_mask: libc::sigset_t = std::mem::zeroed();
    libc::sigemptyset(&mut empty_mask);
    let _ = libc::sigprocmask(libc::SIG_SETMASK, &empty_mask, std::ptr::null_mut());

    if libc::setsid() < 0 {
        libc::_exit(126);
    }

    let slave_fd = libc::open(slave_name, libc::O_RDWR);
    if slave_fd < 0 {
        libc::_exit(126);
    }
    let _ = libc::ioctl(slave_fd, libc::TIOCSCTTY, 0);

    let mut tio: libc::termios = std::mem::zeroed();
    if libc::tcgetattr(slave_fd, &mut tio) == 0 {
        tio.c_iflag |= libc::IUTF8;
        let _ = libc::tcsetattr(slave_fd, libc::TCSANOW, &tio);
    }

    if libc::dup2(slave_fd, libc::STDIN_FILENO) < 0
        || libc::dup2(slave_fd, libc::STDOUT_FILENO) < 0
        || libc::dup2(slave_fd, libc::STDERR_FILENO) < 0
    {
        libc::_exit(126);
    }

    if slave_fd > 2 {
        libc::close(slave_fd);
    }
    libc::close(master_fd);

    for fd in 3..1024 {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags >= 0 && (flags & libc::FD_CLOEXEC) == 0 {
            let _ = libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
        }
    }

    if libc::chdir(cwd) != 0 {
        let _ = libc::chdir(c"/".as_ptr());
    }

    libc::execvpe(exe, argv, envp);

    let msg = b"banyux-terminal: failed to execute shell/command\r\n";
    let _ = libc::write(
        libc::STDERR_FILENO,
        msg.as_ptr().cast::<libc::c_void>(),
        msg.len(),
    );
    libc::_exit(127);
}

fn run_pty_reader(
    reader_fd: RawFd,
    child_pid: libc::pid_t,
    event_tx: mpsc::Sender<PtyEvent>,
    exited: Arc<AtomicBool>,
    wakeup: Option<Arc<dyn Fn() + Send + Sync>>,
) {
    let mut temp = vec![0u8; READ_CHUNK_BYTES];

    loop {
        let n = unsafe {
            libc::read(
                reader_fd,
                temp.as_mut_ptr().cast::<libc::c_void>(),
                temp.len(),
            )
        };
        if n > 0 {
            let mut batch = Vec::with_capacity((n as usize).max(READ_CHUNK_BYTES));
            batch.extend_from_slice(&temp[..n as usize]);

            // Coalesce immediately available bytes up to 64 KiB so bursts wake the UI once.
            while batch.len() + READ_CHUNK_BYTES <= COALESCE_CAP_BYTES {
                let mut pfd = libc::pollfd {
                    fd: reader_fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                let ready = unsafe { libc::poll(&mut pfd, 1, 0) };
                if ready > 0 && (pfd.revents & libc::POLLIN) != 0 {
                    let more = unsafe {
                        libc::read(
                            reader_fd,
                            temp.as_mut_ptr().cast::<libc::c_void>(),
                            temp.len(),
                        )
                    };
                    if more > 0 {
                        batch.extend_from_slice(&temp[..more as usize]);
                        continue;
                    }
                }
                break;
            }

            if event_tx.send(PtyEvent::Output(batch)).is_err() {
                break;
            }
            if let Some(cb) = &wakeup {
                cb();
            }
        } else if n == 0 {
            break;
        } else {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            // EIO is normal on Linux when all slave FDs close.
            break;
        }
    }

    unsafe {
        libc::close(reader_fd);
    }

    let mut status: libc::c_int = 0;
    let mut reaped = false;
    for _ in 0..100 {
        let rc = unsafe { libc::waitpid(child_pid, &mut status, libc::WNOHANG) };
        if rc == child_pid {
            reaped = true;
            break;
        } else if rc < 0 {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    if !reaped {
        unsafe {
            let _ = libc::kill(-child_pid, libc::SIGHUP);
            let _ = libc::waitpid(child_pid, &mut status, 0);
        }
    }

    exited.store(true, Ordering::Release);
    let _ = event_tx.send(PtyEvent::Exited(ExitInfo::from_wait_status(status)));
    if let Some(cb) = &wakeup {
        cb();
    }
}

fn run_pty_writer(writer_fd: RawFd, rx: mpsc::Receiver<Vec<u8>>) {
    while let Ok(buf) = rx.recv() {
        let mut written = 0usize;
        while written < buf.len() {
            let rc = unsafe {
                libc::write(
                    writer_fd,
                    buf[written..].as_ptr().cast::<libc::c_void>(),
                    buf.len() - written,
                )
            };
            if rc > 0 {
                written += rc as usize;
            } else if rc < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                unsafe {
                    libc::close(writer_fd);
                }
                return;
            } else {
                break;
            }
        }
    }
    unsafe {
        libc::close(writer_fd);
    }
}

fn to_cstring(s: &str) -> Result<CString, String> {
    CString::new(s.as_bytes()).map_err(|_| "Argument contains embedded NUL byte".to_string())
}

fn build_child_environment(overrides: &BTreeMap<String, String>) -> Vec<CString> {
    const STRIP_FROM_PARENT: &[&str] = &[
        "GSK_RENDERER",
        "GTK_A11Y",
        "NOTIFY_SOCKET",
        "GIO_LAUNCHED_DESKTOP_FILE",
        "GIO_LAUNCHED_DESKTOP_FILE_PID",
    ];
    let mut map = BTreeMap::<String, String>::new();
    for (k, v) in std::env::vars() {
        if STRIP_FROM_PARENT.iter().any(|s| k == *s) {
            continue;
        }
        if !k.contains('=') && !k.contains('\0') && !v.contains('\0') {
            map.insert(k, v);
        }
    }

    map.insert("TERM".into(), "xterm-256color".into());
    map.insert("COLORTERM".into(), "truecolor".into());
    map.insert("TERM_PROGRAM".into(), "BANYUX_Terminal".into());
    map.insert(
        "TERM_PROGRAM_VERSION".into(),
        env!("CARGO_PKG_VERSION").into(),
    );
    map.insert("BANYUX_TERMINAL".into(), "1".into());

    for (k, v) in overrides {
        if !k.contains('=') && !k.contains('\0') && !v.contains('\0') {
            map.insert(k.clone(), v.clone());
        }
    }

    map.into_iter()
        .filter_map(|(k, v)| CString::new(format!("{k}={v}")).ok())
        .collect()
}

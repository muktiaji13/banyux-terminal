use std::collections::BTreeMap;
use std::ffi::CStr;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct SpawnSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env_overrides: BTreeMap<String, String>,
    pub cols: u16,
    pub rows: u16,
    pub pixel_width: u16,
    pub pixel_height: u16,
}

impl Default for SpawnSpec {
    fn default() -> Self {
        Self {
            program: resolve_user_shell(None),
            args: Vec::new(),
            cwd: resolve_working_directory(None),
            env_overrides: BTreeMap::new(),
            cols: 80,
            rows: 24,
            pixel_width: 0,
            pixel_height: 0,
        }
    }
}

pub fn is_executable_file(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
}

pub fn resolve_user_shell(configured: Option<&str>) -> String {
    if let Some(cfg) = configured {
        let trimmed = cfg.trim();
        if !trimmed.is_empty() {
            let p = Path::new(trimmed);
            if is_executable_file(p) {
                return trimmed.to_string();
            }
            if let Some(found) = find_in_path(trimmed) {
                return found.to_string_lossy().into_owned();
            }
        }
    }

    if let Ok(env_shell) = std::env::var("SHELL") {
        let trimmed = env_shell.trim();
        if is_executable_file(Path::new(trimmed)) {
            return trimmed.to_string();
        }
    }

    if let Some(pw_shell) = passwd_shell_for_current_uid() {
        if is_executable_file(Path::new(&pw_shell)) {
            return pw_shell;
        }
    }

    for candidate in ["/bin/bash", "/usr/bin/bash", "/bin/zsh", "/bin/sh"] {
        if is_executable_file(Path::new(candidate)) {
            return candidate.to_string();
        }
    }

    "/bin/sh".to_string()
}

pub fn find_in_path(binary_name: &str) -> Option<PathBuf> {
    if binary_name.contains('/') {
        let p = PathBuf::from(binary_name);
        return is_executable_file(&p).then_some(p);
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

pub fn resolve_working_directory(configured: Option<&str>) -> PathBuf {
    if let Some(raw) = configured {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let expanded = expand_tilde(trimmed);
            if expanded.is_dir() {
                return expanded;
            }
        }
    }

    if let Ok(home) = std::env::var("HOME") {
        let p = PathBuf::from(home);
        if p.is_dir() {
            return p;
        }
    }

    if let Ok(cur) = std::env::current_dir() {
        if cur.is_dir() {
            return cur;
        }
    }

    PathBuf::from("/")
}

pub fn expand_tilde(path_str: &str) -> PathBuf {
    if path_str == "~" {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home);
        }
    } else if let Some(rest) = path_str.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(path_str)
}

fn passwd_shell_for_current_uid() -> Option<String> {
    let uid = unsafe { libc::geteuid() };
    let mut pwd = unsafe { std::mem::zeroed::<libc::passwd>() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let mut buf = vec![0u8; 4096];
    let rc = unsafe {
        libc::getpwuid_r(
            uid,
            &mut pwd,
            buf.as_mut_ptr().cast::<libc::c_char>(),
            buf.len(),
            &mut result,
        )
    };
    if rc != 0 || result.is_null() || pwd.pw_shell.is_null() {
        return None;
    }
    let cstr = unsafe { CStr::from_ptr(pwd.pw_shell) };
    cstr.to_str().ok().map(|s| s.trim().to_string())
}

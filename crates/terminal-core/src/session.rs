use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedPaneLayout {
    Leaf {
        working_directory: Option<String>,
        profile_name: Option<String>,
    },
    Split {
        axis: SplitAxis,
        ratio: f64,
        first: Box<SavedPaneLayout>,
        second: Box<SavedPaneLayout>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedTabSession {
    pub title: String,
    pub custom_title: bool,
    pub root: SavedPaneLayout,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SavedSession {
    pub active_tab: usize,
    pub tabs: Vec<SavedTabSession>,
}

impl SavedSession {
    pub fn default_session_path() -> PathBuf {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg)
                    .join("banyux-terminal")
                    .join("session.json");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("banyux-terminal")
                .join("session.json");
        }
        PathBuf::from("session.json")
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Failed to create session dir: {e}"))?;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize session: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        let mut f = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| format!("Failed to write temporary session file: {e}"))?;
        f.write_all(json.as_bytes())
            .map_err(|e| format!("Failed to flush session file: {e}"))?;
        f.sync_all()
            .map_err(|e| format!("Failed to sync session file: {e}"))?;
        fs::rename(&tmp, path).map_err(|e| format!("Failed to commit session file: {e}"))?;
        Ok(())
    }

    pub fn load_from_path(path: &Path) -> Option<Self> {
        let raw = fs::read_to_string(path).ok()?;
        let mut session: Self = serde_json::from_str(&raw).ok()?;
        // Validate working directories so restored layouts never pass bogus paths.
        for tab in &mut session.tabs {
            sanitize_pane_layout(&mut tab.root);
        }
        if session.tabs.is_empty() {
            None
        } else {
            session.active_tab = session.active_tab.min(session.tabs.len() - 1);
            Some(session)
        }
    }
}

fn sanitize_pane_layout(node: &mut SavedPaneLayout) {
    match node {
        SavedPaneLayout::Leaf {
            working_directory, ..
        } => {
            if let Some(dir) = working_directory {
                let p = Path::new(dir);
                if !p.is_absolute() || !p.is_dir() {
                    *working_directory = None;
                }
            }
        }
        SavedPaneLayout::Split {
            ratio,
            first,
            second,
            ..
        } => {
            *ratio = ratio.clamp(0.15, 0.85);
            sanitize_pane_layout(first);
            sanitize_pane_layout(second);
        }
    }
}

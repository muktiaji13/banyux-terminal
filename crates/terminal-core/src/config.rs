use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::keyboard::{KeyChord, KeyCode, Modifiers, ShortcutAction};
use crate::screen::CursorShape;
use crate::scrollback::{DEFAULT_SCROLLBACK_LINES, MAX_SCROLLBACK_LINES};
use crate::theme::{ColorTheme, RgbaColor};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CustomThemeConfig {
    pub foreground: String,
    pub background: String,
    pub cursor: String,
    pub cursor_text: String,
    pub selection_bg: String,
    pub selection_fg: String,
    pub ansi: Vec<String>,
}

impl Default for CustomThemeConfig {
    fn default() -> Self {
        let dark = ColorTheme::banyux_dark();
        Self {
            foreground: dark.foreground.to_hex(),
            background: dark.background.to_hex(),
            cursor: dark.cursor.to_hex(),
            cursor_text: dark.cursor_text.to_hex(),
            selection_bg: dark.selection_bg.to_hex(),
            selection_fg: dark.selection_fg.to_hex(),
            ansi: dark.ansi.iter().map(|c| c.to_hex()).collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TerminalProfile {
    pub name: String,
    pub shell: String,
    pub working_directory: String,
    pub font_family: String,
    pub font_size: f64,
    pub theme: String,
    pub scrollback_lines: usize,
    pub env: BTreeMap<String, String>,
    pub startup_args: Vec<String>,
}

impl Default for TerminalProfile {
    fn default() -> Self {
        Self {
            name: "Default".to_string(),
            shell: String::new(),
            working_directory: String::new(),
            font_family: "Monospace".to_string(),
            font_size: 11.0,
            theme: "BANYUX Dark".to_string(),
            scrollback_lines: DEFAULT_SCROLLBACK_LINES,
            env: BTreeMap::new(),
            startup_args: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TerminalConfig {
    pub font_family: String,
    pub font_size: f64,
    pub line_spacing: f64,
    pub bold_is_bright: bool,

    pub theme: String,
    pub background_opacity: f64,
    pub custom_theme: CustomThemeConfig,

    pub shell: String,
    pub working_directory: String,
    pub env: BTreeMap<String, String>,

    pub scrollback_lines: usize,
    pub cursor_shape: String,
    pub cursor_blink: bool,

    pub window_width: i32,
    pub window_height: i32,
    pub show_toolbar: bool,
    pub show_sidebar: bool,
    pub tab_bar_always_visible: bool,
    pub confirm_close_running_process: bool,
    pub restore_session_layout: bool,
    pub show_system_info: bool,
    pub default_split_orientation: String,
    pub active_profile: String,

    pub copy_on_select: bool,
    pub confirm_multiline_paste: bool,
    pub allow_osc52_clipboard: bool,
    pub scroll_lines_per_notch: usize,

    pub rendering_backend: String,
    pub max_cached_rows: usize,
    pub audible_bell: bool,
    pub visual_bell: bool,
    pub enable_ipc_socket: bool,

    pub shortcuts: BTreeMap<String, String>,
    pub profiles: Vec<TerminalProfile>,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            font_family: "Monospace".to_string(),
            font_size: 11.0,
            line_spacing: 1.05,
            bold_is_bright: true,
            theme: "BANYUX Dark".to_string(),
            background_opacity: 1.0,
            custom_theme: CustomThemeConfig::default(),
            shell: String::new(),
            working_directory: String::new(),
            env: BTreeMap::new(),
            scrollback_lines: DEFAULT_SCROLLBACK_LINES,
            cursor_shape: "block".to_string(),
            cursor_blink: false,
            window_width: 1040,
            window_height: 660,
            show_toolbar: false,
            show_sidebar: false,
            tab_bar_always_visible: true,
            confirm_close_running_process: true,
            restore_session_layout: false,
            show_system_info: true,
            default_split_orientation: "vertical".to_string(),
            active_profile: "Default".to_string(),
            copy_on_select: false,
            confirm_multiline_paste: true,
            allow_osc52_clipboard: false,
            scroll_lines_per_notch: 3,
            rendering_backend: "auto".to_string(),
            max_cached_rows: 256,
            audible_bell: false,
            visual_bell: true,
            enable_ipc_socket: false,
            shortcuts: default_shortcuts_map(),
            profiles: vec![
                TerminalProfile::default(),
                TerminalProfile {
                    name: "BANYUX Cyan Ops".to_string(),
                    theme: "BANYUX Cyan".to_string(),
                    font_size: 10.5,
                    scrollback_lines: 20_000,
                    ..TerminalProfile::default()
                },
                TerminalProfile {
                    name: "Daylight Presentation".to_string(),
                    theme: "BANYUX Light".to_string(),
                    font_size: 12.5,
                    ..TerminalProfile::default()
                },
            ],
        }
    }
}

pub fn default_shortcuts_map() -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert("new_tab".into(), "Ctrl+Shift+T".into());
    map.insert("close_tab".into(), "Ctrl+Shift+W".into());
    map.insert("next_tab".into(), "Ctrl+Tab".into());
    map.insert("prev_tab".into(), "Ctrl+Shift+Tab".into());
    map.insert("copy".into(), "Ctrl+Shift+C".into());
    map.insert("paste".into(), "Ctrl+Shift+V".into());
    map.insert("search".into(), "Ctrl+Shift+F".into());
    map.insert("zoom_in".into(), "Ctrl+Plus".into());
    map.insert("zoom_out".into(), "Ctrl+Minus".into());
    map.insert("zoom_reset".into(), "Ctrl+0".into());
    map.insert("split_vertical".into(), "Ctrl+Shift+Enter".into());
    map.insert("split_horizontal".into(), "Ctrl+Shift+O".into());
    map.insert("close_pane".into(), "Ctrl+Shift+X".into());
    map.insert("focus_next_pane".into(), "Ctrl+Shift+Right".into());
    map.insert("new_window".into(), "Ctrl+Shift+N".into());
    map.insert("command_palette".into(), "Ctrl+Shift+P".into());
    map.insert("open_settings".into(), "Ctrl+Shift+Comma".into());
    map.insert("reload_config".into(), "Ctrl+Shift+R".into());
    map.insert("clear_scrollback".into(), "Ctrl+Shift+K".into());
    map.insert("toggle_sidebar".into(), "Ctrl+Shift+B".into());
    map.insert("toggle_fullscreen".into(), "F11".into());
    map.insert("scroll_page_up".into(), "Shift+PageUp".into());
    map.insert("scroll_page_down".into(), "Shift+PageDown".into());
    map.insert("scroll_to_top".into(), "Shift+Home".into());
    map.insert("scroll_to_bottom".into(), "Shift+End".into());
    map
}

#[derive(Debug, Clone)]
pub struct ConfigLoadReport {
    pub config: TerminalConfig,
    pub warnings: Vec<String>,
}

impl TerminalConfig {
    pub fn default_config_path() -> PathBuf {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg)
                    .join("banyux-terminal")
                    .join("config.toml");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".config")
                .join("banyux-terminal")
                .join("config.toml");
        }
        PathBuf::from("config.toml")
    }

    pub fn load_default() -> ConfigLoadReport {
        let path = Self::default_config_path();
        if !path.exists() {
            return ConfigLoadReport {
                config: Self::default(),
                warnings: Vec::new(),
            };
        }
        Self::load_from_path(&path)
    }

    pub fn load_from_path(path: &Path) -> ConfigLoadReport {
        match fs::read_to_string(path) {
            Ok(raw) => Self::load_from_str(&raw),
            Err(err) => ConfigLoadReport {
                config: Self::default(),
                warnings: vec![format!(
                    "Failed to read config {}: {err}; using defaults",
                    path.display()
                )],
            },
        }
    }

    pub fn load_from_str(raw: &str) -> ConfigLoadReport {
        let mut warnings = Vec::new();
        let mut cfg = match toml::from_str::<TerminalConfig>(raw) {
            Ok(parsed) => parsed,
            Err(primary_err) => {
                warnings.push(format!(
                    "TOML parse error ({primary_err}); recovering valid keys and falling back to safe defaults"
                ));
                recover_partial_toml(raw, &mut warnings)
            }
        };
        cfg.validate_and_clamp(&mut warnings);
        ConfigLoadReport {
            config: cfg,
            warnings,
        }
    }

    pub fn validate_and_clamp(&mut self, warnings: &mut Vec<String>) {
        if self.font_family.trim().is_empty() {
            warnings.push("Empty font_family replaced with Monospace".into());
            self.font_family = "Monospace".into();
        }
        if !(6.0..=36.0).contains(&self.font_size) || !self.font_size.is_finite() {
            warnings.push(format!(
                "Invalid font_size ({}) clamped to [6.0, 36.0]",
                self.font_size
            ));
            self.font_size = if self.font_size.is_finite() {
                self.font_size.clamp(6.0, 36.0)
            } else {
                11.0
            };
        }
        if !(0.9..=1.8).contains(&self.line_spacing) || !self.line_spacing.is_finite() {
            warnings.push(format!(
                "Invalid line_spacing ({}) reset to 1.05",
                self.line_spacing
            ));
            self.line_spacing = 1.05;
        }
        if !(0.4..=1.0).contains(&self.background_opacity) || !self.background_opacity.is_finite() {
            warnings.push(format!(
                "Invalid background_opacity ({}) clamped to [0.4, 1.0]",
                self.background_opacity
            ));
            self.background_opacity = 1.0;
        }
        if self.scrollback_lines > MAX_SCROLLBACK_LINES {
            warnings.push(format!(
                "scrollback_lines ({}) capped at {MAX_SCROLLBACK_LINES}",
                self.scrollback_lines
            ));
            self.scrollback_lines = MAX_SCROLLBACK_LINES;
        }
        if !(480..=7680).contains(&self.window_width) {
            self.window_width = self.window_width.clamp(480, 7680);
        }
        if !(320..=4320).contains(&self.window_height) {
            self.window_height = self.window_height.clamp(320, 4320);
        }
        if !(1..=20).contains(&self.scroll_lines_per_notch) {
            self.scroll_lines_per_notch = 3;
        }
        if !(32..=2048).contains(&self.max_cached_rows) {
            self.max_cached_rows = self.max_cached_rows.clamp(32, 2048);
        }
        if !matches!(
            self.rendering_backend.to_ascii_lowercase().as_str(),
            "auto" | "gpu" | "cpu"
        ) {
            warnings.push(format!(
                "Unknown rendering_backend `{}`; falling back to `auto`",
                self.rendering_backend
            ));
            self.rendering_backend = "auto".into();
        }
        if !matches!(
            self.cursor_shape.to_ascii_lowercase().as_str(),
            "block" | "beam" | "underline"
        ) {
            warnings.push(format!(
                "Unknown cursor_shape `{}`; falling back to `block`",
                self.cursor_shape
            ));
            self.cursor_shape = "block".into();
        }

        sanitize_env_map(&mut self.env, warnings);
        for profile in &mut self.profiles {
            if !(6.0..=36.0).contains(&profile.font_size) || !profile.font_size.is_finite() {
                profile.font_size = 11.0;
            }
            profile.scrollback_lines = profile.scrollback_lines.min(MAX_SCROLLBACK_LINES);
            sanitize_env_map(&mut profile.env, warnings);
        }
        if self.profiles.is_empty() {
            self.profiles.push(TerminalProfile::default());
        }

        // Fill in any missing default shortcuts without overwriting user bindings.
        for (k, v) in default_shortcuts_map() {
            self.shortcuts.entry(k).or_insert(v);
        }
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        let serialized = toml::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize TOML config: {e}"))?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create config directory: {e}"))?;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
        let tmp_path = path.with_extension("toml.tmp");
        let mut file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp_path)
            .map_err(|e| format!("Failed to write temporary config: {e}"))?;
        file.write_all(serialized.as_bytes())
            .map_err(|e| format!("Failed to flush config bytes: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("Failed to sync config file: {e}"))?;
        fs::rename(&tmp_path, path)
            .map_err(|e| format!("Failed to atomically replace config: {e}"))?;
        Ok(())
    }

    pub fn resolved_cursor_shape(&self) -> CursorShape {
        match self.cursor_shape.to_ascii_lowercase().as_str() {
            "beam" => CursorShape::Beam,
            "underline" => CursorShape::Underline,
            _ => CursorShape::Block,
        }
    }

    pub fn resolved_theme(&self) -> ColorTheme {
        self.resolve_theme_by_name(&self.theme)
    }

    pub fn resolve_theme_by_name(&self, name: &str) -> ColorTheme {
        if name.trim().eq_ignore_ascii_case("custom") {
            let mut base = ColorTheme::banyux_dark();
            base.name = "Custom".to_string();
            if let Some(c) = RgbaColor::parse_hex(&self.custom_theme.foreground) {
                base.foreground = c;
            }
            if let Some(c) = RgbaColor::parse_hex(&self.custom_theme.background) {
                base.background = c;
            }
            if let Some(c) = RgbaColor::parse_hex(&self.custom_theme.cursor) {
                base.cursor = c;
            }
            if let Some(c) = RgbaColor::parse_hex(&self.custom_theme.cursor_text) {
                base.cursor_text = c;
            }
            if let Some(c) = RgbaColor::parse_hex(&self.custom_theme.selection_bg) {
                base.selection_bg = c;
            }
            if let Some(c) = RgbaColor::parse_hex(&self.custom_theme.selection_fg) {
                base.selection_fg = c;
            }
            for (i, hex) in self.custom_theme.ansi.iter().take(16).enumerate() {
                if let Some(c) = RgbaColor::parse_hex(hex) {
                    base.ansi[i] = c;
                }
            }
            return base;
        }
        ColorTheme::by_name(name).unwrap_or_else(ColorTheme::banyux_dark)
    }

    pub fn profile_by_name(&self, name: &str) -> Option<&TerminalProfile> {
        self.profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name.trim()))
    }

    pub fn resolve_shortcut(&self, key: KeyCode, mods: Modifiers) -> Option<ShortcutAction> {
        for &action in ShortcutAction::all() {
            let action_key = shortcut_action_key(action);
            if let Some(spec) = self.shortcuts.get(action_key) {
                let normalized = if spec.eq_ignore_ascii_case("Ctrl+Shift+Comma") {
                    "Ctrl+Shift+,"
                } else {
                    spec.as_str()
                };
                if let Some(chord) = KeyChord::parse(normalized) {
                    if chord.matches(key, mods) {
                        return Some(action);
                    }
                }
            }
        }
        None
    }
}

pub fn shortcut_action_key(action: ShortcutAction) -> &'static str {
    match action {
        ShortcutAction::NewTab => "new_tab",
        ShortcutAction::CloseTab => "close_tab",
        ShortcutAction::NextTab => "next_tab",
        ShortcutAction::PrevTab => "prev_tab",
        ShortcutAction::Copy => "copy",
        ShortcutAction::Paste => "paste",
        ShortcutAction::Search => "search",
        ShortcutAction::ZoomIn => "zoom_in",
        ShortcutAction::ZoomOut => "zoom_out",
        ShortcutAction::ZoomReset => "zoom_reset",
        ShortcutAction::SplitVertical => "split_vertical",
        ShortcutAction::SplitHorizontal => "split_horizontal",
        ShortcutAction::ClosePane => "close_pane",
        ShortcutAction::FocusNextPane => "focus_next_pane",
        ShortcutAction::NewWindow => "new_window",
        ShortcutAction::CommandPalette => "command_palette",
        ShortcutAction::OpenSettings => "open_settings",
        ShortcutAction::ReloadConfig => "reload_config",
        ShortcutAction::ClearScrollback => "clear_scrollback",
        ShortcutAction::ToggleSidebar => "toggle_sidebar",
        ShortcutAction::ToggleFullscreen => "toggle_fullscreen",
        ShortcutAction::ScrollPageUp => "scroll_page_up",
        ShortcutAction::ScrollPageDown => "scroll_page_down",
        ShortcutAction::ScrollToTop => "scroll_to_top",
        ShortcutAction::ScrollToBottom => "scroll_to_bottom",
    }
}

fn sanitize_env_map(env: &mut BTreeMap<String, String>, warnings: &mut Vec<String>) {
    const BLOCKED_VARS: &[&str] = &[
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
        "LD_AUDIT",
        "BASH_ENV",
        "ENV",
    ];
    let bad_keys: Vec<String> = env
        .keys()
        .filter(|k| {
            let trimmed = k.trim();
            trimmed.is_empty()
                || trimmed.contains('=')
                || trimmed.contains('\0')
                || BLOCKED_VARS
                    .iter()
                    .any(|blocked| trimmed.eq_ignore_ascii_case(blocked))
        })
        .cloned()
        .collect();
    for k in bad_keys {
        warnings.push(format!(
            "Blocked unsafe or malformed environment variable `{k}`"
        ));
        env.remove(&k);
    }
    for val in env.values_mut() {
        if val.contains('\0') {
            *val = val.replace('\0', "");
        }
    }
}

fn recover_partial_toml(raw: &str, warnings: &mut Vec<String>) -> TerminalConfig {
    let mut valid_lines = String::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let candidate = format!("{valid_lines}\n{line}");
        if toml::from_str::<toml::Value>(&candidate).is_ok() {
            valid_lines.push('\n');
            valid_lines.push_str(line);
        } else {
            warnings.push(format!("Skipped invalid config line: `{trimmed}`"));
        }
    }
    toml::from_str::<TerminalConfig>(&valid_lines).unwrap_or_default()
}

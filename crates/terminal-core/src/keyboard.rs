use bitflags::bitflags;
use serde::{Deserialize, Serialize};

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct Modifiers: u8 {
        const SHIFT = 1 << 0;
        const ALT   = 1 << 1;
        const CTRL  = 1 << 2;
        const SUPER = 1 << 3;
    }
}

impl Modifiers {
    pub fn xterm_param(self) -> u8 {
        let mut bits = 0u8;
        if self.contains(Self::SHIFT) {
            bits |= 1;
        }
        if self.contains(Self::ALT) {
            bits |= 2;
        }
        if self.contains(Self::CTRL) {
            bits |= 4;
        }
        1 + bits
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyCode {
    Char(char),
    Enter,
    Tab,
    BackTab,
    Backspace,
    Escape,
    Up,
    Down,
    Right,
    Left,
    Home,
    End,
    Insert,
    Delete,
    PageUp,
    PageDown,
    F(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutAction {
    NewTab,
    CloseTab,
    NextTab,
    PrevTab,
    Copy,
    Paste,
    Search,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    SplitVertical,
    SplitHorizontal,
    ClosePane,
    FocusNextPane,
    NewWindow,
    CommandPalette,
    OpenSettings,
    ReloadConfig,
    ClearScrollback,
    ToggleSidebar,
    ToggleFullscreen,
    ScrollPageUp,
    ScrollPageDown,
    ScrollToTop,
    ScrollToBottom,
}

impl ShortcutAction {
    pub fn all() -> &'static [ShortcutAction] {
        &[
            Self::NewTab,
            Self::CloseTab,
            Self::NextTab,
            Self::PrevTab,
            Self::SplitVertical,
            Self::SplitHorizontal,
            Self::ClosePane,
            Self::FocusNextPane,
            Self::Copy,
            Self::Paste,
            Self::Search,
            Self::CommandPalette,
            Self::ZoomIn,
            Self::ZoomOut,
            Self::ZoomReset,
            Self::OpenSettings,
            Self::ReloadConfig,
            Self::ClearScrollback,
            Self::ToggleSidebar,
            Self::ToggleFullscreen,
            Self::NewWindow,
            Self::ScrollPageUp,
            Self::ScrollPageDown,
            Self::ScrollToTop,
            Self::ScrollToBottom,
        ]
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::NewTab => "New Tab",
            Self::CloseTab => "Close Active Tab",
            Self::NextTab => "Switch to Next Tab",
            Self::PrevTab => "Switch to Previous Tab",
            Self::Copy => "Copy Selection",
            Self::Paste => "Paste from Clipboard",
            Self::Search => "Search Scrollback",
            Self::ZoomIn => "Increase Font Size",
            Self::ZoomOut => "Decrease Font Size",
            Self::ZoomReset => "Reset Font Size",
            Self::SplitVertical => "Split Terminal Vertically (Left / Right)",
            Self::SplitHorizontal => "Split Terminal Horizontally (Top / Bottom)",
            Self::ClosePane => "Close Active Split Pane",
            Self::FocusNextPane => "Focus Next Split Pane",
            Self::NewWindow => "New Terminal Window",
            Self::CommandPalette => "Open Command Palette",
            Self::OpenSettings => "Open Terminal Settings",
            Self::ReloadConfig => "Reload Configuration (config.toml)",
            Self::ClearScrollback => "Clear Scrollback Buffer",
            Self::ToggleSidebar => "Toggle Profiles & Sessions Sidebar",
            Self::ToggleFullscreen => "Toggle Fullscreen",
            Self::ScrollPageUp => "Scroll Viewport Page Up",
            Self::ScrollPageDown => "Scroll Viewport Page Down",
            Self::ScrollToTop => "Scroll Viewport to Top",
            Self::ScrollToBottom => "Scroll Viewport to Bottom",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyChord {
    pub mods: Modifiers,
    pub key: KeyCode,
}

impl KeyChord {
    pub fn parse(spec: &str) -> Option<Self> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return None;
        }
        let parts: Vec<&str> = trimmed.split('+').map(str::trim).collect();
        if parts.is_empty() {
            return None;
        }
        let mut mods = Modifiers::empty();
        for &mod_part in &parts[..parts.len() - 1] {
            match mod_part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => mods.insert(Modifiers::CTRL),
                "shift" => mods.insert(Modifiers::SHIFT),
                "alt" | "meta" => mods.insert(Modifiers::ALT),
                "super" | "win" | "logo" => mods.insert(Modifiers::SUPER),
                _ => return None,
            }
        }
        let key_str = parts[parts.len() - 1];
        let key = match key_str.to_ascii_lowercase().as_str() {
            "enter" | "return" => KeyCode::Enter,
            "tab" => KeyCode::Tab,
            "space" => KeyCode::Char(' '),
            "plus" | "equal" | "=" | "+" => KeyCode::Char('+'),
            "minus" | "underscore" | "-" => KeyCode::Char('-'),
            "0" => KeyCode::Char('0'),
            "escape" | "esc" => KeyCode::Escape,
            "backspace" => KeyCode::Backspace,
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "insert" => KeyCode::Insert,
            "delete" | "del" => KeyCode::Delete,
            "pageup" | "page_up" | "prior" => KeyCode::PageUp,
            "pagedown" | "page_down" | "next" => KeyCode::PageDown,
            s if s.starts_with('f') && s.len() >= 2 => {
                let n = s[1..].parse::<u8>().ok()?;
                if (1..=12).contains(&n) {
                    KeyCode::F(n)
                } else {
                    return None;
                }
            }
            s if s.chars().count() == 1 => {
                let ch = s.chars().next()?.to_ascii_lowercase();
                KeyCode::Char(ch)
            }
            _ => return None,
        };
        Some(Self { mods, key })
    }

    pub fn matches(&self, key: KeyCode, mods: Modifiers) -> bool {
        let normalized_key = match key {
            KeyCode::Char(c) => {
                let lower = c.to_ascii_lowercase();
                if lower == '=' && self.key == KeyCode::Char('+') {
                    KeyCode::Char('+')
                } else if lower == '_' && self.key == KeyCode::Char('-') {
                    KeyCode::Char('-')
                } else {
                    KeyCode::Char(lower)
                }
            }
            KeyCode::BackTab if self.key == KeyCode::Tab => KeyCode::Tab,
            other => other,
        };

        if normalized_key != self.key {
            return false;
        }

        // Ctrl+Plus often arrives as Ctrl+Shift+='+' on US keyboards; allow optional Shift on '+' and '-'.
        if matches!(self.key, KeyCode::Char('+') | KeyCode::Char('-'))
            && self.mods == Modifiers::CTRL
            && (mods == Modifiers::CTRL || mods == (Modifiers::CTRL | Modifiers::SHIFT))
        {
            return true;
        }

        mods == self.mods
    }
}

pub fn encode_key_to_vt(key: KeyCode, mods: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    if mods.contains(Modifiers::SUPER) {
        return None;
    }

    match key {
        KeyCode::Enter => {
            if mods.contains(Modifiers::ALT) {
                Some(b"\x1b\r".to_vec())
            } else {
                Some(b"\r".to_vec())
            }
        }
        KeyCode::Tab => {
            if mods.contains(Modifiers::SHIFT) {
                Some(b"\x1b[Z".to_vec())
            } else if mods.contains(Modifiers::ALT) {
                Some(b"\x1b\t".to_vec())
            } else {
                Some(b"\t".to_vec())
            }
        }
        KeyCode::BackTab => Some(b"\x1b[Z".to_vec()),
        KeyCode::Backspace => {
            let byte = if mods.contains(Modifiers::CTRL) {
                0x08u8
            } else {
                0x7Fu8
            };
            if mods.contains(Modifiers::ALT) {
                Some(vec![0x1B, byte])
            } else {
                Some(vec![byte])
            }
        }
        KeyCode::Escape => {
            if mods.contains(Modifiers::ALT) {
                Some(b"\x1b\x1b".to_vec())
            } else {
                Some(b"\x1b".to_vec())
            }
        }
        KeyCode::Up | KeyCode::Down | KeyCode::Right | KeyCode::Left => {
            let letter = match key {
                KeyCode::Up => b'A',
                KeyCode::Down => b'B',
                KeyCode::Right => b'C',
                KeyCode::Left => b'D',
                _ => unreachable!(),
            };
            let param = mods.xterm_param();
            if param > 1 {
                Some(format!("\x1b[1;{}{}", param, letter as char).into_bytes())
            } else if app_cursor {
                Some(vec![0x1B, b'O', letter])
            } else {
                Some(vec![0x1B, b'[', letter])
            }
        }
        KeyCode::Home | KeyCode::End => {
            let letter = if key == KeyCode::Home { b'H' } else { b'F' };
            let param = mods.xterm_param();
            if param > 1 {
                Some(format!("\x1b[1;{}{}", param, letter as char).into_bytes())
            } else if app_cursor {
                Some(vec![0x1B, b'O', letter])
            } else {
                Some(vec![0x1B, b'[', letter])
            }
        }
        KeyCode::Insert | KeyCode::Delete | KeyCode::PageUp | KeyCode::PageDown => {
            let code = match key {
                KeyCode::Insert => 2,
                KeyCode::Delete => 3,
                KeyCode::PageUp => 5,
                KeyCode::PageDown => 6,
                _ => unreachable!(),
            };
            let param = mods.xterm_param();
            if param > 1 {
                Some(format!("\x1b[{code};{param}~").into_bytes())
            } else {
                Some(format!("\x1b[{code}~").into_bytes())
            }
        }
        KeyCode::F(n) => {
            let param = mods.xterm_param();
            match n {
                1..=4 => {
                    let letter = (b'P' + (n - 1)) as char;
                    if param > 1 {
                        Some(format!("\x1b[1;{param}{letter}").into_bytes())
                    } else {
                        Some(format!("\x1bO{letter}").into_bytes())
                    }
                }
                5..=12 => {
                    let num = match n {
                        5 => 15,
                        6 => 17,
                        7 => 18,
                        8 => 19,
                        9 => 20,
                        10 => 21,
                        11 => 23,
                        12 => 24,
                        _ => return None,
                    };
                    if param > 1 {
                        Some(format!("\x1b[{num};{param}~").into_bytes())
                    } else {
                        Some(format!("\x1b[{num}~").into_bytes())
                    }
                }
                _ => None,
            }
        }
        KeyCode::Char(ch) => {
            let mut out = Vec::with_capacity(6);
            if mods.contains(Modifiers::ALT) {
                out.push(0x1B);
            }
            if mods.contains(Modifiers::CTRL) {
                let lower = ch.to_ascii_lowercase();
                let ctrl_byte = match lower {
                    'a'..='z' => Some((lower as u8) - b'a' + 1),
                    ' ' | '@' | '2' => Some(0x00),
                    '[' | '3' => Some(0x1B),
                    '\\' | '4' => Some(0x1C),
                    ']' | '5' => Some(0x1D),
                    '^' | '6' => Some(0x1E),
                    '_' | '/' | '7' => Some(0x1F),
                    '?' | '8' => Some(0x7F),
                    _ => None,
                }?;
                out.push(ctrl_byte);
                Some(out)
            } else {
                let mut buf = [0u8; 4];
                out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                Some(out)
            }
        }
    }
}

pub fn encode_paste_bytes(text: &str, bracketed_paste: bool) -> Vec<u8> {
    // Normalize CRLF/LF -> CR and repeatedly remove bracketed-paste escape markers
    // plus any remaining ESC, C1, DEL, or unexpected C0 control characters.
    let mut sanitized = text.replace("\r\n", "\r").replace('\n', "\r");
    loop {
        let next = sanitized
            .replace("\x1b[201~", "")
            .replace("\x1b[200~", "")
            .replace("\u{009b}201~", "")
            .replace("\u{009b}200~", "");
        if next.len() == sanitized.len() {
            break;
        }
        sanitized = next;
    }

    let cleaned: String = sanitized
        .chars()
        .filter(|&c| {
            c == '\r'
                || c == '\t'
                || (c != '\x7f' && (c as u32) >= 0x20 && !('\u{0080}'..='\u{009f}').contains(&c))
        })
        .collect();

    if bracketed_paste {
        let mut out = Vec::with_capacity(cleaned.len() + 12);
        out.extend_from_slice(b"\x1b[200~");
        out.extend_from_slice(cleaned.as_bytes());
        out.extend_from_slice(b"\x1b[201~");
        out
    } else {
        cleaned.into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasteSafetyReport {
    pub is_suspicious: bool,
    pub line_count: usize,
    pub reasons: Vec<String>,
}

pub fn analyze_paste_safety(text: &str) -> PasteSafetyReport {
    let trimmed = text.trim_end_matches(['\r', '\n']);
    let has_newline = text.contains('\n') || text.contains('\r');
    let line_count = trimmed.lines().count().max(usize::from(!text.is_empty()));
    let mut reasons = Vec::new();

    if has_newline {
        reasons.push(format!(
            "Contains {line_count} line(s) with newline characters that may execute immediately in the shell"
        ));
    }
    let lower = text.to_ascii_lowercase();
    for marker in [
        "sudo ", "rm -rf", "curl ", "wget ", "| sh", "| bash", "chmod +x", "dd if=", "mkfs",
    ] {
        if lower.contains(marker) {
            reasons.push(format!(
                "Contains potentially high-impact command pattern `{}`",
                marker.trim()
            ));
            break;
        }
    }
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        reasons.push("Contains hidden control / escape characters".to_string());
    }

    PasteSafetyReport {
        is_suspicious: has_newline || !reasons.is_empty(),
        line_count,
        reasons,
    }
}

use serde::{Deserialize, Serialize};

use crate::cell::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl RgbaColor {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn parse_hex(s: &str) -> Option<Self> {
        let trimmed = s.trim().strip_prefix('#').unwrap_or(s.trim());
        match trimmed.len() {
            6 => {
                let r = u8::from_str_radix(&trimmed[0..2], 16).ok()?;
                let g = u8::from_str_radix(&trimmed[2..4], 16).ok()?;
                let b = u8::from_str_radix(&trimmed[4..6], 16).ok()?;
                Some(Self::rgb(r, g, b))
            }
            8 => {
                let r = u8::from_str_radix(&trimmed[0..2], 16).ok()?;
                let g = u8::from_str_radix(&trimmed[2..4], 16).ok()?;
                let b = u8::from_str_radix(&trimmed[4..6], 16).ok()?;
                let a = u8::from_str_radix(&trimmed[6..8], 16).ok()?;
                Some(Self::rgba(r, g, b, a))
            }
            _ => None,
        }
    }

    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
        }
    }

    pub fn to_f32_rgba(self) -> (f32, f32, f32, f32) {
        (
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            self.a as f32 / 255.0,
        )
    }

    pub fn dimmed(self) -> Self {
        Self {
            r: ((self.r as u16 * 165) / 255) as u8,
            g: ((self.g as u16 * 165) / 255) as u8,
            b: ((self.b as u16 * 165) / 255) as u8,
            a: self.a,
        }
    }

    pub fn with_alpha(self, alpha: f32) -> Self {
        let clamped = alpha.clamp(0.1, 1.0);
        Self {
            a: (clamped * 255.0).round() as u8,
            ..self
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorTheme {
    pub name: String,
    pub foreground: RgbaColor,
    pub background: RgbaColor,
    pub cursor: RgbaColor,
    pub cursor_text: RgbaColor,
    pub selection_bg: RgbaColor,
    pub selection_fg: RgbaColor,
    pub ansi: [RgbaColor; 16],
}

impl Default for ColorTheme {
    fn default() -> Self {
        Self::banyux_dark()
    }
}

impl ColorTheme {
    pub fn built_in_names() -> &'static [&'static str] {
        &[
            "BANYUX Dark",
            "BANYUX Graphite",
            "BANYUX Blue",
            "BANYUX Cyan",
            "BANYUX Light",
        ]
    }

    pub fn by_name(name: &str) -> Option<Self> {
        let normalized = name.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "banyux dark" | "banyux-dark" | "dark" => Some(Self::banyux_dark()),
            "banyux graphite" | "banyux-graphite" | "graphite" => Some(Self::banyux_graphite()),
            "banyux blue" | "banyux-blue" | "blue" => Some(Self::banyux_blue()),
            "banyux cyan" | "banyux-cyan" | "cyan" => Some(Self::banyux_cyan()),
            "banyux light" | "banyux-light" | "light" => Some(Self::banyux_light()),
            _ => None,
        }
    }

    pub fn banyux_dark() -> Self {
        Self {
            name: "BANYUX Dark".to_string(),
            foreground: RgbaColor::rgb(0xE2, 0xE8, 0xF0),
            background: RgbaColor::rgb(0x0B, 0x0F, 0x17),
            cursor: RgbaColor::rgb(0x38, 0xBD, 0xF8),
            cursor_text: RgbaColor::rgb(0x0B, 0x0F, 0x17),
            selection_bg: RgbaColor::rgba(0x25, 0x63, 0xEB, 0x88),
            selection_fg: RgbaColor::rgb(0xF8, 0xFA, 0xFC),
            ansi: [
                RgbaColor::rgb(0x1E, 0x29, 0x3B), // 0 black
                RgbaColor::rgb(0xEF, 0x44, 0x44), // 1 red
                RgbaColor::rgb(0x10, 0xB9, 0x81), // 2 green
                RgbaColor::rgb(0xF5, 0x9E, 0x0B), // 3 yellow
                RgbaColor::rgb(0x3B, 0x82, 0xF6), // 4 blue
                RgbaColor::rgb(0xA8, 0x55, 0xF7), // 5 magenta
                RgbaColor::rgb(0x06, 0xB6, 0xD4), // 6 cyan
                RgbaColor::rgb(0xCB, 0xD5, 0xE1), // 7 white
                RgbaColor::rgb(0x47, 0x55, 0x69), // 8 bright black
                RgbaColor::rgb(0xF8, 0x71, 0x71), // 9 bright red
                RgbaColor::rgb(0x34, 0xD3, 0x99), // 10 bright green
                RgbaColor::rgb(0xFB, 0xBF, 0x24), // 11 bright yellow
                RgbaColor::rgb(0x60, 0xA5, 0xFA), // 12 bright blue
                RgbaColor::rgb(0xC0, 0x84, 0xFC), // 13 bright magenta
                RgbaColor::rgb(0x22, 0xD3, 0xEE), // 14 bright cyan
                RgbaColor::rgb(0xF8, 0xFA, 0xFC), // 15 bright white
            ],
        }
    }

    pub fn banyux_graphite() -> Self {
        let mut base = Self::banyux_dark();
        base.name = "BANYUX Graphite".to_string();
        base.background = RgbaColor::rgb(0x13, 0x16, 0x1D);
        base.foreground = RgbaColor::rgb(0xE5, 0xE9, 0xF0);
        base.cursor = RgbaColor::rgb(0x60, 0xA5, 0xFA);
        base.cursor_text = RgbaColor::rgb(0x13, 0x16, 0x1D);
        base.selection_bg = RgbaColor::rgba(0x3B, 0x82, 0xF6, 0x78);
        base
    }

    pub fn banyux_blue() -> Self {
        let mut base = Self::banyux_dark();
        base.name = "BANYUX Blue".to_string();
        base.background = RgbaColor::rgb(0x08, 0x11, 0x20);
        base.foreground = RgbaColor::rgb(0xE0, 0xEE, 0xFF);
        base.cursor = RgbaColor::rgb(0x3B, 0x82, 0xF6);
        base.cursor_text = RgbaColor::rgb(0xF8, 0xFA, 0xFC);
        base.selection_bg = RgbaColor::rgba(0x1D, 0x4E, 0xD8, 0x96);
        base
    }

    pub fn banyux_cyan() -> Self {
        let mut base = Self::banyux_dark();
        base.name = "BANYUX Cyan".to_string();
        base.background = RgbaColor::rgb(0x07, 0x13, 0x18);
        base.foreground = RgbaColor::rgb(0xE0, 0xF7, 0xFA);
        base.cursor = RgbaColor::rgb(0x06, 0xB6, 0xD4);
        base.cursor_text = RgbaColor::rgb(0x07, 0x13, 0x18);
        base.selection_bg = RgbaColor::rgba(0x08, 0x91, 0xB2, 0x8A);
        base
    }

    pub fn banyux_light() -> Self {
        Self {
            name: "BANYUX Light".to_string(),
            foreground: RgbaColor::rgb(0x0F, 0x17, 0x2A),
            background: RgbaColor::rgb(0xF8, 0xFA, 0xFC),
            cursor: RgbaColor::rgb(0x1D, 0x4E, 0xD8),
            cursor_text: RgbaColor::rgb(0xF8, 0xFA, 0xFC),
            selection_bg: RgbaColor::rgba(0x25, 0x63, 0xEB, 0x44),
            selection_fg: RgbaColor::rgb(0x0F, 0x17, 0x2A),
            ansi: [
                RgbaColor::rgb(0x1E, 0x29, 0x3B),
                RgbaColor::rgb(0xDC, 0x26, 0x26),
                RgbaColor::rgb(0x05, 0x96, 0x69),
                RgbaColor::rgb(0xB4, 0x53, 0x09),
                RgbaColor::rgb(0x1D, 0x4E, 0xD8),
                RgbaColor::rgb(0x7E, 0x22, 0xCE),
                RgbaColor::rgb(0x0E, 0x74, 0x90),
                RgbaColor::rgb(0x47, 0x55, 0x69),
                RgbaColor::rgb(0x64, 0x74, 0x8B),
                RgbaColor::rgb(0xEF, 0x44, 0x44),
                RgbaColor::rgb(0x10, 0xB9, 0x81),
                RgbaColor::rgb(0xD9, 0x77, 0x06),
                RgbaColor::rgb(0x25, 0x63, 0xEB),
                RgbaColor::rgb(0x93, 0x33, 0xEA),
                RgbaColor::rgb(0x08, 0x91, 0xB2),
                RgbaColor::rgb(0x0F, 0x17, 0x2A),
            ],
        }
    }

    pub fn resolve(&self, color: Color, bold_bright: bool, is_fg: bool) -> RgbaColor {
        match color {
            Color::DefaultFg => self.foreground,
            Color::DefaultBg => self.background,
            Color::Indexed(idx) => {
                if idx < 8 && bold_bright && is_fg {
                    self.ansi[(idx + 8) as usize]
                } else if idx < 16 {
                    self.ansi[idx as usize]
                } else {
                    xterm_256_color(idx)
                }
            }
            Color::Rgb(r, g, b) => RgbaColor::rgb(r, g, b),
        }
    }
}

pub fn xterm_256_color(idx: u8) -> RgbaColor {
    const CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    if (16..=231).contains(&idx) {
        let offset = idx - 16;
        let r = CUBE_LEVELS[(offset / 36) as usize];
        let g = CUBE_LEVELS[((offset / 6) % 6) as usize];
        let b = CUBE_LEVELS[(offset % 6) as usize];
        RgbaColor::rgb(r, g, b)
    } else {
        let step = idx.saturating_sub(232);
        let gray = 8u8.saturating_add(step.saturating_mul(10));
        RgbaColor::rgb(gray, gray, gray)
    }
}

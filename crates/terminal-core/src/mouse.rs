use crate::keyboard::Modifiers;
use crate::screen::MouseTrackingMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEventKind {
    Press(MouseButton),
    Release(MouseButton),
    Motion(MouseButton),
}

pub fn encode_mouse_event(
    kind: MouseEventKind,
    col_0based: usize,
    row_0based: usize,
    mods: Modifiers,
    tracking: MouseTrackingMode,
    sgr_mode: bool,
) -> Option<Vec<u8>> {
    if tracking == MouseTrackingMode::Off {
        return None;
    }

    match kind {
        MouseEventKind::Release(_) if tracking == MouseTrackingMode::X10 => return None,
        MouseEventKind::Motion(btn) => match tracking {
            MouseTrackingMode::Off | MouseTrackingMode::X10 | MouseTrackingMode::Button => {
                return None;
            }
            MouseTrackingMode::ButtonMotion if btn == MouseButton::None => return None,
            MouseTrackingMode::ButtonMotion | MouseTrackingMode::AnyMotion => {}
        },
        MouseEventKind::Press(_) | MouseEventKind::Release(_) => {}
    }

    let mut code: u8 = match kind {
        MouseEventKind::Press(btn) | MouseEventKind::Release(btn) | MouseEventKind::Motion(btn) => {
            match btn {
                MouseButton::Left => 0,
                MouseButton::Middle => 1,
                MouseButton::Right => 2,
                MouseButton::None => 3,
                MouseButton::WheelUp => 64,
                MouseButton::WheelDown => 65,
            }
        }
    };

    if matches!(kind, MouseEventKind::Motion(_)) {
        code += 32;
    }
    if mods.contains(Modifiers::SHIFT) {
        code += 4;
    }
    if mods.contains(Modifiers::ALT) {
        code += 8;
    }
    if mods.contains(Modifiers::CTRL) {
        code += 16;
    }

    let cx = col_0based.saturating_add(1);
    let cy = row_0based.saturating_add(1);

    if sgr_mode {
        if matches!(
            kind,
            MouseEventKind::Release(MouseButton::WheelUp | MouseButton::WheelDown)
        ) {
            return None;
        }
        let suffix = match kind {
            MouseEventKind::Release(_) => 'm',
            MouseEventKind::Press(_) | MouseEventKind::Motion(_) => 'M',
        };
        Some(format!("\x1b[<{code};{cx};{cy}{suffix}").into_bytes())
    } else {
        if cx > 223 || cy > 223 {
            return None;
        }
        let encoded_btn = match kind {
            MouseEventKind::Release(MouseButton::WheelUp | MouseButton::WheelDown) => return None,
            MouseEventKind::Release(_) => (code & 0b1111_1100) | 3,
            _ => code,
        };
        Some(vec![
            0x1B,
            b'[',
            b'M',
            32u8.saturating_add(encoded_btn),
            32u8.saturating_add(cx as u8),
            32u8.saturating_add(cy as u8),
        ])
    }
}

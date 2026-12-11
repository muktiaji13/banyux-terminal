use std::rc::Rc;

use gtk4::gdk;
use gtk4::gio;
use gtk4::glib::Propagation;
use gtk4::prelude::*;

use terminal_core::keyboard::{analyze_paste_safety, PasteSafetyReport};

pub fn copy_text_to_clipboard(text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(display) = gdk::Display::default() {
        display.clipboard().set_text(text);
    }
}

pub fn copy_text_to_primary_selection(text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(display) = gdk::Display::default() {
        display.primary_clipboard().set_text(text);
    }
}

pub fn request_clipboard_paste<F>(
    parent: Option<&gtk4::Window>,
    confirm_multiline: bool,
    on_confirmed_paste: F,
) where
    F: Fn(String) + 'static,
{
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let parent_opt = parent.cloned();
    let cb = Rc::new(on_confirmed_paste);

    display
        .clipboard()
        .read_text_async(gio::Cancellable::NONE, move |res| {
            let Ok(Some(gstr)) = res else {
                return;
            };
            let text = gstr.to_string();
            if text.is_empty() {
                return;
            }
            let report = analyze_paste_safety(&text);
            if confirm_multiline && report.is_suspicious {
                show_multiline_paste_dialog(parent_opt.as_ref(), text, &report, Rc::clone(&cb));
            } else {
                cb(text);
            }
        });
}

pub fn show_multiline_paste_dialog<F>(
    parent: Option<&gtk4::Window>,
    text: String,
    report: &PasteSafetyReport,
    on_confirm: Rc<F>,
) where
    F: Fn(String) + 'static,
{
    let dialog = gtk4::Window::builder()
        .title("Confirm Multiline / Command Paste")
        .modal(true)
        .default_width(500)
        .resizable(false)
        .build();
    dialog.add_css_class("banyux-dialog");
    if let Some(p) = parent {
        dialog.set_transient_for(Some(p));
    }

    let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    vbox.set_margin_top(14);
    vbox.set_margin_bottom(14);
    vbox.set_margin_start(16);
    vbox.set_margin_end(16);

    let title = gtk4::Label::new(Some(
        "Multiline or potentially unsafe clipboard content detected",
    ));
    title.set_halign(gtk4::Align::Start);
    title.add_css_class("banyux-status-accent");
    vbox.append(&title);

    let reason_txt = report.reasons.join("\n- ");
    let desc = gtk4::Label::new(Some(&format!("- {reason_txt}")));
    desc.set_halign(gtk4::Align::Start);
    desc.set_wrap(true);
    vbox.append(&desc);

    let preview_str: String = text.lines().take(8).collect::<Vec<_>>().join("\n");
    let preview_lbl = gtk4::Label::new(Some(&preview_str));
    preview_lbl.set_halign(gtk4::Align::Fill);
    preview_lbl.set_xalign(0.0);
    preview_lbl.set_selectable(true);
    preview_lbl.add_css_class("banyux-code-preview");

    let scroller = gtk4::ScrolledWindow::builder()
        .min_content_height(90)
        .max_content_height(160)
        .child(&preview_lbl)
        .build();
    vbox.append(&scroller);

    let btn_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    btn_row.set_halign(gtk4::Align::End);

    let cancel_btn = gtk4::Button::with_label("Cancel");
    cancel_btn.add_css_class("banyux-icon-btn");

    let strip_btn = gtk4::Button::with_label("Paste Without Trailing Newline");
    strip_btn.add_css_class("banyux-icon-btn");

    let paste_btn = gtk4::Button::with_label("Paste As-Is");
    paste_btn.add_css_class("banyux-danger-btn");
    paste_btn.set_receives_default(true);
    paste_btn.set_tooltip_text(Some("Paste command as-is (Enter)"));
    cancel_btn.set_tooltip_text(Some("Cancel paste (Esc)"));

    {
        let dlg = dialog.clone();
        cancel_btn.connect_clicked(move |_| {
            dlg.close();
        });
    }
    {
        let dlg = dialog.clone();
        let txt = text.trim_end_matches(['\r', '\n']).to_string();
        let cb = Rc::clone(&on_confirm);
        strip_btn.connect_clicked(move |_| {
            cb(txt.clone());
            dlg.close();
        });
    }
    {
        let dlg = dialog.clone();
        let cb = Rc::clone(&on_confirm);
        paste_btn.connect_clicked(move |_| {
            cb(text.clone());
            dlg.close();
        });
    }

    let hint_lbl = gtk4::Label::new(Some("Shortcut: Enter to Paste As-Is, Tab to switch option, Esc to Cancel"));
    hint_lbl.set_halign(gtk4::Align::Start);
    hint_lbl.add_css_class("banyux-meta-dim");
    vbox.append(&hint_lbl);

    btn_row.append(&cancel_btn);
    btn_row.append(&strip_btn);
    btn_row.append(&paste_btn);
    vbox.append(&btn_row);

    let key_ctrl = gtk4::EventControllerKey::new();
    key_ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);
    {
        let dlg = dialog.clone();
        let cancel_c = cancel_btn.clone();
        let strip_c = strip_btn.clone();
        let paste_c = paste_btn.clone();
        key_ctrl.connect_key_pressed(move |_, keyval, _, modifier| {
            let ctrl = modifier.contains(gdk::ModifierType::CONTROL_MASK);
            match keyval {
                gdk::Key::Escape => {
                    dlg.close();
                    Propagation::Stop
                }
                gdk::Key::Return | gdk::Key::KP_Enter => {
                    let focused = gtk4::prelude::GtkWindowExt::focus(&dlg);
                    if !ctrl && focused.as_ref() == Some(cancel_c.upcast_ref::<gtk4::Widget>()) {
                        cancel_c.emit_clicked();
                    } else if !ctrl && focused.as_ref() == Some(strip_c.upcast_ref::<gtk4::Widget>()) {
                        strip_c.emit_clicked();
                    } else {
                        paste_c.emit_clicked();
                    }
                    Propagation::Stop
                }
                _ => Propagation::Proceed,
            }
        });
    }
    dialog.add_controller(key_ctrl);

    dialog.set_child(Some(&vbox));
    dialog.set_default_widget(Some(&paste_btn));
    dialog.present();
    paste_btn.grab_focus();
}

pub fn open_safe_url(url: &str) {
    let lower = url.trim().to_ascii_lowercase();
    if !(lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:"))
    {
        return;
    }
    let _ = gio::AppInfo::launch_default_for_uri(url.trim(), gio::AppLaunchContext::NONE);
}

#[cfg(test)]
mod tests {
    use super::show_multiline_paste_dialog;
    use gtk4::prelude::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use terminal_core::keyboard::analyze_paste_safety;

    #[test]
    fn multiline_paste_dialog_sets_paste_as_default_widget_for_enter() {
        if gtk4::init().is_err() {
            return;
        }
        let pasted: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let pasted_c = Rc::clone(&pasted);
        let sample = "echo one\necho two\n".to_string();
        let report = analyze_paste_safety(&sample);

        show_multiline_paste_dialog(
            None,
            sample.clone(),
            &report,
            Rc::new(move |txt| {
                *pasted_c.borrow_mut() = Some(txt);
            }),
        );

        let ctx = gtk4::glib::MainContext::default();
        for _ in 0..20 {
            while ctx.iteration(false) {}
        }

        let toplevels = gtk4::Window::toplevels();
        let dlg = toplevels
            .into_iter()
            .filter_map(|obj| obj.ok()?.downcast::<gtk4::Window>().ok())
            .find(|w| w.title().as_deref() == Some("Confirm Multiline / Command Paste"))
            .expect("paste confirmation dialog must exist");

        let default_btn = dlg
            .default_widget()
            .and_downcast::<gtk4::Button>()
            .expect("Paste As-Is must be set as default widget");
        assert_eq!(default_btn.label().as_deref(), Some("Paste As-Is"));
        assert!(default_btn.receives_default());
        assert!(default_btn.activate());
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(400);
        while pasted.borrow().is_none() && std::time::Instant::now() < deadline {
            while ctx.iteration(false) {}
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        assert_eq!(pasted.borrow().as_deref(), Some(sample.as_str()));
    }
}

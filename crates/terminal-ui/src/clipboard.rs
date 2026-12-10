use std::rc::Rc;

use gtk4::gdk;
use gtk4::gio;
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

    btn_row.append(&cancel_btn);
    btn_row.append(&strip_btn);
    btn_row.append(&paste_btn);
    vbox.append(&btn_row);

    dialog.set_child(Some(&vbox));
    dialog.present();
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

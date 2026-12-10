use std::cell::RefCell;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;

use terminal_core::config::{shortcut_action_key, TerminalConfig};
use terminal_core::keyboard::ShortcutAction;
use terminal_core::theme::ColorTheme;

#[derive(Debug, Clone)]
pub enum PaletteCommand {
    Action(ShortcutAction),
    SwitchTheme(String),
    LaunchProfile(String),
    RenameActiveTab,
    DuplicateActiveTab,
}

#[derive(Debug, Clone)]
struct PaletteItem {
    label: String,
    hint: String,
    command: PaletteCommand,
}

pub fn show_command_palette<F>(
    parent: &gtk4::ApplicationWindow,
    cfg: &TerminalConfig,
    on_execute: F,
) where
    F: Fn(PaletteCommand) + 'static,
{
    let mut items = Vec::<PaletteItem>::new();

    for &action in ShortcutAction::all() {
        if action == ShortcutAction::CommandPalette {
            continue;
        }
        let hint = cfg
            .shortcuts
            .get(shortcut_action_key(action))
            .cloned()
            .unwrap_or_default();
        items.push(PaletteItem {
            label: action.title().to_string(),
            hint,
            command: PaletteCommand::Action(action),
        });
    }

    items.push(PaletteItem {
        label: "Rename Active Tab".into(),
        hint: "Tab".into(),
        command: PaletteCommand::RenameActiveTab,
    });
    items.push(PaletteItem {
        label: "Duplicate Active Tab Session".into(),
        hint: "Tab".into(),
        command: PaletteCommand::DuplicateActiveTab,
    });

    for &theme_name in ColorTheme::built_in_names() {
        items.push(PaletteItem {
            label: format!("Switch Theme: {theme_name}"),
            hint: "Theme".into(),
            command: PaletteCommand::SwitchTheme(theme_name.to_string()),
        });
    }
    items.push(PaletteItem {
        label: "Switch Theme: Custom (config.toml)".into(),
        hint: "Theme".into(),
        command: PaletteCommand::SwitchTheme("Custom".to_string()),
    });

    for prof in &cfg.profiles {
        items.push(PaletteItem {
            label: format!("New Tab with Profile: {}", prof.name),
            hint: "Profile".into(),
            command: PaletteCommand::LaunchProfile(prof.name.clone()),
        });
    }

    let dialog = gtk4::Window::builder()
        .title("BANYUX Command Palette")
        .transient_for(parent)
        .modal(true)
        .default_width(520)
        .default_height(380)
        .resizable(false)
        .build();
    dialog.add_css_class("banyux-dialog");

    let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    vbox.set_margin_top(12);
    vbox.set_margin_bottom(12);
    vbox.set_margin_start(12);
    vbox.set_margin_end(12);

    let entry = gtk4::Entry::builder()
        .placeholder_text("Type an action, theme, or profile...")
        .build();
    vbox.append(&entry);

    let list_box = gtk4::ListBox::new();
    list_box.set_selection_mode(gtk4::SelectionMode::Single);
    list_box.add_css_class("banyux-code-preview");

    let scroller = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .child(&list_box)
        .build();
    vbox.append(&scroller);

    let all_items = Rc::new(items);
    let filtered: Rc<RefCell<Vec<PaletteItem>>> = Rc::new(RefCell::new(Vec::new()));
    let exec_cb = Rc::new(on_execute);

    let populate = {
        let list_c = list_box.clone();
        let all_c = Rc::clone(&all_items);
        let filt_c = Rc::clone(&filtered);
        Rc::new(move |query: &str| {
            while let Some(child) = list_c.first_child() {
                list_c.remove(&child);
            }
            let q = query.trim().to_ascii_lowercase();
            let mut matches = Vec::new();
            for item in all_c.iter() {
                if q.is_empty() || fuzzy_matches(&item.label, &q) || fuzzy_matches(&item.hint, &q) {
                    let row_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    row_box.set_margin_top(4);
                    row_box.set_margin_bottom(4);
                    row_box.set_margin_start(6);
                    row_box.set_margin_end(6);

                    let lbl = gtk4::Label::new(Some(&item.label));
                    lbl.set_hexpand(true);
                    lbl.set_halign(gtk4::Align::Start);
                    row_box.append(&lbl);

                    if !item.hint.is_empty() {
                        let hint_lbl = gtk4::Label::new(Some(&item.hint));
                        hint_lbl.add_css_class("banyux-status-accent");
                        row_box.append(&hint_lbl);
                    }

                    list_c.append(&row_box);
                    matches.push(item.clone());
                }
            }
            if let Some(first_row) = list_c.row_at_index(0) {
                list_c.select_row(Some(&first_row));
            }
            *filt_c.borrow_mut() = matches;
        })
    };

    populate("");

    {
        let pop = Rc::clone(&populate);
        entry.connect_changed(move |e| {
            pop(&e.text());
        });
    }

    {
        let filt_c = Rc::clone(&filtered);
        let cb = Rc::clone(&exec_cb);
        let dlg = dialog.clone();
        list_box.connect_row_activated(move |_, row| {
            let idx = row.index();
            let cmd_opt = if idx >= 0 {
                filt_c.borrow().get(idx as usize).map(|i| i.command.clone())
            } else {
                None
            };
            dlg.close();
            if let Some(cmd) = cmd_opt {
                cb(cmd);
            }
        });
    }

    {
        let filt_c = Rc::clone(&filtered);
        let list_c = list_box.clone();
        let cb = Rc::clone(&exec_cb);
        let dlg = dialog.clone();
        entry.connect_activate(move |_| {
            let idx = list_c.selected_row().map(|r| r.index()).unwrap_or(0).max(0) as usize;
            let cmd_opt = filt_c.borrow().get(idx).map(|i| i.command.clone());
            dlg.close();
            if let Some(cmd) = cmd_opt {
                cb(cmd);
            }
        });
    }

    {
        let key_ctrl = gtk4::EventControllerKey::new();
        key_ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let dlg = dialog.clone();
        let list_c = list_box.clone();
        let filt_c = Rc::clone(&filtered);
        key_ctrl.connect_key_pressed(move |_, keyval, _, _| match keyval {
            gdk::Key::Escape => {
                dlg.close();
                glib::Propagation::Stop
            }
            gdk::Key::Down => {
                let count = filt_c.borrow().len() as i32;
                if count > 0 {
                    let cur = list_c.selected_row().map(|r| r.index()).unwrap_or(0);
                    let next = (cur + 1).clamp(0, count - 1);
                    if let Some(r) = list_c.row_at_index(next) {
                        list_c.select_row(Some(&r));
                    }
                }
                glib::Propagation::Stop
            }
            gdk::Key::Up => {
                let count = filt_c.borrow().len() as i32;
                if count > 0 {
                    let cur = list_c.selected_row().map(|r| r.index()).unwrap_or(0);
                    let prev = (cur - 1).clamp(0, count - 1);
                    if let Some(r) = list_c.row_at_index(prev) {
                        list_c.select_row(Some(&r));
                    }
                }
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        dialog.add_controller(key_ctrl);
    }

    dialog.set_child(Some(&vbox));
    dialog.present();
    entry.grab_focus();
}

fn fuzzy_matches(haystack: &str, needle_lower: &str) -> bool {
    let lower = haystack.to_ascii_lowercase();
    if lower.contains(needle_lower) {
        return true;
    }
    let mut chars = lower.chars();
    for nc in needle_lower.chars() {
        if !chars.any(|hc| hc == nc) {
            return false;
        }
    }
    true
}

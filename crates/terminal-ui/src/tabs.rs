use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use gtk4::prelude::*;

use terminal_core::session::{SavedTabSession, SplitAxis};

use crate::panes::{PaneTree, TerminalPane};

static NEXT_TAB_ID: AtomicU64 = AtomicU64::new(1);

pub struct TerminalTab {
    pub id: u64,
    pub stack_name: String,
    pub container: gtk4::Box,
    pub tree: Option<PaneTree>,
    pub active_pane_id: u64,
    pub custom_title: Option<String>,
}

impl TerminalTab {
    pub fn new(initial_pane: Rc<TerminalPane>) -> Self {
        let id = NEXT_TAB_ID.fetch_add(1, Ordering::Relaxed);
        let stack_name = format!("tab-{id}");
        let container = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        container.set_hexpand(true);
        container.set_hexpand_set(true);
        container.set_vexpand(true);
        container.set_vexpand_set(true);

        let active_pane_id = initial_pane.id;
        initial_pane.set_focused_visual(true);
        let tree = PaneTree::Leaf(initial_pane);
        container.append(&tree.widget());

        Self {
            id,
            stack_name,
            container,
            tree: Some(tree),
            active_pane_id,
            custom_title: None,
        }
    }

    pub fn panes(&self) -> Vec<Rc<TerminalPane>> {
        let mut out = Vec::new();
        if let Some(tree) = &self.tree {
            tree.collect_panes(&mut out);
        }
        out
    }

    pub fn active_pane(&self) -> Option<Rc<TerminalPane>> {
        let tree = self.tree.as_ref()?;
        tree.find_pane(self.active_pane_id)
            .or_else(|| self.panes().into_iter().next())
    }

    pub fn set_active_pane(&mut self, pane_id: u64) {
        let all = self.panes();
        if !all.iter().any(|p| p.id == pane_id) {
            return;
        }
        self.active_pane_id = pane_id;
        let multiple = all.len() > 1;
        for p in all {
            let is_active = p.id == pane_id;
            if is_active && multiple {
                p.frame.add_css_class("focused-pane");
            } else {
                p.frame.remove_css_class("focused-pane");
            }
            if let Ok(mut st) = p.inner.try_borrow_mut() {
                st.is_focused = is_active;
                st.cursor_blink_on = true;
            }
            p.canvas.queue_draw();
        }
    }

    pub fn focus_next_pane(&mut self) -> Option<Rc<TerminalPane>> {
        let all = self.panes();
        if all.is_empty() {
            return None;
        }
        let cur_idx = all
            .iter()
            .position(|p| p.id == self.active_pane_id)
            .unwrap_or(0);
        let next_idx = (cur_idx + 1) % all.len();
        let next = Rc::clone(&all[next_idx]);
        self.set_active_pane(next.id);
        Some(next)
    }

    pub fn split_pane(
        &mut self,
        target_pane_id: u64,
        axis: SplitAxis,
        new_pane: Rc<TerminalPane>,
    ) -> bool {
        let Some(old_tree) = self.tree.take() else {
            return false;
        };
        let old_root_widget = old_tree.widget();
        self.container.remove(&old_root_widget);

        let new_id = new_pane.id;
        let (updated_tree, did_split) = old_tree.split_target(target_pane_id, axis, new_pane);
        self.container.append(&updated_tree.widget());
        self.tree = Some(updated_tree);
        if did_split {
            self.set_active_pane(new_id);
        }
        did_split
    }

    /// Removes `target_pane_id`. Returns `(has_remaining_panes, pane_to_focus)`.
    pub fn close_pane(&mut self, target_pane_id: u64) -> (bool, Option<Rc<TerminalPane>>) {
        let Some(old_tree) = self.tree.take() else {
            return (false, None);
        };
        let old_root_widget = old_tree.widget();
        self.container.remove(&old_root_widget);

        match old_tree.remove_target(target_pane_id) {
            Some(remaining) => {
                self.container.append(&remaining.widget());
                self.tree = Some(remaining);
                let focus_target = self.panes().first().cloned();
                if let Some(first) = &focus_target {
                    self.set_active_pane(first.id);
                }
                (true, focus_target)
            }
            None => (false, None),
        }
    }

    pub fn has_any_active_foreground_process(&self) -> bool {
        self.panes()
            .iter()
            .any(|p| p.has_active_foreground_process())
    }

    pub fn effective_title(&self) -> String {
        if let Some(custom) = &self.custom_title {
            if !custom.trim().is_empty() {
                return custom.trim().to_string();
            }
        }
        let base = self
            .active_pane()
            .map(|p| p.display_title())
            .unwrap_or_else(|| "Terminal".into());
        let pane_count = self.panes().len();
        let exit_suffix = self
            .active_pane()
            .and_then(|p| p.exit_badge())
            .map(|b| format!(" [{b}]"))
            .unwrap_or_default();
        let split_suffix = if pane_count > 1 {
            format!(" ({pane_count})")
        } else {
            String::new()
        };
        let combined = format!("{base}{split_suffix}{exit_suffix}");
        truncate_label(&combined, 28)
    }

    pub fn to_saved_tab(&self) -> Option<SavedTabSession> {
        let root = self.tree.as_ref()?.to_saved_layout();
        Some(SavedTabSession {
            title: self
                .custom_title
                .clone()
                .unwrap_or_else(|| self.effective_title()),
            custom_title: self.custom_title.is_some(),
            root,
        })
    }
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

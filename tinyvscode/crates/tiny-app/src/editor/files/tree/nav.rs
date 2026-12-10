//! Keyboard navigation for the Explorer file tree (`ArrowUp`, `ArrowDown`, `ArrowRight`,
//! `ArrowLeft`, `Enter`).

use std::path::Path;

use eframe::egui::{self, Key, Ui};

use super::state::{scroll_to_id, selected_id};
use super::{Node, TreeAsk, selected, tree_focused};

impl Node {
    /// Handles arrow and Enter keys when the tree holds focus and no text input is active.
    pub(super) fn handle_keys(&mut self, ui: &Ui) -> Option<TreeAsk> {
        let ctx = ui.ctx();
        if !tree_focused(ctx)
            || ctx.text_edit_focused()
            || crate::shell::menu::any_open(ctx)
            || dnd_active(ctx)
        {
            return None;
        }
        let mut rows = Vec::new();
        self.visible(0, &mut rows);
        if rows.is_empty() {
            return None;
        }

        let current = selected(ctx);
        if let Some(ref sel) = current
            && !sel.starts_with(&self.path)
        {
            return None;
        }
        let idx = current
            .as_ref()
            .and_then(|sel| rows.iter().position(|(_, n)| &n.path == sel));

        let mut cursor = idx.unwrap_or(0);
        if ctx.input_mut(|input| {
            tiny_ui::list::navigate(
                input,
                rows.len(),
                &mut cursor,
                tiny_ui::list::KeyScope::List,
            )
        }) {
            select_row(ctx, &rows[cursor].1.path);
            return None;
        }

        let action = ctx.input_mut(|i| {
            if tiny_ui::input::take_key(i, egui::Modifiers::NONE, Key::ArrowRight) {
                Some(NavKey::Right)
            } else if tiny_ui::input::take_key(i, egui::Modifiers::NONE, Key::ArrowLeft) {
                Some(NavKey::Left)
            } else if tiny_ui::input::take_key(i, egui::Modifiers::NONE, Key::Enter) {
                Some(NavKey::Enter)
            } else {
                None
            }
        })?;

        match action {
            NavKey::Right => {
                let (_, node) = rows.get(idx?)?;
                if !node.is_dir {
                    return None;
                }
                let target = node.path.clone();
                if !node.expanded {
                    self.expand_dir_async(ctx, &target);
                } else if let Some((_, child)) = rows.get(idx? + 1)
                    && child.path.starts_with(&target)
                {
                    select_row(ctx, &child.path);
                }
                None
            }
            NavKey::Left => {
                let (_, node) = rows.get(idx?)?;
                let target = node.path.clone();
                if node.is_dir && node.expanded {
                    self.toggle_async(ctx, &target);
                } else if let Some(parent) = target.parent()
                    && parent != self.path
                    && parent.starts_with(&self.path)
                {
                    select_row(ctx, parent);
                }
                None
            }
            NavKey::Enter => {
                let (_, node) = rows.get(idx?)?;
                let target = node.path.clone();
                if node.is_dir {
                    self.toggle_async(ctx, &target);
                    None
                } else {
                    Some(TreeAsk::Open(target))
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum NavKey {
    Left,
    Right,
    Enter,
}

fn select_row(ctx: &egui::Context, path: &Path) {
    ctx.data_mut(|d| {
        d.insert_temp(selected_id(), Some(path.to_path_buf()));
        d.insert_temp(scroll_to_id(), true);
    });
}

fn dnd_active(ctx: &egui::Context) -> bool {
    crate::shell::dnd::active_drag(ctx).is_some()
}

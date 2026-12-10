//! Opening and drawing a menu: a view's right-click (or a scripted run) becomes a request,
//! the app turns it into an [`Open`] menu once, and [`show`] draws it each frame.

use std::sync::Arc;

use eframe::egui::{
    self, Align, Context, Id, LayerId, Layout, Popup, PopupAnchor, PopupKind, Pos2, Response, Ui,
};

use super::{Item, Target};
use crate::app::Action;
use tiny_ui::design;

/// What the views read on every frame: which menu is open, and which one a scripted run
/// wants opened.
#[derive(Clone, Copy, Default)]
struct Shared {
    open: Option<Id>,
    scripted: Option<Id>,
}

/// A right-click, waiting for the app to open its menu.
#[derive(Clone)]
struct Request {
    key: Id,
    target: Arc<Target>,
    pos: Pos2,
}

fn shared_id() -> Id {
    Id::unique("menu-shared")
}

fn request_id() -> Id {
    Id::unique("menu-request")
}

fn shared(ctx: &Context) -> Shared {
    ctx.data(|data| data.get_temp(shared_id()))
        .unwrap_or_default()
}

pub fn any_open(ctx: &Context) -> bool {
    shared(ctx).open.is_some()
}

/// Gives the widget behind `response` a menu. `key` names the widget across frames;
/// `target` is called only on the right-click (or Shift+F10 while it has the keyboard) that
/// opens the menu. Returns whether this widget's menu is open, so a row can stay highlighted
/// meanwhile.
pub fn attach(ui: &Ui, response: &Response, key: Id, target: impl FnOnce() -> Target) -> bool {
    let shared = shared(ui.ctx());
    let scripted = shared.scripted == Some(key);
    let keyed = response.has_focus()
        && ui
            .ctx()
            .input_mut(|i| tiny_ui::input::take_key(i, egui::Modifiers::SHIFT, egui::Key::F10));
    if scripted || keyed || response.secondary_clicked() {
        let pos = response
            .interact_pointer_pos()
            .filter(|_| !scripted && !keyed)
            // A scripted run has no pointer: the middle of what is on show.
            .unwrap_or_else(|| response.rect.intersect(ui.clip_rect()).center());
        let request = Request {
            key,
            target: Arc::new(target()),
            pos,
        };
        ui.data_mut(|data| {
            data.insert_temp(request_id(), Some(request));
            data.insert_temp(
                shared_id(),
                Shared {
                    scripted: None,
                    ..shared
                },
            );
        });
    }
    shared.open == Some(key)
}

/// [`attach`] for a list row: the row keeps the hover fill while its menu is open. Call it
/// before painting the row's content.
pub fn attach_row(ui: &Ui, response: &Response, key: Id, target: impl FnOnce() -> Target) {
    if attach(ui, response, key, target) && !response.hovered() {
        ui.painter()
            .rect_filled(response.rect, 0.0, design::hover_fill(ui));
    }
}

#[cfg(any(test, feature = "scripted"))]
/// Asks the view that attaches `key` to open its menu on its next frame, as a right-click
/// would. For scripted runs.
pub fn open_scripted(ctx: &Context, key: Id) {
    let shared = Shared {
        scripted: Some(key),
        ..shared(ctx)
    };
    ctx.data_mut(|data| data.insert_temp(shared_id(), shared));
}

/// A menu that is open: what it is for and its entries, built once when it opened.
pub struct Open {
    key: Id,
    pub items: Vec<Item>,
    pub(super) pos: Pos2,
    /// Tells this menu from the one open before it.
    serial: u64,
}

/// What happened to the open menu on this frame.
pub enum Shown {
    StillOpen,
    Closed,
    Chosen(Action),
}

/// The menu a view asked for on this frame, if any: its target becomes entries through
/// `items`, once. A target without entries opens nothing.
pub fn take_request(
    ctx: &Context,
    serial: u64,
    items: impl FnOnce(&Target) -> Vec<Item>,
) -> Option<Open> {
    let request = ctx
        .data_mut(|data| data.remove_temp::<Option<Request>>(request_id()))
        .flatten()?;
    let items = items(&request.target);
    if items.is_empty() {
        return None;
    }
    Some(Open {
        key: request.key,
        items,
        pos: request.pos,
        serial,
    })
}

/// Tells the views which menu is open, so its row stays highlighted.
pub fn publish(ctx: &Context, open: Option<&Open>) {
    let now = open.map(|open| open.key);
    let shared = shared(ctx);
    if shared.open != now {
        ctx.data_mut(|data| {
            data.insert_temp(
                shared_id(),
                Shared {
                    open: now,
                    ..shared
                },
            );
        });
    }
}

/// One entry as a button, with its command's shortcut at the right. Returns its action when
/// it was chosen.
fn entry(ui: &mut Ui, item: &Item) -> Option<Action> {
    let keys = item
        .command
        .and_then(crate::shell::commands::find)
        .map(|command| crate::shell::commands::Keymap::label_in(ui.ctx(), command))
        .unwrap_or_default();
    let response = design::menu_item(ui, &item.title, keys, item.disabled.is_none());
    let response = match item.disabled {
        Some(reason) => response.on_disabled_hover_text(reason),
        None => response,
    };
    response.clicked().then(|| item.action.clone())
}

/// Draws the open menu where it was asked for.
pub fn show(ctx: &Context, open: &Open) -> Shown {
    let mut is_open = true;
    let mut chosen = None;
    Popup::new(
        Id::unique(("menu", open.serial)),
        ctx.clone(),
        PopupAnchor::Position(open.pos),
        LayerId::background(),
    )
    .kind(PopupKind::Menu)
    .layout(Layout::top_down_justified(Align::Min))
    .style(egui::containers::menu::menu_style)
    .gap(0.0)
    .open_bool(&mut is_open)
    .show(|ui| {
        ui.set_min_width(design::MENU_WIDTH);
        let mut section = None;
        let mut drawn_groups: Vec<&str> = Vec::new();
        for item in &open.items {
            if section.is_some_and(|last| last != item.section) {
                design::menu_separator(ui);
            }
            section = Some(item.section);
            let Some(group) = item.group.as_deref() else {
                chosen = chosen.take().or(entry(ui, item));
                continue;
            };
            // A plugin's submenu is drawn once, at its first entry.
            if drawn_groups.contains(&group) {
                continue;
            }
            drawn_groups.push(group);
            design::submenu(ui, group, |ui| {
                ui.set_min_width(design::MENU_WIDTH);
                for inner in open
                    .items
                    .iter()
                    .filter(|inner| inner.group.as_deref() == Some(group))
                {
                    chosen = chosen.take().or(entry(ui, inner));
                }
            });
        }
    });
    match chosen {
        Some(action) => Shown::Chosen(action),
        None if is_open => Shown::StillOpen,
        None => Shown::Closed,
    }
}

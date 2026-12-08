//! The entries every menu shares: the top menus, the right-click menus and their submenus.
//!
//! Each entry keeps a check column at its left, as VS Code's menus do (`.menu-item-check`),
//! so a ticked entry's title lines up with every other title of the menu, and opens a
//! submenu with the same chevron the trees use.

use eframe::egui::{
    Align2, Atom, Button, FontId, InnerResponse, IntoAtoms, Response, RichText, Ui, Vec2,
    containers::menu::SubMenuButton,
};

use super::{ICON, SMALL};
use crate::look::icons;

/// The width of the check column at the left of a menu entry.
const MENU_CHECK: f32 = ICON;

/// The check column: the check glyph when `checked`, room for it otherwise.
fn check_column(checked: bool) -> Atom<'static> {
    Atom::paint(Vec2::new(MENU_CHECK, ICON), move |ui, args| {
        if checked {
            ui.painter().text(
                args.rect.center(),
                Align2::CENTER_CENTER,
                icons::CHECK,
                FontId::proportional(ICON - 2.0),
                args.fallback_text_color,
            );
        }
    })
}

/// A menu entry: the check column, `title`, and `keys` (its shortcut, maybe empty) at the right.
pub fn menu_entry<'a>(title: impl IntoAtoms<'a>, keys: String, checked: bool) -> Button<'a> {
    let mut atoms = title.into_atoms();
    atoms.push_left(check_column(checked));
    Button::new(atoms).shortcut_text(keys)
}

/// Adds [`menu_entry`] to `ui`, greyed out unless `enabled`. Returns its response.
pub fn menu_item(ui: &mut Ui, title: &str, keys: String, enabled: bool) -> Response {
    ui.add_enabled(enabled, menu_entry(title, keys, false))
}

/// A submenu entry: the check column, `title` and a chevron, opening `content` on hover.
pub fn submenu<'a, R>(
    ui: &mut Ui,
    title: impl IntoAtoms<'a>,
    content: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<Option<R>> {
    let mut atoms = title.into_atoms();
    atoms.push_left(check_column(false));
    let chevron = RichText::new(icons::COLLAPSED).size(SMALL + 1.0);
    let button = Button::new(atoms).right_text(chevron);
    let (response, inner) = SubMenuButton::from_button(button).ui(ui, content);
    InnerResponse::new(inner.map(|inner| inner.inner), response)
}

/// The line between two groups of a menu: a divider inside one surface, so it is drawn in
/// the soft line color and the groups read before the lines do.
pub fn menu_separator(ui: &mut Ui) {
    ui.scope(|ui| {
        ui.visuals_mut().widgets.noninteractive.bg_stroke.color = super::soft_line_color(ui);
        ui.separator();
    });
}

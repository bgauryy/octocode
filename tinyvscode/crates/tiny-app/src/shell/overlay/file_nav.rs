//! Active-file Quick Open modes:
//! - `OverlayKind::FileSymbols` (`Cmd/Ctrl+Shift+O` or `@` in Quick Open): jumps to a symbol in
//!   the active editor tab, combining LSP `documentSymbol` items (when available) with instant
//!   regex outline symbols (`symbols::extract_file_symbols`).
//! - `OverlayKind::GotoLine` (`Ctrl+G` or `:line[:col]` in Quick Open): jumps directly to a
//!   1-based `(line, column)` in the active editor tab.

use eframe::egui::{self, Align2, Context, Key, Margin};

use super::lean_overlays::ModalRow;
use super::{Overlay, OverlayKind, dim_behind, pressed_outside};
use crate::app::symbols::extract_file_symbols;
use crate::app::{Action, App, Tab};
use crate::editor::files::parse_goto_line;
use tiny_ui::design;

impl Overlay {
    pub(super) fn try_file_prefix_redirect(&self, app: &mut App) -> bool {
        if self.kind != OverlayKind::Files {
            return false;
        }
        if let Some(rest) = self.query.strip_prefix('>') {
            app.replace_overlay(Self::with_query(
                OverlayKind::Commands,
                rest.trim_start().to_owned(),
            ));
            return true;
        }
        if let Some(rest) = self.query.strip_prefix('@') {
            app.replace_overlay(Self::with_query(
                OverlayKind::FileSymbols,
                rest.trim_start().to_owned(),
            ));
            return true;
        }
        if let Some(rest) = self.query.strip_prefix('#') {
            app.replace_overlay(Self::with_query(
                OverlayKind::Symbols,
                rest.trim_start().to_owned(),
            ));
            return true;
        }
        if self.query.starts_with(':') {
            app.replace_overlay(Self::with_query(OverlayKind::GotoLine, self.query.clone()));
            return true;
        }
        false
    }

    pub(super) fn show_file_symbols(&mut self, ctx: &Context, app: &mut App) -> bool {
        let Some((file_path, symbols)) = active_editor_symbols(app) else {
            app.notify("Open a text editor tab first to list its symbols", true);
            return false;
        };
        let rows: Vec<ModalRow> = symbols
            .iter()
            .map(|(name, kind, line)| ModalRow {
                key: format!("{name} {kind}"),
                primary: name.clone(),
                secondary: format!("line {line}"),
                badge: kind.clone(),
            })
            .collect();
        let (open, chosen) = self.draw_modal_picker(
            ctx,
            app,
            "overlay-file-symbols",
            "Go to symbol in active editor (@fn, struct, class, heading…)",
            "No symbols found in active file",
            &rows,
        );
        if let Some(idx) = chosen
            && let Some((_, _, line)) = symbols.get(idx)
        {
            let focused = app.tabs.get(app.focused_tab_index()).and_then(Tab::path);
            if focused == Some(file_path.as_path()) {
                app.actions.push(Action::GotoLineCol {
                    line: *line,
                    column: 1,
                });
            } else {
                app.actions.push(Action::OpenFileAt(file_path, *line));
            }
            return false;
        }
        open
    }

    pub(super) fn show_goto_line(&mut self, ctx: &Context, app: &mut App) -> bool {
        let total_lines = match app.tabs.get(app.focused_tab_index()) {
            Some(Tab::Editor(ed)) => ed.text.lines().count().max(1),
            Some(Tab::Viewer(viewer)) => viewer.lines().max(1),
            _ => {
                app.notify("Open a text or viewer tab first to go to a line", true);
                return false;
            }
        };
        let mut open = true;
        let mut submit = false;
        ctx.input_mut(|input| {
            if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::Escape) {
                open = false;
            }
            if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::Enter) {
                submit = true;
            }
        });
        dim_behind(ctx, app);
        let frame = design::overlay_frame(&ctx.global_style());
        let win = egui::Window::new("overlay-goto-line")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .frame(frame)
            .anchor(Align2::CENTER_TOP, [0.0, design::OVERLAY_TOP])
            .show(ctx, |ui| {
                ui.set_width(super::overlay_width(ui.ctx()));
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Type :line or :line:column and press Enter")
                        .margin(Margin::symmetric(design::PAD, design::PAD / 2))
                        .desired_width(f32::INFINITY),
                );
                if std::mem::take(&mut self.fresh) {
                    edit.request_focus();
                }
                let raw = if self.query.trim().starts_with(':') {
                    self.query.clone()
                } else {
                    format!(":{}", self.query.trim())
                };
                let label = match parse_goto_line(&raw) {
                    Some((line, Some(col))) => {
                        format!("Press Enter to go to line {line}, column {col} (of {total_lines})")
                    }
                    Some((line, None)) => {
                        format!("Press Enter to go to line {line} (of {total_lines})")
                    }
                    None => format!("Enter a line number between 1 and {total_lines}"),
                };
                ui.label(
                    egui::RichText::new(label)
                        .size(design::SMALL)
                        .color(app.theme.weak_text),
                );
            });
        if pressed_outside(ctx, win.map(|w| w.response.rect)) {
            open = false;
        }
        if submit {
            let raw = if self.query.trim().starts_with(':') {
                self.query.clone()
            } else {
                format!(":{}", self.query.trim())
            };
            if let Some((line, col)) = parse_goto_line(&raw) {
                app.actions.push(Action::GotoLineCol {
                    line,
                    column: col.unwrap_or(1),
                });
                return false;
            }
        }
        open
    }

    pub(super) fn show_references(
        &mut self,
        ctx: &Context,
        app: &mut App,
        locs: &[tiny_core::lsp::Location],
    ) -> bool {
        self.show_location_picker(
            ctx,
            app,
            locs,
            "ref",
            "Filter references across workspace…",
            "No references found",
        )
    }

    pub(super) fn show_nav_locations(
        &mut self,
        ctx: &Context,
        app: &mut App,
        target: tiny_core::lsp::NavTarget,
        locs: &[tiny_core::lsp::Location],
    ) -> bool {
        let lower = target.title().to_ascii_lowercase();
        let hint = format!("Filter {lower} across workspace…");
        let empty = format!("No {lower} found");
        self.show_location_picker(ctx, app, locs, target.badge(), &hint, &empty)
    }

    fn show_location_picker(
        &mut self,
        ctx: &Context,
        app: &mut App,
        locs: &[tiny_core::lsp::Location],
        badge: &str,
        hint: &str,
        empty: &str,
    ) -> bool {
        let rows: Vec<ModalRow> = locs
            .iter()
            .map(|loc| {
                let rel = loc.path.strip_prefix(&app.root).unwrap_or(&loc.path);
                let label = rel.display().to_string();
                ModalRow {
                    key: format!("{label}:{}", loc.line),
                    primary: label,
                    secondary: format!("{}:{}", loc.line, loc.column),
                    badge: badge.into(),
                }
            })
            .collect();
        let (open, chosen) =
            self.draw_modal_picker(ctx, app, "overlay-references", hint, empty, &rows);
        if let Some(idx) = chosen
            && let Some(loc) = locs.get(idx)
        {
            app.actions
                .push(Action::OpenFileAt(loc.path.clone(), loc.line));
            return false;
        }
        open
    }

    pub(super) fn show_code_actions(
        &mut self,
        ctx: &Context,
        app: &mut App,
        items: &[tiny_core::lsp::CodeActionItem],
    ) -> bool {
        let rows: Vec<ModalRow> = items
            .iter()
            .map(|item| ModalRow {
                key: format!("{} {}", item.title, item.kind.as_deref().unwrap_or("")),
                primary: item.title.clone(),
                secondary: format!("{} file(s)", item.edit.changes.len()),
                badge: if item.is_preferred { "fix*" } else { "fix" }.into(),
            })
            .collect();
        let (open, chosen) = self.draw_modal_picker(
            ctx,
            app,
            "overlay-code-actions",
            "Choose a quick fix or refactoring…",
            "No code actions available at cursor",
            &rows,
        );
        if let Some(idx) = chosen
            && let Some(item) = items.get(idx)
        {
            app.actions
                .push(Action::ApplyWorkspaceEdit(item.edit.clone()));
            return false;
        }
        open
    }
}

type FileSymbolList = Vec<(String, String, u32)>;

fn active_editor_symbols(app: &App) -> Option<(std::path::PathBuf, FileSymbolList)> {
    let extract = |path: &std::path::Path, text: &str| -> FileSymbolList {
        let rel = path
            .strip_prefix(&app.root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned();
        extract_file_symbols(path, &rel, text)
            .into_iter()
            .map(|s| (s.name, s.kind.to_owned(), s.line))
            .collect()
    };
    match app.tabs.get(app.focused_tab_index())? {
        Tab::Editor(ed) => {
            let mut out: FileSymbolList = ed
                .view
                .lsp
                .document_symbols()
                .iter()
                .map(|s| (s.name.clone(), s.kind.clone(), s.line))
                .collect();
            if out.is_empty() {
                out = extract(&ed.path, &ed.text);
            }
            Some((ed.path.clone(), out))
        }
        Tab::Viewer(viewer) => Some((viewer.path.clone(), extract(&viewer.path, viewer.as_str()))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::files::Editor;

    #[test]
    fn timeline_loads_the_focused_split_file() {
        let root = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        let secondary = root.path().join("right.txt");
        for path in [root.path().join("left.txt"), secondary.clone()] {
            std::fs::write(&path, "example").unwrap();
            app.tabs.push(Tab::Editor(Editor::open(&path).unwrap()));
        }
        app.active_tab = 0;
        app.ui_state.split_tab = Some(1);
        app.ui_state.focused_pane = 1;
        let mut overlay = Overlay::new(OverlayKind::Timeline);
        let ctx = app.ctx.clone();
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {
            overlay.show(&ctx, &mut app);
        });
        output.textures_delta.clear();
        assert_eq!(overlay.timeline_cache.unwrap().0, secondary);
    }
}

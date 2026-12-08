//! Where the operations meet the editor: the keys taken before egui's text widget (Tab,
//! Shift+Tab, Enter) and the palette commands, both applied to the editor's text as one undo
//! step.

use std::ops::Range;
use std::time::Instant;

use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{Context, Event, Id, ImeEvent, InputState, Key, Modifiers, Ui};

use super::{Block, Env, Op, Sel, apply};
use crate::editor::files::Editor;
use crate::editor::indent::Indent;

/// Takes an editing key from the widget `id`, whose text starts at character `offset` of the
/// editor's text, and applies its operation. `true` when the text changed.
pub(crate) fn take_keys(ui: &mut Ui, editor: &mut Editor, id: Id, offset: usize) -> bool {
    if !ui.memory(|m| m.has_focus(id)) || composing(ui, id) || editor.view.multi.is_active() {
        return false;
    }
    let pairs = crate::editor::prefs::EditorPrefs::current(ui).auto_closing_brackets;
    let Some(taken) = ui.input(|i| wanted(i, pairs)) else {
        return false;
    };
    let Some(sel) = widget_sel(ui.ctx(), id, offset) else {
        return false;
    };
    let Some(done) = run_at(editor, sel, taken.op()) else {
        return false;
    };
    ui.input_mut(|i| match taken {
        Taken::Key(modifiers, key, _) => {
            i.consume_key(modifiers, key);
        }
        Taken::Text(_) => i.events.retain(|e| !matches!(e, Event::Text(_))),
    });
    store_sel(ui.ctx(), id, done.shifted(-signed(offset)));
    true
}

/// A key or a typed character the operations take from the widget.
#[derive(Clone, Copy)]
enum Taken {
    Key(Modifiers, Key, Op),
    Text(char),
}

impl Taken {
    fn op(self) -> Op {
        match self {
            Self::Key(_, _, op) => op,
            Self::Text(ch) => Op::Type(ch),
        }
    }
}

/// What this frame's input asks of the operations: Tab, Shift+Tab, Enter, and with `pairs` a
/// single typed bracket or quote or a Backspace.
fn wanted(i: &InputState, pairs: bool) -> Option<Taken> {
    if i.key_pressed(Key::Tab) && i.modifiers.shift_only() {
        return Some(Taken::Key(Modifiers::SHIFT, Key::Tab, Op::Outdent));
    }
    if i.key_pressed(Key::Tab) && i.modifiers.is_none() {
        return Some(Taken::Key(Modifiers::NONE, Key::Tab, Op::Indent));
    }
    if i.key_pressed(Key::Enter) && i.modifiers.is_none() {
        return Some(Taken::Key(Modifiers::NONE, Key::Enter, Op::Newline));
    }
    if !pairs {
        return None;
    }
    if i.key_pressed(Key::Backspace) && i.modifiers.is_none() {
        return Some(Taken::Key(Modifiers::NONE, Key::Backspace, Op::DeletePair));
    }
    // Only a frame with one typed character: with more, the order of the others would change.
    let mut texts = i.events.iter().filter_map(|e| match e {
        Event::Text(t) => Some(t),
        _ => None,
    });
    let (Some(text), None) = (texts.next(), texts.next()) else {
        return None;
    };
    let mut chars = text.chars();
    let (Some(ch), None) = (chars.next(), chars.next()) else {
        return None;
    };
    "([{)]}\"'`".contains(ch).then_some(Taken::Text(ch))
}

/// Runs a palette command's operation on the editor's selection. `false` when it changed
/// nothing (a first line moved up, a language without comments).
pub(crate) fn run(ctx: &Context, editor: &mut Editor, op: Op) -> bool {
    let Some(id) = editor.view.widget else {
        return false;
    };
    let offset = editor.view.sel_offset;
    let sel = widget_sel(ctx, id, offset)
        .or_else(|| editor.cursor.map(Sel::caret))
        .unwrap_or(Sel::caret(0));
    let Some(done) = run_at(editor, sel, op) else {
        return false;
    };
    store_sel(ctx, id, done.shifted(-signed(offset)));
    ctx.memory_mut(|m| m.request_focus(id));
    true
}

/// The editor's selection in characters of its whole text, lowest end first.
pub(crate) fn selection(ctx: &Context, editor: &Editor) -> Option<(usize, usize)> {
    let sel = widget_sel(ctx, editor.view.widget?, editor.view.sel_offset)?;
    Some(sel.sorted())
}

/// Applies `op` at `sel` (characters of the whole text); the new selection, in the same terms.
fn run_at(editor: &mut Editor, sel: Sel, op: Op) -> Option<Sel> {
    let language = editor.language.clone();
    let env = Env {
        indent: Indent::detect(&editor.text),
        line_comment: language.as_deref().and_then(|l| l.line_comment()),
        block_comment: language.as_deref().and_then(|l| l.block_comment()),
        colon_opens: editor
            .path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("py") || e.eq_ignore_ascii_case("pyi")),
        quotes: language.as_deref().map_or(&['"'][..], |l| l.quotes()),
        lone_single_quote: language
            .as_deref()
            .is_some_and(crate::editor::highlight::Language::lone_single_quote),
    };
    let (bytes, start_char, more_after) = block_bounds(editor, sel);
    let block = Block::parse(&editor.text[bytes.clone()], more_after);
    let (after, done) = apply(&block, sel.shifted(-signed(start_char)), &env, op)?;
    // A step over a closer moves the caret only: no edit, no undo step.
    if after != block {
        editor.text.replace_range(bytes, &after.text());
        editor.changed(Instant::now());
    }
    let done = done.shifted(signed(start_char));
    editor.cursor = Some(done.head);
    Some(done)
}

/// The bytes of the lines `sel` touches plus one line above and below, the character where
/// they start, and whether text follows them.
fn block_bounds(editor: &Editor, sel: Sel) -> (Range<usize>, usize, bool) {
    let (lo, hi) = sel.sorted();
    let buf = &editor.buf;
    let total = buf.len_lines();
    let line_of = |at: usize| usize::try_from(buf.char_to_line(at)).unwrap_or(usize::MAX);
    let first = line_of(lo).saturating_sub(2);
    let end = line_of(hi).saturating_add(1).min(total);
    let (start_byte, start_char) = buf.line_start_offsets(first);
    let (end_byte, more_after) = if end >= total {
        (editor.text.len(), false)
    } else {
        (buf.line_start_offsets(end).0, true)
    };
    let text = &editor.text;
    if start_byte <= end_byte
        && end_byte <= text.len()
        && text.is_char_boundary(start_byte)
        && text.is_char_boundary(end_byte)
    {
        (start_byte..end_byte, start_char, more_after)
    } else {
        // The line index is behind the text: the whole text is the block.
        (0..text.len(), 0, false)
    }
}

/// The widget's selection in characters of the whole text.
fn widget_sel(ctx: &Context, id: Id, offset: usize) -> Option<Sel> {
    let range = TextEditState::load(ctx, id)?.cursor.char_range()?;
    Some(Sel {
        anchor: offset + usize::from(range.secondary.index),
        head: offset + usize::from(range.primary.index),
    })
}

fn store_sel(ctx: &Context, id: Id, sel: Sel) {
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    let range = CCursorRange::two(CCursor::new(sel.anchor), CCursor::new(sel.head));
    state.cursor.set_char_range(Some(range));
    state.store(ctx, id);
}

/// Whether an input method is composing text in widget `id`; a frame with input-method events
/// counts as composing, so Enter that commits a composition stays with the widget.
fn composing(ui: &Ui, id: Id) -> bool {
    let key = id.with("edit_ops_ime");
    let (events, open) = ui.input(|i| {
        let mut open = None;
        let mut any = false;
        for event in &i.events {
            if let Event::Ime(ime) = event {
                any = true;
                open = Some(matches!(ime, ImeEvent::Preedit { text, .. } if !text.is_empty()));
            }
        }
        (any, open)
    });
    if let Some(open) = open {
        ui.data_mut(|d| d.insert_temp(key, open));
    }
    events || ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false)
}

fn signed(n: usize) -> isize {
    isize::try_from(n).unwrap_or(isize::MAX)
}

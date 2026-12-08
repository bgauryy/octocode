//! Brackets and quotes that close themselves: an opener adds its closer (or wraps the
//! selection), a typed closer steps over the same closer after the caret, and Backspace between
//! an empty pair deletes both.

use super::{Block, Env, Sel};

const BRACKETS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

/// The closer of `open` when it is a bracket or one of the language's quotes.
fn closer_of(open: char, env: &Env<'_>) -> Option<char> {
    if let Some((_, close)) = BRACKETS.iter().find(|(o, _)| *o == open) {
        return Some(*close);
    }
    let quote = env.quotes.contains(&open) && !(open == '\'' && env.lone_single_quote);
    quote.then_some(open)
}

/// `ch` typed at `sel`; `None` when the widget should type it as usual.
pub(super) fn type_char(block: &Block, sel: Sel, env: &Env<'_>, ch: char) -> Option<(Block, Sel)> {
    let chars: Vec<char> = block.text().chars().collect();
    let (lo, hi) = sel.sorted();
    let next = chars.get(hi).copied();
    let closes_quote = env.quotes.contains(&ch);
    let is_closer = BRACKETS.iter().any(|(_, c)| *c == ch) || closes_quote;
    if sel.is_empty() && is_closer && next == Some(ch) {
        return Some((block.clone(), Sel::caret(hi + 1)));
    }
    let close = closer_of(ch, env)?;
    if !sel.is_empty() {
        let mut out: Vec<char> = chars[..lo].to_vec();
        out.push(ch);
        out.extend_from_slice(&chars[lo..hi]);
        out.push(close);
        out.extend_from_slice(&chars[hi..]);
        let text: String = out.into_iter().collect();
        return Some((
            Block::parse(&text, block.more_after),
            Sel {
                anchor: lo + 1,
                head: hi + 1,
            },
        ));
    }
    let prev = lo.checked_sub(1).and_then(|at| chars.get(at)).copied();
    let room_after = next.is_none_or(|c| c.is_whitespace() || ")]};,".contains(c));
    let quote_ok = close != ch || prev.is_none_or(|c| !c.is_alphanumeric() && c != ch && c != '\\');
    if !room_after || !quote_ok {
        return None;
    }
    let mut out: Vec<char> = chars[..lo].to_vec();
    out.push(ch);
    out.push(close);
    out.extend_from_slice(&chars[lo..]);
    let text: String = out.into_iter().collect();
    Some((Block::parse(&text, block.more_after), Sel::caret(lo + 1)))
}

/// Backspace between an empty pair: both go.
pub(super) fn delete_pair(block: &Block, sel: Sel, env: &Env<'_>) -> Option<(Block, Sel)> {
    if !sel.is_empty() || sel.head == 0 {
        return None;
    }
    let chars: Vec<char> = block.text().chars().collect();
    let at = sel.head;
    let (open, close) = (chars.get(at - 1).copied()?, chars.get(at).copied()?);
    if closer_of(open, env) != Some(close) {
        return None;
    }
    let mut out: Vec<char> = chars[..at - 1].to_vec();
    out.extend_from_slice(&chars[at + 1..]);
    let text: String = out.into_iter().collect();
    Some((Block::parse(&text, block.more_after), Sel::caret(at - 1)))
}

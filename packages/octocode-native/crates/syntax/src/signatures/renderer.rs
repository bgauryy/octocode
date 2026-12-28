use super::languages::CommentStyle;

/// Whether `t` (already trimmed) is a block-comment continuation line
/// (`*`, `* text`, `*/`, `**`) rather than code starting with `*`
/// (such as `*ptr = 0;` or `*gen() {}`).
fn is_star_comment_line(t: &str) -> bool {
    let Some(rest) = t.strip_prefix('*') else {
        return false;
    };
    rest.is_empty() || rest.starts_with([' ', '\t', '/', '*'])
}

/// Whether `text` is a whole-line comment in `comments` syntax.
pub(crate) fn is_pure_comment(text: &str, comments: CommentStyle) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    if t.starts_with("#!") {
        return false;
    } // shebang
    match comments {
        CommentStyle::C => {
            if t.starts_with("//") || is_star_comment_line(t) {
                return true;
            }
            t.starts_with("/*")
                && t.find("*/")
                    .is_none_or(|i| t.get(i + 2..).unwrap_or("").trim().is_empty())
        }
        CommentStyle::Hash => t.starts_with('#'),
        CommentStyle::Asm => {
            t.starts_with('#')
                || t.starts_with(';')
                || t.starts_with("//")
                || t.starts_with("/*")
                || is_star_comment_line(t)
        }
    }
}

//! HTML5 character reference decoding and input stream normalization.

/// HTML5 Windows-1252 replacement table for C1 control code points `0x80..=0x9F`.
const WINDOWS_1252_C1: [char; 32] = [
    '\u{20AC}', // 0x80 €
    '\u{0081}', // 0x81
    '\u{201A}', // 0x82 ‚
    '\u{0192}', // 0x83 ƒ
    '\u{201E}', // 0x84 „
    '\u{2026}', // 0x85 …
    '\u{2020}', // 0x86 †
    '\u{2021}', // 0x87 ‡
    '\u{02C6}', // 0x88 ˆ
    '\u{2030}', // 0x89 ‰
    '\u{0160}', // 0x8A Š
    '\u{2039}', // 0x8B ‹
    '\u{0152}', // 0x8C Œ
    '\u{008D}', // 0x8D
    '\u{017D}', // 0x8E Ž
    '\u{008F}', // 0x8F
    '\u{0090}', // 0x90
    '\u{2018}', // 0x91 ‘
    '\u{2019}', // 0x92 ’
    '\u{201C}', // 0x93 “
    '\u{201D}', // 0x94 ”
    '\u{2022}', // 0x95 •
    '\u{2013}', // 0x96 –
    '\u{2014}', // 0x97 —
    '\u{02DC}', // 0x98 ˜
    '\u{2122}', // 0x99 ™
    '\u{0161}', // 0x9A š
    '\u{203A}', // 0x9B ›
    '\u{0153}', // 0x9C œ
    '\u{009D}', // 0x9D
    '\u{017E}', // 0x9E ž
    '\u{0178}', // 0x9F Ÿ
];

/// Strictly sorted table of HTML5 named character references (without `&` or `;`).
pub(super) const NAMED_ENTITIES: &[(&str, &str)] = &[
    ("AElig", "\u{00C6}"),
    ("AMP", "&"),
    ("Aacute", "\u{00C1}"),
    ("Acirc", "\u{00C2}"),
    ("Agrave", "\u{00C0}"),
    ("Aring", "\u{00C5}"),
    ("Atilde", "\u{00C3}"),
    ("Auml", "\u{00C4}"),
    ("COPY", "\u{00A9}"),
    ("Ccedil", "\u{00C7}"),
    ("Dagger", "\u{2021}"),
    ("ETH", "\u{00D0}"),
    ("Eacute", "\u{00C9}"),
    ("Ecirc", "\u{00CA}"),
    ("Egrave", "\u{00C8}"),
    ("Euml", "\u{00CB}"),
    ("GT", ">"),
    ("Iacute", "\u{00CD}"),
    ("Icirc", "\u{00CE}"),
    ("Igrave", "\u{00CC}"),
    ("Iuml", "\u{00CF}"),
    ("LT", "<"),
    ("Ntilde", "\u{00D1}"),
    ("Oacute", "\u{00D3}"),
    ("Ocirc", "\u{00D4}"),
    ("Ograve", "\u{00D2}"),
    ("Oslash", "\u{00D8}"),
    ("Otilde", "\u{00D5}"),
    ("Ouml", "\u{00D6}"),
    ("Prime", "\u{2033}"),
    ("QUOT", "\""),
    ("REG", "\u{00AE}"),
    ("THORN", "\u{00DE}"),
    ("Uacute", "\u{00DA}"),
    ("Ucirc", "\u{00DB}"),
    ("Ugrave", "\u{00D9}"),
    ("Uuml", "\u{00DC}"),
    ("Yacute", "\u{00DD}"),
    ("aacute", "\u{00E1}"),
    ("acirc", "\u{00E2}"),
    ("acute", "\u{00B4}"),
    ("aelig", "\u{00E6}"),
    ("agrave", "\u{00E0}"),
    ("amp", "&"),
    ("apos", "'"),
    ("aring", "\u{00E5}"),
    ("asymp", "\u{2248}"),
    ("atilde", "\u{00E3}"),
    ("auml", "\u{00E4}"),
    ("brvbar", "\u{00A6}"),
    ("bull", "\u{2022}"),
    ("ccedil", "\u{00E7}"),
    ("cedil", "\u{00B8}"),
    ("cent", "\u{00A2}"),
    ("copy", "\u{00A9}"),
    ("curren", "\u{00A4}"),
    ("dagger", "\u{2020}"),
    ("darr", "\u{2193}"),
    ("deg", "\u{00B0}"),
    ("divide", "\u{00F7}"),
    ("eacute", "\u{00E9}"),
    ("ecirc", "\u{00EA}"),
    ("egrave", "\u{00E8}"),
    ("emsp", "\u{2003}"),
    ("ensp", "\u{2002}"),
    ("equiv", "\u{2261}"),
    ("eth", "\u{00F0}"),
    ("euml", "\u{00EB}"),
    ("euro", "\u{20AC}"),
    ("frac12", "\u{00BD}"),
    ("frac14", "\u{00BC}"),
    ("frac34", "\u{00BE}"),
    ("ge", "\u{2265}"),
    ("gt", ">"),
    ("harr", "\u{2194}"),
    ("hellip", "\u{2026}"),
    ("iacute", "\u{00ED}"),
    ("icirc", "\u{00EE}"),
    ("iexcl", "\u{00A1}"),
    ("igrave", "\u{00EC}"),
    ("infin", "\u{221E}"),
    ("iquest", "\u{00BF}"),
    ("iuml", "\u{00EF}"),
    ("lArr", "\u{21D0}"),
    ("laquo", "\u{00AB}"),
    ("larr", "\u{2190}"),
    ("ldquo", "\u{201C}"),
    ("le", "\u{2264}"),
    ("lrm", "\u{200E}"),
    ("lsquo", "\u{2018}"),
    ("lt", "<"),
    ("macr", "\u{00AF}"),
    ("mdash", "\u{2014}"),
    ("micro", "\u{00B5}"),
    ("middot", "\u{00B7}"),
    ("minus", "\u{2212}"),
    ("nbsp", "\u{00A0}"),
    ("ndash", "\u{2013}"),
    ("ne", "\u{2260}"),
    ("ntilde", "\u{00F1}"),
    ("oacute", "\u{00F3}"),
    ("ocirc", "\u{00F4}"),
    ("ograve", "\u{00F2}"),
    ("ordf", "\u{00AA}"),
    ("ordm", "\u{00BA}"),
    ("oslash", "\u{00F8}"),
    ("otilde", "\u{00F5}"),
    ("ouml", "\u{00F6}"),
    ("para", "\u{00B6}"),
    ("permil", "\u{2030}"),
    ("plusmn", "\u{00B1}"),
    ("pound", "\u{00A3}"),
    ("prime", "\u{2032}"),
    ("quot", "\""),
    ("rArr", "\u{21D2}"),
    ("raquo", "\u{00BB}"),
    ("rarr", "\u{2192}"),
    ("rdquo", "\u{201D}"),
    ("reg", "\u{00AE}"),
    ("rlm", "\u{200F}"),
    ("rsquo", "\u{2019}"),
    ("sect", "\u{00A7}"),
    ("shy", "\u{00AD}"),
    ("sup1", "\u{00B9}"),
    ("sup2", "\u{00B2}"),
    ("sup3", "\u{00B3}"),
    ("szlig", "\u{00DF}"),
    ("thinsp", "\u{2009}"),
    ("thorn", "\u{00FE}"),
    ("times", "\u{00D7}"),
    ("trade", "\u{2122}"),
    ("uacute", "\u{00FA}"),
    ("uarr", "\u{2191}"),
    ("ucirc", "\u{00FB}"),
    ("ugrave", "\u{00F9}"),
    ("uml", "\u{00A8}"),
    ("uuml", "\u{00FC}"),
    ("yacute", "\u{00FD}"),
    ("yen", "\u{00A5}"),
    ("yuml", "\u{00FF}"),
    ("zwj", "\u{200D}"),
    ("zwnj", "\u{200C}"),
];

/// Legacy named entities allowed without a trailing semicolon.
fn lookup_legacy(name: &str) -> Option<&'static str> {
    match name {
        "amp" | "AMP" => Some("&"),
        "lt" | "LT" => Some("<"),
        "gt" | "GT" => Some(">"),
        "quot" | "QUOT" => Some("\""),
        "nbsp" => Some("\u{00A0}"),
        "copy" | "COPY" => Some("\u{00A9}"),
        "reg" | "REG" => Some("\u{00AE}"),
        _ => None,
    }
}

fn lookup_named(name: &str) -> Option<&'static str> {
    NAMED_ENTITIES
        .binary_search_by_key(&name, |(key, _)| *key)
        .ok()
        .and_then(|idx| NAMED_ENTITIES.get(idx).map(|(_, value)| *value))
}

fn decode_code_point(cp: u32) -> char {
    if cp == 0 || (0xD800..=0xDFFF).contains(&cp) || cp > 0x10_FFFF {
        return '\u{FFFD}';
    }
    if (0x80..=0x9F).contains(&cp)
        && let Ok(index) = usize::try_from(cp - 0x80)
        && let Some(&replacement) = WINDOWS_1252_C1.get(index)
    {
        return replacement;
    }
    char::from_u32(cp).unwrap_or('\u{FFFD}')
}

/// Normalize `\r\n` and `\r` to `\n`, `\0` to `\u{FFFD}`, and optionally
/// decode HTML5 character references.
pub(super) fn normalize_and_decode(input: &str, decode_refs: bool, in_attribute: bool) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut literal_start = 0;

    while let Some(&b) = bytes.get(i) {
        match b {
            b'\r' => {
                if let Some(chunk) = input.get(literal_start..i) {
                    out.push_str(chunk);
                }
                out.push('\n');
                i += 1;
                if bytes.get(i) == Some(&b'\n') {
                    i += 1;
                }
                literal_start = i;
            }
            0 => {
                if let Some(chunk) = input.get(literal_start..i) {
                    out.push_str(chunk);
                }
                out.push('\u{FFFD}');
                i += 1;
                literal_start = i;
            }
            b'&' if decode_refs => {
                if let Some((decoded, consumed)) = parse_reference(input, i, in_attribute) {
                    if let Some(chunk) = input.get(literal_start..i) {
                        out.push_str(chunk);
                    }
                    match decoded {
                        Decoded::Char(ch) => out.push(ch),
                        Decoded::Str(s) => out.push_str(s),
                    }
                    i += consumed;
                    literal_start = i;
                } else {
                    i += 1;
                }
            }
            _ => {
                i += 1;
            }
        }
    }

    if let Some(tail) = input.get(literal_start..) {
        out.push_str(tail);
    }
    out
}

enum Decoded {
    Char(char),
    Str(&'static str),
}

/// Try to parse a character reference starting at `&` at byte offset `start`.
/// Returns `(decoded, total_bytes_consumed)` on match.
fn parse_reference(input: &str, start: usize, in_attribute: bool) -> Option<(Decoded, usize)> {
    let bytes = input.as_bytes();
    let after_amp = start + 1;
    let next = *bytes.get(after_amp)?;

    if next == b'#' {
        let mut cursor = after_amp + 1;
        let is_hex = matches!(bytes.get(cursor), Some(b'x' | b'X'));
        if is_hex {
            cursor += 1;
        }
        let digits_start = cursor;
        let mut value: u32 = 0;
        if is_hex {
            while let Some(&b) = bytes.get(cursor) {
                let Some(digit) = hex_value(b) else {
                    break;
                };
                value = value.saturating_mul(16).saturating_add(digit);
                if value > 0x10_FFFF {
                    value = 0x11_0000;
                }
                cursor += 1;
            }
        } else {
            while let Some(&b) = bytes.get(cursor) {
                if !b.is_ascii_digit() {
                    break;
                }
                let digit = u32::from(b - b'0');
                value = value.saturating_mul(10).saturating_add(digit);
                if value > 0x10_FFFF {
                    value = 0x11_0000;
                }
                cursor += 1;
            }
        }
        if cursor == digits_start {
            return None;
        }
        if bytes.get(cursor) == Some(&b';') {
            cursor += 1;
        }
        return Some((Decoded::Char(decode_code_point(value)), cursor - start));
    }

    if !next.is_ascii_alphabetic() {
        return None;
    }

    let mut cursor = after_amp;
    while let Some(&b) = bytes.get(cursor) {
        if !b.is_ascii_alphanumeric() {
            break;
        }
        cursor += 1;
        if cursor - after_amp > 32 {
            return None;
        }
    }

    let name = input.get(after_amp..cursor)?;
    if bytes.get(cursor) == Some(&b';') {
        let replacement = lookup_named(name)?;
        return Some((Decoded::Str(replacement), cursor + 1 - start));
    }

    // Semicolon-less legacy named reference.
    if in_attribute && bytes.get(cursor) == Some(&b'=') {
        return None;
    }
    let replacement = lookup_legacy(name)?;
    Some((Decoded::Str(replacement), cursor - start))
}

fn hex_value(b: u8) -> Option<u32> {
    match b {
        b'0'..=b'9' => Some(u32::from(b - b'0')),
        b'a'..=b'f' => Some(u32::from(b - b'a' + 10)),
        b'A'..=b'F' => Some(u32::from(b - b'A' + 10)),
        _ => None,
    }
}

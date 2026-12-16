//! Base64 of a login: what a registry's `auth` field and HTTP's basic scheme
//! write a user and a password as.

/// Whether `encoded` is whole base64 of `user:password`, both written: text, with no
/// control character but a line break at its end (`echo` writes one).
pub(super) fn is_login(encoded: &str) -> bool {
    if !encoded.len().is_multiple_of(4) {
        return false;
    }
    let Some(login) = decoded(encoded).and_then(|bytes| String::from_utf8(bytes).ok()) else {
        return false;
    };
    let login = login.trim_end_matches(['\r', '\n']);
    !login.contains(char::is_control)
        && login
            .split_once(':')
            .is_some_and(|(user, password)| !user.is_empty() && !password.is_empty())
}

/// The bytes `encoded` writes in base64.
fn decoded(encoded: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(encoded.len());
    let (mut bits, mut held) = (0_u32, 0_u32);
    for byte in encoded.trim_end_matches('=').bytes() {
        let six = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(six);
        held += 6;
        if held >= 8 {
            held -= 8;
            let [.., byte] = (bits >> held).to_be_bytes();
            bytes.push(byte);
        }
    }
    Some(bytes)
}

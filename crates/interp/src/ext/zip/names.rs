//! The names of entries written without the UTF-8 mark, which libzip takes to
//! be UTF-8 where they can be and code page 437 where they cannot.

use std::borrow::Cow;

/// The characters of the bytes 128 to 255.
const HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";
/// The pictures of the bytes 0 to 31, but for tab, new line and return.
const LOW: &str = "\0☺☻♥♦♣♠•◘\t\n♂♀\r♫☼►◄↕‼¶§▬↨↑↓→←∟↔▲▼";

/// A stored name as UTF-8.
pub fn shown(name: &[u8]) -> Cow<'_, [u8]> {
    let plain = |&b: &u8| b >= 32 || matches!(b, b'\t' | b'\n' | b'\r');
    if name.iter().all(plain) && std::str::from_utf8(name).is_ok() {
        return Cow::Borrowed(name);
    }
    let decoded: String = name
        .iter()
        .filter_map(|&b| match b {
            0..32 => LOW.chars().nth(usize::from(b)),
            32..128 => Some(char::from(b)),
            _ => HIGH.chars().nth(usize::from(b - 128)),
        })
        .collect();
    Cow::Owned(decoded.into_bytes())
}

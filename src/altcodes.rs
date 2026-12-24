//! Windows-style Alt + digits codes, mapped the way they're remembered:
//! a leading zero reads the ANSI page (Windows-1252), a bare code the
//! OEM page (CP437), and anything past 255 lands on the Unicode code
//! point itself. `char_for` answers the char a run types — `None` where
//! a page slot is unmapped or the code is NUL.

/// CP437's low control range drawn as glyphs — the classic chart's
/// first page (Alt+1 ☺, Alt+14 ♫, Alt+26 →). Index 0 is NUL (unused);
/// index 127 is ⌂ (DEL's glyph).
const CP437_LO: [char; 32] = [
    '\u{0}', '☺', '☻', '♥', '♦', '♣', '♠', '•', '◘', '○', '◙', '♂', '♀', '♪', '♫', '☼', '►', '◄', '↕', '‼', '¶', '§', '▬', '↨', '↑', '↓',
    '→', '←', '∟', '↔', '▲', '▼',
];

/// CP437's high half: box drawing, Greek and a few signs — the codes the
/// classic charts list without a leading zero.
const CP437_HI: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', // 128
    'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', 'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '₧', 'ƒ', 'á', 'í', 'ó',
    'ú', 'ñ', 'Ñ', 'ª', 'º', // 160
    '¿', '⌐', '¬', '½', '¼', '¡', '«', '»', '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕', '╣', '║', '╗', '╝', '╜', '╛', '┐', '└', '┴', '┬',
    '├', '─', '┼', '╞', '╟', // 192
    '╚', '╔', '╩', '╦', '╠', '═', '╬', '╧', '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█', '▄', '▌', '▐', '▀', 'α', 'ß', 'Γ',
    'π', 'Σ', 'σ', 'µ', 'τ', // 224
    'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩', '≡', '±', '≥', '≤', '⌠', '⌡', '÷', '≈', '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{00A0}',
];

/// Windows-1252's high byte block: 128–159 carry the page's own chars
/// (the rest of the range reads as Latin-1, same as Unicode).
const CP1252_HI: [Option<char>; 32] = [
    Some('€'),
    None,
    Some('‚'),
    Some('ƒ'),
    Some('„'),
    Some('…'),
    Some('†'),
    Some('‡'),
    Some('ˆ'),
    Some('‰'),
    Some('Š'),
    Some('‹'),
    Some('Œ'),
    None,
    Some('Ž'),
    None,
    None,
    Some('\u{2018}'),
    Some('\u{2019}'),
    Some('\u{201C}'),
    Some('\u{201D}'),
    Some('•'),
    Some('–'),
    Some('—'),
    Some('˜'),
    Some('™'),
    Some('š'),
    Some('›'),
    Some('œ'),
    None,
    Some('ž'),
    Some('Ÿ'),
];

/// The char an altcode run types: `ansi` for a leading-zero code
/// (CP1252), else CP437; past 255 it's the Unicode code point directly.
pub fn char_for(code: u32, ansi: bool) -> Option<char> {
    match code {
        0 => None,
        // Bare codes read CP437 — its control range draws as glyphs.
        1..=31 if !ansi => Some(CP437_LO[code as usize]),
        127 if !ansi => Some('⌂'),
        // Control codes under the ANSI page type nothing.
        1..=31 | 127 => None,
        32..=126 => char::from_u32(code),
        128..=159 if ansi => CP1252_HI[(code - 128) as usize],
        128..=255 if ansi => char::from_u32(code),
        128..=255 => Some(CP437_HI[(code - 128) as usize]),
        _ => char::from_u32(code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leading_zero_reads_the_ansi_page() {
        assert_eq!(char_for(169, true), Some('©'));
        assert_eq!(char_for(128, true), Some('€'));
        assert_eq!(char_for(153, true), Some('™'));
        // Unmapped CP1252 slots type nothing.
        assert_eq!(char_for(129, true), None);
    }

    #[test]
    fn a_bare_code_reads_the_oem_page() {
        assert_eq!(char_for(169, false), Some('⌐'));
        assert_eq!(char_for(65, false), Some('A'));
        // The low control range draws as glyphs, the classic chart.
        assert_eq!(char_for(1, false), Some('☺'));
        assert_eq!(char_for(14, false), Some('♫'));
        assert_eq!(char_for(26, false), Some('→'));
        assert_eq!(char_for(127, false), Some('⌂'));
        // With a leading zero the same codes are controls — nothing typed.
        assert_eq!(char_for(1, true), None);
    }

    #[test]
    fn past_255_is_the_unicode_code_point() {
        assert_eq!(char_for(8364, false), Some('€'));
        assert_eq!(char_for(8364, true), Some('€'));
    }
}

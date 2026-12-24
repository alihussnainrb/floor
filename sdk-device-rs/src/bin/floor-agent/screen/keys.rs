//! Keys by the symbol they type (X11's keysyms, which VNC sends too).

pub const SHIFT_L: u32 = 0xffe1;
pub const SHIFT_R: u32 = 0xffe2;
const ALT_GR: u32 = 0xfe03;
const NUM_LOCK: u32 = 0xff7f;
const CAPS_LOCK: u32 = 0xffe5;
const SHIFT_LOCK: u32 = 0xffe6;

/// Held down while other keys are typed: Shift, Control, Meta, Alt, Super and Hyper.
pub fn is_modifier(symbol: u32) -> bool {
    (0xffe1..=0xffee).contains(&symbol) && !matches!(symbol, CAPS_LOCK | SHIFT_LOCK)
}

/// A letter that Caps Lock changes.
pub fn is_letter(symbol: u32) -> bool {
    char::from_u32(symbol).is_some_and(|c| c.is_ascii_alphabetic())
        || (0xc0..=0xfe).contains(&symbol) && !matches!(symbol, 0xd7 | 0xdf | 0xf7)
}

/// The symbol to type for one that came: the number pad's as the other keys', whatever Num Lock
/// says here. Nothing for the keys that only decided what the symbol is, which is settled.
pub fn plain(symbol: u32) -> Option<u32> {
    Some(match symbol {
        ALT_GR | 0xff7e | NUM_LOCK | CAPS_LOCK | SHIFT_LOCK => return None,
        // Its digits, and * + , - . /
        0xffaa..=0xffb9 => symbol - 0xff80,
        0xff8d => 0xff0d,
        // Home, the arrows, Page Up, Page Down and End.
        0xff95..=0xff9c => symbol - 0xff95 + 0xff50,
        0xff9e => 0xff63,
        0xff9f => 0xffff,
        // The letters and signs of Latin-1, given as Unicode.
        0x0100_0020..=0x0100_00ff => symbol - 0x0100_0000,
        _ => symbol,
    })
}

/// The key of a US keyboard for `symbol`, as Linux numbers keys, and whether it takes Shift.
pub fn on_us_keyboard(symbol: u32) -> Option<(u32, bool)> {
    const ROWS: [(u32, &str, &str); 5] = [
        (2, "1234567890-=", "!@#$%^&*()_+"),
        (16, "qwertyuiop[]", "QWERTYUIOP{}"),
        (30, "asdfghjkl;'`", "ASDFGHJKL:\"~"),
        (43, "\\zxcvbnm,./", "|ZXCVBNM<>?"),
        (57, " ", ""),
    ];
    if let Some(c) = char::from_u32(symbol).filter(char::is_ascii) {
        return ROWS.iter().find_map(|(first, low, high)| {
            let at = |row: &str| row.chars().position(|k| k == c);
            let (at, shift) = match at(low) {
                Some(at) => (at, false),
                None => (at(high)?, true),
            };
            Some((first + at as u32, shift))
        });
    }
    let key = match symbol {
        0xff1b => 1,                       // Escape
        0xff08 => 14,                      // Backspace
        0xff09 => 15,                      // Tab
        0xfe20 => return Some((15, true)), // Shift and Tab
        0xff0d => 28,                      // Enter
        0xffe3 => 29,                      // Control
        SHIFT_L => 42,
        SHIFT_R => 54,
        0xffe9 => 56,                            // Alt
        0xffbe..=0xffc7 => symbol - 0xffbe + 59, // F1 to F10
        0xffc8 | 0xffc9 => symbol - 0xffc8 + 87, // F11 and F12
        0xff14 => 70,                            // Scroll Lock
        0xffe4 => 97,                            // the right Control
        0xff61 => 99,                            // Print Screen
        0xffea => 100,                           // the right Alt
        0xff50 => 102,                           // Home
        0xff52 => 103,                           // up
        0xff55 => 104,                           // Page Up
        0xff51 => 105,                           // left
        0xff53 => 106,                           // right
        0xff57 => 107,                           // End
        0xff54 => 108,                           // down
        0xff56 => 109,                           // Page Down
        0xff63 => 110,                           // Insert
        0xffff => 111,                           // Delete
        0xff13 => 119,                           // Pause
        0xffe7 | 0xffeb => 125,                  // Super
        0xffe8 | 0xffec => 126,                  // the right Super
        0xff67 => 127,                           // Menu
        _ => return None,
    };
    Some((key, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_us_keyboard_has_all_of_ascii() {
        let mut seen = std::collections::HashSet::new();
        for c in ' '..='~' {
            let key = on_us_keyboard(c as u32).unwrap_or_else(|| panic!("no key for {c:?}"));
            assert!(seen.insert(key), "{c:?} has another's key");
        }
        assert_eq!(on_us_keyboard('a' as u32), Some((30, false)));
        assert_eq!(on_us_keyboard('Z' as u32), Some((44, true)));
        assert_eq!(on_us_keyboard('|' as u32), Some((43, true)));
        assert_eq!(on_us_keyboard(0xffc6), Some((67, false)), "F9");
        assert_eq!(on_us_keyboard(0xe9), None);
    }

    #[test]
    fn the_number_pad_types_like_the_rest() {
        assert_eq!(plain(0xffb7), Some('7' as u32));
        assert_eq!(plain(0xffaf), Some('/' as u32));
        assert_eq!(plain(0xff97), Some(0xff52), "up");
        assert_eq!(plain(0xff9c), Some(0xff57), "End");
        assert_eq!(plain(0x0100_00e9), Some(0xe9));
        assert_eq!(plain(0x0100_20ac), Some(0x0100_20ac));
        assert_eq!(plain(CAPS_LOCK), None);
        assert!(is_modifier(SHIFT_L) && !is_modifier(CAPS_LOCK) && !is_modifier('a' as u32));
        assert!(is_letter('q' as u32) && is_letter(0xe9) && !is_letter('1' as u32));
    }
}

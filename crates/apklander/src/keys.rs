// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns Linux key codes into Android ones, by position on a US keyboard, and characters into keys on one.

use kbvm::{Keysym, ModifierMask, syms};

/// Android's `KEYCODE_BACK`.
pub const BACK: u32 = 4;

/// The Android key code for a Linux one (`KEY_*`). The Super keys have none, because they belong to the desktop. Android
/// would start the assistant when one is released, and that pauses music.
pub fn to_android(code: u32) -> Option<u32> {
    const LETTER_ROWS: [(u32, &[u8]); 3] = [(16, b"qwertyuiop"), (30, b"asdfghjkl"), (44, b"zxcvbnm")];
    for (first, letters) in LETTER_ROWS {
        if let Some(letter) = code.checked_sub(first).and_then(|i| letters.get(i as usize)) {
            return Some(29 + u32::from(letter - b'a'));
        }
    }
    Some(match code {
        1 => BACK,                  // Escape. There is no navigation bar, so this is how to go back
        2..=10 => code + 6,         // 1 to 9
        11 => 7,                    // 0
        12 => 69,                   // -
        13 => 70,                   // =
        14 => 67,                   // Backspace
        15 => 61,                   // Tab
        26 => 71,                   // [
        27 => 72,                   // ]
        28 => 66,                   // Enter
        29 => 113,                  // Left Ctrl
        39 => 74,                   // ;
        40 => 75,                   // '
        41 => 68,                   // `
        42 => 59,                   // Left Shift
        43 | 86 => 73,              // Backslash, and the extra key on ISO keyboards
        51 => 55,                   // ,
        52 => 56,                   // .
        53 => 76,                   // /
        54 => 60,                   // Right Shift
        55 => 155,                  // Keypad *
        56 => 57,                   // Left Alt
        57 => 62,                   // Space
        58 => 115,                  // Caps Lock
        59..=68 => code - 59 + 131, // F1 to F10
        69 => 143,                  // Num Lock
        70 => 116,                  // Scroll Lock
        71..=73 => code - 71 + 151, // Keypad 7 to 9
        74 => 156,                  // Keypad -
        75..=77 => code - 75 + 148, // Keypad 4 to 6
        78 => 157,                  // Keypad +
        79..=81 => code - 79 + 145, // Keypad 1 to 3
        82 => 144,                  // Keypad 0
        83 => 158,                  // Keypad .
        87 | 88 => code - 87 + 141, // F11 and F12
        96 => 160,                  // Keypad Enter
        97 => 114,                  // Right Ctrl
        98 => 154,                  // Keypad /
        100 => 58,                  // Right Alt
        102 => 122,                 // Home
        103 => 19,                  // Up
        104 => 92,                  // Page Up
        105 => 21,                  // Left
        106 => 22,                  // Right
        107 => 123,                 // End
        108 => 20,                  // Down
        109 => 93,                  // Page Down
        110 => 124,                 // Insert
        111 => 112,                 // Delete
        127 => 82,                  // Menu
        158 => BACK,                // Back
        163 => 87,                  // Next track
        164 => 85,                  // Play or pause
        165 => 88,                  // Previous track
        _ => return None,
    })
}

/// Whether a Linux key repeats while it is held down.
pub fn repeats(code: u32) -> bool {
    const LOCKS: [u32; 3] = [58, 69, 70];
    const SUPER: [u32; 2] = [125, 126];
    meta_flag(code) == 0 && !LOCKS.contains(&code) && !SUPER.contains(&code)
}

/// The keys that type characters: the first code of each row, and what its keys type without and with Shift.
const CHARACTERS: [(u32, &str, &str); 6] = [
    (2, "1234567890-=", "!@#$%^&*()_+"),
    (16, "qwertyuiop[]", "QWERTYUIOP{}"),
    (30, "asdfghjkl;'`", "ASDFGHJKL:\"~"),
    (43, "\\", "|"),
    (44, "zxcvbnm,./", "ZXCVBNM<>?"),
    (57, " ", ""),
];

/// The key that types a character on a US keyboard, and whether it needs Shift.
pub fn for_character(character: char) -> Option<(u32, bool)> {
    CHARACTERS.iter().find_map(|(first, plain, shifted)| {
        let find = |row: &str| row.chars().position(|c| c == character).map(|index| first + index as u32);
        find(plain).map(|code| (code, false)).or_else(|| find(shifted).map(|code| (code, true)))
    })
}

/// Whether a key types a character on a US keyboard, apart from the keypad.
pub fn is_character(code: u32) -> bool {
    CHARACTERS.iter().any(|(first, plain, _)| (*first..first + plain.len() as u32).contains(&code))
}

/// The key that has a function on a US keyboard, wherever the layout has put that function.
pub fn for_symbol(symbol: Keysym) -> Option<u32> {
    if (syms::F1.0..=syms::F10.0).contains(&symbol.0) {
        return Some(59 + symbol.0 - syms::F1.0);
    }
    Some(match symbol {
        syms::Escape => 1,
        syms::BackSpace => 14,
        syms::Tab | syms::ISO_Left_Tab => 15,
        syms::Return => 28,
        syms::Control_L => 29,
        syms::Shift_L => 42,
        syms::Shift_R => 54,
        syms::Alt_L | syms::Meta_L => 56,
        syms::Caps_Lock => 58,
        syms::Num_Lock => 69,
        syms::Scroll_Lock => 70,
        syms::F11 => 87,
        syms::F12 => 88,
        syms::Control_R => 97,
        syms::Alt_R | syms::Meta_R => 100,
        syms::Home => 102,
        syms::Up => 103,
        syms::Page_Up => 104,
        syms::Left => 105,
        syms::Right => 106,
        syms::End => 107,
        syms::Down => 108,
        syms::Page_Down => 109,
        syms::Insert => 110,
        syms::Delete => 111,
        syms::Super_L => 125,
        syms::Super_R => 126,
        syms::Menu => 127,
        _ => return None,
    })
}

/// Android's flags for a held modifier key, for a Linux key code. There is one for the key and one for its side.
fn meta_flag(code: u32) -> u32 {
    match code {
        42 => 0x1 | 0x40,      // Left Shift
        54 => 0x1 | 0x80,      // Right Shift
        56 => 0x2 | 0x10,      // Left Alt
        100 => 0x2 | 0x20,     // Right Alt
        29 => 0x1000 | 0x2000, // Left Ctrl
        97 => 0x1000 | 0x4000, // Right Ctrl
        _ => 0,
    }
}

/// Android's flags for Shift, if it's needed.
pub fn shift(needed: bool) -> u32 {
    if needed { meta_flag(42) } else { 0 }
}

/// Android's flags while a key is pressed. `modifiers` are those of XKB, which don't say which side was pressed.
pub fn meta(code: u32, modifiers: u32) -> u32 {
    const FLAGS: [(ModifierMask, u32); 5] = [
        (ModifierMask::SHIFT, 0x1 | 0x40),
        (ModifierMask::CONTROL, 0x1000 | 0x2000),
        (ModifierMask::ALT, 0x2 | 0x10),
        (ModifierMask::LOCK, 0x10_0000),
        (ModifierMask::NUM_LOCK, 0x20_0000),
    ];
    // Wayland only counts a modifier after its key was pressed, but Android already then.
    FLAGS
        .iter()
        .filter(|(mask, _)| modifiers & mask.0 != 0)
        .fold(meta_flag(code), |all, (_, flag)| all | flag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_keys() {
        let expected = [
            (30, 29),  // A
            (16, 45),  // Q
            (44, 54),  // Z
            (50, 41),  // M
            (2, 8),    // 1
            (1, BACK), // Escape
            (10, 16),  // 9
            (68, 140), // F10
            (82, 144), // Keypad 0
        ];
        for (linux, android) in expected {
            assert_eq!(to_android(linux), Some(android), "Linux key {linux}");
        }
        assert_eq!(to_android(0), None);
        assert_eq!((to_android(125), to_android(126)), (None, None), "Super");
        assert_eq!(to_android(700), None);
    }

    #[test]
    fn only_repeats_ordinary_keys() {
        assert!(repeats(30) && repeats(14) && repeats(105));
        assert!(!repeats(42) && !repeats(29) && !repeats(58));
    }

    #[test]
    fn combines_modifiers() {
        let (shift, control, caps, num) = (0x1, 0x4, 0x2, 0x10);
        assert_eq!(meta(30, shift | control), 0x1 | 0x40 | 0x1000 | 0x2000);
        assert_eq!(meta(30, caps | num), 0x30_0000);
        assert_eq!(meta(97, 0), 0x1000 | 0x4000);
    }

    #[test]
    fn finds_characters() {
        assert_eq!(for_character('a'), Some((30, false)));
        assert_eq!(for_character('?'), Some((53, true)));
        assert_eq!(for_character('"'), Some((40, true)));
        assert_eq!(for_character('|'), Some((43, true)));
        assert_eq!(for_character('é'), None);
        for code in 0..200 {
            assert!(!is_character(code) || to_android(code).is_some(), "Linux key {code}");
        }
        assert!(is_character(2) && is_character(57) && !is_character(28) && !is_character(1));
    }
}

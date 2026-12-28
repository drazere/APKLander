// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns Linux key codes into Android ones, by position on a US keyboard.

/// Android's `KEYCODE_BACK`.
pub const BACK: u32 = 4;

/// The Android key code for a Linux one (`KEY_*`).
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
        125 => 117,                 // Left Super
        126 => 118,                 // Right Super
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
    meta_flag(code) == 0 && !LOCKS.contains(&code)
}

/// The Android meta flags that a held key adds, for a Linux key code.
fn meta_flag(code: u32) -> u32 {
    match code {
        42 => 0x1 | 0x40,           // Left Shift
        54 => 0x1 | 0x80,           // Right Shift
        56 => 0x2 | 0x10,           // Left Alt
        100 => 0x2 | 0x20,          // Right Alt
        29 => 0x1000 | 0x2000,      // Left Ctrl
        97 => 0x1000 | 0x4000,      // Right Ctrl
        125 => 0x1_0000 | 0x2_0000, // Left Super
        126 => 0x1_0000 | 0x4_0000, // Right Super
        _ => 0,
    }
}

/// The Android meta state while the given keys are held.
pub fn meta(held: impl IntoIterator<Item = u32>, caps_lock: bool, num_lock: bool) -> u32 {
    let locks = if caps_lock { 0x10_0000 } else { 0 } | if num_lock { 0x20_0000 } else { 0 };
    held.into_iter().fold(locks, |state, code| state | meta_flag(code))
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
        assert_eq!(to_android(700), None);
    }

    #[test]
    fn only_repeats_ordinary_keys() {
        assert!(repeats(30) && repeats(14) && repeats(105));
        assert!(!repeats(42) && !repeats(29) && !repeats(58));
    }

    #[test]
    fn combines_modifiers() {
        assert_eq!(meta([42, 29], false, false), 0x1 | 0x40 | 0x1000 | 0x2000);
        assert_eq!(meta([30], true, true), 0x30_0000);
    }
}

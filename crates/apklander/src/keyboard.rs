// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds out what a key press means with the desktop's keyboard layout.
//!
//! Android only knows the US layout. A character that is on a US keyboard becomes the key press that types it there.
//! Any other, such as "é" or "я", is sent as a character, which APKLander's keyboard inside Android types.

use std::collections::HashMap;

use kbvm::{
    Components, GroupIndex, Keycode, Keysym, ModifierMask,
    lookup::LookupTable,
    syms,
    xkb::{
        Context,
        compose::{ComposeTable, FeedResult, State},
        diagnostic::{Diagnostic, DiagnosticHandler, DiagnosticKind},
    },
};

use crate::{
    Result, keys,
    window::{Key, KeyAction},
};

/// Where the rules for accents and the Compose key are, for systems without /usr/share. Set when packaging.
const LOCALES: Option<&str> = option_env!("APKLANDER_XLOCALEDIR");

const SHORTCUT: ModifierMask = ModifierMask(ModifierMask::CONTROL.0 | ModifierMask::ALT.0);

pub struct Keyboard {
    /// `None` until the desktop has sent its layout. Keys then go by their position.
    layout: Option<LookupTable>,
    layout_text: Vec<u8>,
    state: Components,
    compose: Option<(ComposeTable, State)>,
    /// What the keys that are down were sent as. Letting one go has to match that, whatever else changed since.
    held: HashMap<u32, Vec<Key>>,
}

/// Layouts and rules often mention keys that don't exist, which is fine.
struct Ignore;

impl DiagnosticHandler for Ignore {
    fn filter(&self, _: DiagnosticKind, _: bool) -> bool {
        false
    }

    fn handle(&mut self, _: Diagnostic) {}
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            layout: None,
            layout_text: Vec::new(),
            state: Components::default(),
            compose: compose_rules().map(with_state),
            held: HashMap::new(),
        }
    }
}

impl Keyboard {
    /// `text` is a keymap in the format of XKB.
    pub fn set_layout(&mut self, text: Vec<u8>) -> Result<()> {
        // Some desktops send the same one again and again.
        if self.layout.is_none() || self.layout_text != text {
            let context = Context::builder().build();
            let keymap = context
                .keymap_from_bytes(Ignore, None, text.strip_suffix(b"\0").unwrap_or(&text))
                .map_err(|e| format!("can't read the desktop's keyboard layout: {e}"))?;
            self.layout = Some(keymap.to_builder().build_lookup_table());
            self.layout_text = text;
        }
        Ok(())
    }

    pub fn set_modifiers(&mut self, pressed: u32, latched: u32, locked: u32, group: u32) {
        self.state.mods_pressed = ModifierMask(pressed);
        self.state.mods_latched = ModifierMask(latched);
        self.state.mods_locked = ModifierMask(locked);
        self.state.group_locked = GroupIndex(group);
        self.state.update_effective();
    }

    /// `code` is a Linux input event code.
    pub fn repeats(&self, code: u32) -> bool {
        match &self.layout {
            Some(layout) => layout.repeats(Keycode::from_evdev(code)),
            None => keys::repeats(code),
        }
    }

    /// Usually one key, but a key can also mean nothing, or type several characters.
    pub fn key(&mut self, code: u32, action: KeyAction) -> Vec<Key> {
        match action {
            KeyAction::Press => {
                let keys = self.meaning(code);
                self.held.insert(code, keys.clone());
                keys
            }
            KeyAction::Repeat => self.held.get(&code).cloned().unwrap_or_default(),
            KeyAction::Release => self.held.remove(&code).map(can_be_released).unwrap_or_default(),
        }
    }

    /// The desktop doesn't say when keys are released after another window got the keyboard.
    pub fn release_all(&mut self) -> Vec<Key> {
        if let Some((rules, state)) = &mut self.compose {
            *state = rules.create_state();
        }
        self.held.drain().flat_map(|(_, keys)| can_be_released(keys)).collect()
    }

    fn meaning(&mut self, code: u32) -> Vec<Key> {
        if self.state.mods.0 & ModifierMask::SUPER.0 != 0 {
            // A shortcut of the desktop, even if it doesn't use this one.
            return Vec::new();
        }
        let Some(layout) = &self.layout else {
            return self.press(code).into_iter().collect();
        };
        let keycode = Keycode::from_evdev(code);
        let lookup = layout.lookup(self.state.group, self.state.mods, keycode).with_ctrl_transform(false);
        let is_shortcut = lookup.remaining_mods().0 & SHORTCUT.0 != 0;
        let symbols: Vec<_> = lookup.into_iter().map(|props| (props.keysym(), props.char())).collect();
        if is_shortcut && let Some(letter) = self.shortcut_letter(layout, keycode) {
            return self.press(letter).into_iter().collect();
        }
        if symbols.is_empty() && !keys::is_character(code) {
            return self.press(code).into_iter().collect();
        }

        let mut keys = Vec::new();
        for (symbol, character) in symbols {
            let composed = match &mut self.compose {
                Some((rules, state)) if !is_shortcut => rules.feed(state, symbol),
                _ => None,
            };
            match composed {
                Some(FeedResult::Composed { string: Some(text), .. }) => {
                    keys.extend(text.chars().map(type_character))
                }
                Some(FeedResult::Composed { keysym, .. }) => {
                    keys.extend(keysym.and_then(|symbol| symbol.char()).map(type_character))
                }
                Some(FeedResult::Pending | FeedResult::Aborted) => {}
                None => keys.extend(self.symbol(code, symbol, character, is_shortcut)),
            }
        }
        keys
    }

    /// The key for Ctrl+C is the one that types a "c". Layouts without Latin letters use those of another layout that is
    /// set up as well.
    fn shortcut_letter(&self, layout: &LookupTable, keycode: Keycode) -> Option<u32> {
        let groups = [self.state.group].into_iter().chain((0..4).map(GroupIndex));
        groups
            .filter_map(|group| layout.lookup(group, ModifierMask::NONE, keycode).into_iter().next()?.char())
            .find_map(|character| keys::for_character(character).filter(|(_, shift)| !shift))
            .map(|(code, _)| code)
    }

    fn symbol(&self, code: u32, symbol: Keysym, character: Option<char>, is_shortcut: bool) -> Option<Key> {
        if let Some(code) = keys::for_symbol(symbol) {
            return self.press(code);
        }
        match character.filter(|c| !c.is_control()) {
            // Android has key codes of their own for these. Only the decimal key differs between layouts.
            Some(character) if symbol.is_keypad() && character != ',' => self.press(code),
            Some(_) if is_shortcut => self.press(code),
            Some(character) => Some(type_character(character)),
            // Such as media keys. What would be a letter on a US keyboard has been given another purpose.
            None if !symbol.is_modifier() && !keys::is_character(code) && symbol != syms::VoidSymbol => {
                self.press(code)
            }
            None => None,
        }
    }

    /// The key at a position on a US keyboard, with the modifiers that are held.
    fn press(&self, code: u32) -> Option<Key> {
        let code_in_android = keys::to_android(code)?;
        Some(Key::Code { code: code_in_android, meta: keys::meta(code, self.state.mods.0) })
    }
}

fn type_character(character: char) -> Key {
    let key = keys::for_character(character).and_then(|(code, shift)| {
        Some(Key::Code { code: keys::to_android(code)?, meta: keys::shift(shift) })
    });
    key.unwrap_or(Key::Character(character))
}

fn can_be_released(mut keys: Vec<Key>) -> Vec<Key> {
    keys.retain(|key| matches!(key, Key::Code { .. }));
    keys
}

/// Accents that wait for the next letter, and the Compose key.
fn compose_rules() -> Option<ComposeTable> {
    let get = |name: &str| {
        std::env::var(name).ok().or_else(|| LOCALES.filter(|_| name == "XLOCALEDIR").map(Into::into))
    };
    let mut builder = Context::builder();
    builder.environment_accessor(get);
    let context = builder.build();
    let mut table = context.compose_table_builder();
    // Without a language, the rules would be from before Unicode.
    if !context.locale().to_ascii_lowercase().contains("utf") {
        table.locale("en_US.UTF-8");
    }
    table.build(Ignore)
}

fn with_state(rules: ComposeTable) -> (ComposeTable, State) {
    let state = rules.create_state();
    (rules, state)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIFT: u32 = 0x41;
    const CONTROL: u32 = 0x3000;

    // Bits of XKB's modifiers.
    const HELD_SHIFT: u32 = 1;
    const HELD_CONTROL: u32 = 1 << 2;
    const HELD_ALTGR: u32 = 1 << 7;

    /// Some keys of the German layout, and of the Russian one as a second layout.
    const LAYOUT: &str = r#"xkb_keymap {
        xkb_keycodes {
            <ESC> = 9; <AE07> = 16; <AD01> = 24; <AD06> = 29; <AD11> = 34; <RTRN> = 36; <LCTL> = 37; <AC01> = 38;
            <AC10> = 47; <LFSH> = 50; <AB10> = 61; <CAPS> = 66; <KPDL> = 91; <RALT> = 108; <LEFT> = 113; <AE12> = 21;
        };
        xkb_types {
            type "ONE_LEVEL" { modifiers = none; };
            type "TWO_LEVEL" { modifiers = Shift; map[Shift] = Level2; };
            type "ALPHABETIC" { modifiers = Shift+Lock; map[Shift] = Level2; map[Lock] = Level2; };
            type "ALTGR" { modifiers = Shift+Mod5; map[Shift] = Level2; map[Mod5] = Level3; };
        };
        xkb_compat {};
        xkb_symbols {
            key <ESC> { [Escape] };
            key <AE07> { type = "ALTGR", [7, slash, braceleft] };
            key <AD01> { type[Group1] = "ALTGR", [q, Q, at], [Cyrillic_shorti, Cyrillic_SHORTI] };
            key <AD06> { type = "ALPHABETIC", [z, Z], [Cyrillic_en, Cyrillic_EN] };
            key <AD11> { type = "ALPHABETIC", [udiaeresis, Udiaeresis] };
            key <RTRN> { [Return] };
            key <LCTL> { [Control_L] };
            key <AC01> { type = "ALPHABETIC", [a, A], [Cyrillic_ef, Cyrillic_EF] };
            key <LFSH> { [Shift_L] };
            key <AB10> { type = "TWO_LEVEL", [minus, underscore] };
            key <CAPS> { [BackSpace] };
            key <KPDL> { [KP_Separator] };
            key <RALT> { [ISO_Level3_Shift] };
            key <LEFT> { [Left] };
            key <AE12> { type = "TWO_LEVEL", [dead_acute, dead_grave] };
            key <AC10> { [e] };
        };
    };"#;

    fn keyboard() -> Keyboard {
        let context = Context::builder().build();
        let mut rules = context.compose_table_builder();
        rules.buffer("<dead_acute> <e> : \"é\"\n<dead_acute> <a> : \"á\"");
        let mut keyboard = Keyboard { compose: rules.build(Ignore).map(with_state), ..Keyboard::default() };
        assert!(keyboard.compose.is_some());
        keyboard.set_layout(LAYOUT.into()).unwrap();
        keyboard
    }

    fn code(code: u32, meta: u32) -> Vec<Key> {
        vec![Key::Code { code, meta }]
    }

    fn press(keyboard: &mut Keyboard, code: u32) -> Vec<Key> {
        keyboard.key(code, KeyAction::Press)
    }

    #[test]
    fn characters_become_keys_of_a_us_keyboard() {
        let mut keyboard = keyboard();
        assert_eq!(press(&mut keyboard, 21), code(54, 0), "z is where y is on a US keyboard");
        assert_eq!(press(&mut keyboard, 53), code(69, 0), "-");
        keyboard.set_modifiers(HELD_SHIFT, 0, 0, 0);
        assert_eq!(press(&mut keyboard, 21), code(54, SHIFT), "Z");
        assert_eq!(press(&mut keyboard, 8), code(76, 0), "/ doesn't need Shift on a US keyboard");
        keyboard.set_modifiers(HELD_ALTGR, 0, 0, 0);
        assert_eq!(press(&mut keyboard, 16), code(9, SHIFT), "@ needs it");
        keyboard.set_modifiers(0, 0, 2, 0);
        assert_eq!(press(&mut keyboard, 30), code(29, SHIFT), "A with Caps Lock");
    }

    #[test]
    fn other_characters_stay_characters() {
        let mut keyboard = keyboard();
        assert_eq!(press(&mut keyboard, 26), [Key::Character('ü')]);
        assert_eq!(keyboard.key(26, KeyAction::Repeat), [Key::Character('ü')]);
        assert_eq!(keyboard.key(26, KeyAction::Release), []);
        keyboard.set_modifiers(0, 0, 0, 1);
        assert_eq!(press(&mut keyboard, 30), [Key::Character('ф')]);
    }

    #[test]
    fn accents_wait_for_their_letter() {
        let mut keyboard = keyboard();
        assert_eq!(press(&mut keyboard, 13), []);
        assert_eq!(press(&mut keyboard, 39), [Key::Character('é')]);
        assert_eq!(press(&mut keyboard, 39), code(33, 0), "e");
        press(&mut keyboard, 13);
        keyboard.release_all();
        assert_eq!(press(&mut keyboard, 39), code(33, 0), "e, after the window lost the keyboard");
    }

    #[test]
    fn shortcuts_use_latin_letters() {
        let mut keyboard = keyboard();
        keyboard.set_modifiers(HELD_CONTROL, 0, 0, 0);
        assert_eq!(press(&mut keyboard, 21), code(54, CONTROL), "Ctrl+Z");
        assert_eq!(press(&mut keyboard, 26), code(71, CONTROL), "no Latin letter, so its position");
        keyboard.set_modifiers(HELD_CONTROL | HELD_SHIFT, 0, 0, 1);
        assert_eq!(
            press(&mut keyboard, 30),
            code(29, CONTROL | SHIFT),
            "Ctrl+Shift+A with the Russian layout"
        );
        assert_eq!(press(&mut keyboard, 105), code(21, CONTROL | SHIFT), "Ctrl+Shift+Left");
    }

    #[test]
    fn keys_do_what_the_layout_says() {
        let mut keyboard = keyboard();
        assert_eq!(press(&mut keyboard, 58), code(67, 0), "Caps Lock is a second Backspace");
        assert_eq!(press(&mut keyboard, 1), code(keys::BACK, 0));
        assert_eq!(press(&mut keyboard, 42), code(59, SHIFT));
        assert_eq!(press(&mut keyboard, 100), [], "AltGr only chooses characters");
        assert_eq!(press(&mut keyboard, 83), code(55, 0), "the comma of the German keypad");
        assert_eq!(press(&mut keyboard, 164), code(85, 0), "media keys that the layout doesn't know");
    }

    #[test]
    fn keys_are_released_as_they_were_pressed() {
        let mut keyboard = keyboard();
        keyboard.set_modifiers(HELD_SHIFT, 0, 0, 0);
        press(&mut keyboard, 8);
        keyboard.set_modifiers(0, 0, 0, 0);
        assert_eq!(keyboard.key(8, KeyAction::Release), code(76, 0), "/, although it would be 7 now");
        press(&mut keyboard, 30);
        press(&mut keyboard, 26);
        assert_eq!(keyboard.release_all(), code(29, 0));
        assert_eq!(keyboard.key(30, KeyAction::Release), []);
    }

    #[test]
    fn super_belongs_to_the_desktop() {
        let mut keyboard = keyboard();
        assert_eq!(press(&mut keyboard, 125), []);
        keyboard.set_modifiers(ModifierMask::SUPER.0, 0, 0, 0);
        assert_eq!(press(&mut keyboard, 39), []);
        keyboard.set_modifiers(0, 0, 0, 0);
        assert_eq!(press(&mut keyboard, 39), code(33, 0));
    }

    #[test]
    fn works_without_a_layout() {
        let mut keyboard = Keyboard::default();
        assert_eq!(press(&mut keyboard, 30), code(29, 0));
        assert!(keyboard.set_layout(b"nonsense".to_vec()).is_err());
        assert_eq!(keyboard.key(30, KeyAction::Release), code(29, 0));
    }
}

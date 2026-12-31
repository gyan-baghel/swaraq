//! Keyboard logic that does not touch the operating system, so it is unit-tested on every platform
//! even though only the Windows backend uses it.
//!
//! * [`Trigger::parse`] reads the shortcut syntax of `config.toml` (`CTRL+ALT+space`).
//! * [`ChordTracker`] turns raw key-down and key-up events into "chord activated / deactivated"
//!   events and says which keys to swallow, which is the whole behaviour of the low-level keyboard
//!   hook.
//! * [`text_strokes`] turns text into the keystrokes that type it.
//!
//! Key codes are Windows virtual-key codes, written out here as plain numbers so this file needs no
//! Windows headers.

use crate::platform::Hotkey;
use std::collections::HashSet;

pub const VK_BACK: u32 = 0x08;
pub const VK_TAB: u32 = 0x09;
pub const VK_RETURN: u32 = 0x0D;
pub const VK_SHIFT: u32 = 0x10;
pub const VK_CONTROL: u32 = 0x11;
pub const VK_MENU: u32 = 0x12; // Alt
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_SPACE: u32 = 0x20;
pub const VK_PRIOR: u32 = 0x21; // Page Up
pub const VK_NEXT: u32 = 0x22; // Page Down
pub const VK_END: u32 = 0x23;
pub const VK_HOME: u32 = 0x24;
pub const VK_LEFT: u32 = 0x25;
pub const VK_UP: u32 = 0x26;
pub const VK_RIGHT: u32 = 0x27;
pub const VK_DOWN: u32 = 0x28;
pub const VK_INSERT: u32 = 0x2D;
pub const VK_DELETE: u32 = 0x2E;
pub const VK_LWIN: u32 = 0x5B;
pub const VK_RWIN: u32 = 0x5C;
pub const VK_F1: u32 = 0x70;
pub const VK_F24: u32 = 0x87;
pub const VK_LSHIFT: u32 = 0xA0;
pub const VK_RSHIFT: u32 = 0xA1;
pub const VK_LCONTROL: u32 = 0xA2;
pub const VK_RCONTROL: u32 = 0xA3;
pub const VK_LMENU: u32 = 0xA4;
pub const VK_RMENU: u32 = 0xA5;

/// The modifier keys, as a small bit set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const NONE: Modifiers = Modifiers(0);
    pub const CTRL: Modifiers = Modifiers(1);
    pub const ALT: Modifiers = Modifiers(2);
    pub const SHIFT: Modifiers = Modifiers(4);
    pub const WIN: Modifiers = Modifiers(8);

    pub fn contains(self, other: Modifiers) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn with(self, other: Modifiers) -> Modifiers {
        Modifiers(self.0 | other.0)
    }

    pub fn without(self, other: Modifiers) -> Modifiers {
        Modifiers(self.0 & !other.0)
    }

    /// Which modifier a virtual-key code is, if it is one. Left and right keys count the same.
    pub fn of_key(vk: u32) -> Option<Modifiers> {
        match vk {
            VK_SHIFT | VK_LSHIFT | VK_RSHIFT => Some(Self::SHIFT),
            VK_CONTROL | VK_LCONTROL | VK_RCONTROL => Some(Self::CTRL),
            VK_MENU | VK_LMENU | VK_RMENU => Some(Self::ALT),
            VK_LWIN | VK_RWIN => Some(Self::WIN),
            _ => None,
        }
    }
}

/// A shortcut: some modifiers held, and one other key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Trigger {
    pub modifiers: Modifiers,
    pub key: u32,
}

impl Trigger {
    /// Parse `CTRL+ALT+space`. Modifiers: ctrl/control, alt, shift, win/super/meta. Keys: a letter,
    /// a digit, `F1`..`F24`, or a name such as `space`, `escape`, `enter`, `tab`, `backspace`,
    /// `delete`, `insert`, `home`, `end`, `pageup`, `pagedown` and the arrows. Case does not matter.
    pub fn parse(text: &str) -> Result<Trigger, String> {
        let mut modifiers = Modifiers::NONE;
        let mut key = None;
        for part in text.split('+').map(str::trim) {
            if part.is_empty() {
                return Err(format!("`{text}` has an empty part"));
            }
            let lower = part.to_ascii_lowercase();
            let modifier = match lower.as_str() {
                "ctrl" | "control" => Some(Modifiers::CTRL),
                "alt" => Some(Modifiers::ALT),
                "shift" => Some(Modifiers::SHIFT),
                "win" | "super" | "meta" | "logo" => Some(Modifiers::WIN),
                _ => None,
            };
            match modifier {
                Some(m) => modifiers = modifiers.with(m),
                None => {
                    if key.is_some() {
                        return Err(format!("`{text}` has more than one key"));
                    }
                    key = Some(
                        key_code(&lower)
                            .ok_or_else(|| format!("unknown key `{part}` in `{text}`"))?,
                    );
                }
            }
        }
        let key = key.ok_or_else(|| format!("`{text}` has no key, only modifiers"))?;
        if modifiers == Modifiers::NONE && !(VK_F1..=VK_F24).contains(&key) {
            // A bare letter or space would be stolen from every application.
            return Err(format!(
                "`{text}` needs at least one modifier (only function keys may stand alone)"
            ));
        }
        Ok(Trigger { modifiers, key })
    }

    /// For showing to the user, e.g. `Ctrl+Alt+Space`.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        for (m, name) in [
            (Modifiers::CTRL, "Ctrl"),
            (Modifiers::ALT, "Alt"),
            (Modifiers::SHIFT, "Shift"),
            (Modifiers::WIN, "Win"),
        ] {
            if self.modifiers.contains(m) {
                parts.push(name.to_owned());
            }
        }
        parts.push(key_name(self.key));
        parts.join("+")
    }
}

fn key_code(lower: &str) -> Option<u32> {
    let named = match lower {
        "space" => Some(VK_SPACE),
        "escape" | "esc" => Some(VK_ESCAPE),
        "enter" | "return" => Some(VK_RETURN),
        "tab" => Some(VK_TAB),
        "backspace" => Some(VK_BACK),
        "delete" | "del" => Some(VK_DELETE),
        "insert" | "ins" => Some(VK_INSERT),
        "home" => Some(VK_HOME),
        "end" => Some(VK_END),
        "pageup" => Some(VK_PRIOR),
        "pagedown" => Some(VK_NEXT),
        "left" => Some(VK_LEFT),
        "right" => Some(VK_RIGHT),
        "up" => Some(VK_UP),
        "down" => Some(VK_DOWN),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    let mut chars = lower.chars();
    if let (Some(c), None) = (chars.next(), chars.clone().next()) {
        // Windows uses the upper-case ASCII code for letters and the digit itself for digits.
        if c.is_ascii_lowercase() {
            return Some(c.to_ascii_uppercase() as u32);
        }
        if c.is_ascii_digit() {
            return Some(c as u32);
        }
        return None;
    }
    let number: u32 = lower.strip_prefix('f')?.parse().ok()?;
    (1..=24).contains(&number).then(|| VK_F1 + number - 1)
}

fn key_name(vk: u32) -> String {
    match vk {
        VK_SPACE => "Space".into(),
        VK_ESCAPE => "Escape".into(),
        VK_RETURN => "Enter".into(),
        VK_TAB => "Tab".into(),
        VK_BACK => "Backspace".into(),
        VK_DELETE => "Delete".into(),
        VK_INSERT => "Insert".into(),
        VK_HOME => "Home".into(),
        VK_END => "End".into(),
        VK_PRIOR => "PageUp".into(),
        VK_NEXT => "PageDown".into(),
        VK_LEFT => "Left".into(),
        VK_RIGHT => "Right".into(),
        VK_UP => "Up".into(),
        VK_DOWN => "Down".into(),
        VK_F1..=VK_F24 => format!("F{}", vk - VK_F1 + 1),
        _ => char::from_u32(vk).map_or_else(|| format!("0x{vk:02X}"), |c| c.to_string()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Activated,
    Deactivated,
}

/// What the keyboard hook should do with one key event.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Do not pass this event to the application.
    pub swallow: bool,
    pub events: Vec<(Hotkey, Phase)>,
}

#[derive(Debug)]
struct Active {
    hotkey: Hotkey,
    trigger: Trigger,
}

/// Follows the physical keyboard and recognises the chords.
///
/// * A chord starts when its key goes down while the held modifiers are **exactly** its modifiers,
///   so `Ctrl+Alt+Space` and `Ctrl+Alt+Shift+Space` can both exist.
/// * Key repeat while it is held reports `Activated` again (the daemon ignores repeats).
/// * It ends when the main key goes up **or** a required modifier goes up, whichever is first. On
///   Windows the release is always reported, unlike on GNOME.
/// * The main key is swallowed from press to release, so a held `Space` types no spaces. The
///   modifiers are never swallowed.
#[derive(Debug)]
pub struct ChordTracker {
    bindings: Vec<(Hotkey, Trigger)>,
    held: Modifiers,
    active: Vec<Active>,
    /// Keys whose press was swallowed and whose repeats and release must be too.
    swallowed: HashSet<u32>,
}

impl ChordTracker {
    pub fn new(bindings: Vec<(Hotkey, Trigger)>) -> Self {
        Self {
            bindings,
            held: Modifiers::NONE,
            active: Vec::new(),
            swallowed: HashSet::new(),
        }
    }

    pub fn on_key(&mut self, vk: u32, down: bool) -> Outcome {
        match (Modifiers::of_key(vk), down) {
            (Some(modifier), true) => {
                self.held = self.held.with(modifier);
                Outcome::default()
            }
            (Some(modifier), false) => {
                self.held = self.held.without(modifier);
                let mut events = Vec::new();
                let held = self.held;
                self.active.retain(|a| {
                    if held.contains(a.trigger.modifiers) {
                        true
                    } else {
                        events.push((a.hotkey, Phase::Deactivated));
                        false
                    }
                });
                Outcome {
                    swallow: false,
                    events,
                }
            }
            (None, true) => self.key_down(vk),
            (None, false) => self.key_up(vk),
        }
    }

    fn key_down(&mut self, vk: u32) -> Outcome {
        if let Some(active) = self.active.iter().find(|a| a.trigger.key == vk) {
            return Outcome {
                swallow: true,
                events: vec![(active.hotkey, Phase::Activated)],
            };
        }
        if self.swallowed.contains(&vk) {
            // Repeats of a key whose chord already ended (the modifiers came up first).
            return Outcome {
                swallow: true,
                events: Vec::new(),
            };
        }
        let held = self.held;
        let found = self
            .bindings
            .iter()
            .find(|(_, t)| t.key == vk && t.modifiers == held);
        match found {
            Some(&(hotkey, trigger)) => {
                self.active.push(Active { hotkey, trigger });
                self.swallowed.insert(vk);
                Outcome {
                    swallow: true,
                    events: vec![(hotkey, Phase::Activated)],
                }
            }
            None => Outcome::default(),
        }
    }

    fn key_up(&mut self, vk: u32) -> Outcome {
        let swallow = self.swallowed.remove(&vk);
        let mut events = Vec::new();
        self.active.retain(|a| {
            if a.trigger.key == vk {
                events.push((a.hotkey, Phase::Deactivated));
                false
            } else {
                true
            }
        });
        Outcome { swallow, events }
    }
}

/// One keystroke of typed text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stroke {
    /// A UTF-16 code unit, typed as a Unicode character without any keyboard layout.
    Unit(u16),
    /// The Enter key, for a line break.
    Enter,
    /// The Tab key.
    Tab,
}

/// The keystrokes that type `text`. Characters outside the basic plane become two units (a
/// surrogate pair), which Windows reassembles. Other control characters are dropped: they are not
/// something a person dictates, and typing them could trigger shortcuts.
pub fn text_strokes(text: &str) -> Vec<Stroke> {
    let mut strokes = Vec::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                strokes.push(Stroke::Enter);
            }
            '\n' => strokes.push(Stroke::Enter),
            '\t' => strokes.push(Stroke::Tab),
            c if c.is_control() => {}
            c => {
                let mut buffer = [0u16; 2];
                strokes.extend(c.encode_utf16(&mut buffer).iter().map(|u| Stroke::Unit(*u)));
            }
        }
    }
    strokes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Trigger {
        Trigger::parse(text).unwrap()
    }

    #[test]
    fn the_default_shortcuts_parse() {
        assert_eq!(
            parse("CTRL+ALT+space"),
            Trigger {
                modifiers: Modifiers::CTRL.with(Modifiers::ALT),
                key: VK_SPACE
            }
        );
        assert!(
            parse("CTRL+ALT+SHIFT+space")
                .modifiers
                .contains(Modifiers::SHIFT)
        );
        assert_eq!(parse("CTRL+ALT+Escape").key, VK_ESCAPE);
        assert_eq!(parse("CTRL+ALT+L").key, 'L' as u32);
    }

    #[test]
    fn case_spacing_and_aliases_do_not_matter() {
        assert_eq!(parse(" control + alt + SPACE "), parse("ctrl+alt+space"));
        assert_eq!(parse("super+Esc"), parse("win+escape"));
        assert_eq!(parse("ctrl+9").key, '9' as u32);
        assert_eq!(parse("ctrl+F12").key, VK_F1 + 11);
    }

    #[test]
    fn mistakes_are_explained() {
        for bad in [
            "",
            "ctrl+",
            "ctrl+alt",
            "ctrl+a+b",
            "ctrl+banana",
            "space",
            "a",
            "ctrl+F25",
            "ctrl+F0",
        ] {
            assert!(Trigger::parse(bad).is_err(), "{bad:?}");
        }
        assert!(
            Trigger::parse("F9").is_ok(),
            "a function key may stand alone"
        );
    }

    #[test]
    fn shortcuts_are_described_for_people() {
        assert_eq!(parse("alt+ctrl+space").describe(), "Ctrl+Alt+Space");
        assert_eq!(parse("shift+win+f5").describe(), "Shift+Win+F5");
        assert_eq!(parse("ctrl+alt+l").describe(), "Ctrl+Alt+L");
    }

    fn tracker() -> ChordTracker {
        ChordTracker::new(vec![
            (Hotkey::Talk, parse("ctrl+alt+space")),
            (Hotkey::TalkTerminal, parse("ctrl+alt+shift+space")),
            (Hotkey::Cancel, parse("ctrl+alt+escape")),
        ])
    }

    fn press_modifiers(t: &mut ChordTracker, keys: &[u32]) {
        for k in keys {
            assert_eq!(t.on_key(*k, true), Outcome::default());
        }
    }

    #[test]
    fn hold_and_release() {
        let mut t = tracker();
        press_modifiers(&mut t, &[VK_LCONTROL, VK_LMENU]);
        let down = t.on_key(VK_SPACE, true);
        assert!(down.swallow);
        assert_eq!(down.events, vec![(Hotkey::Talk, Phase::Activated)]);
        let up = t.on_key(VK_SPACE, false);
        assert!(
            up.swallow,
            "the release of a swallowed key is swallowed too"
        );
        assert_eq!(up.events, vec![(Hotkey::Talk, Phase::Deactivated)]);
        // Releasing the modifiers afterwards reports nothing more.
        assert_eq!(t.on_key(VK_LMENU, false), Outcome::default());
        assert_eq!(t.on_key(VK_LCONTROL, false), Outcome::default());
    }

    #[test]
    fn key_repeat_reports_activated_and_stays_swallowed() {
        let mut t = tracker();
        press_modifiers(&mut t, &[VK_LCONTROL, VK_LMENU]);
        t.on_key(VK_SPACE, true);
        for _ in 0..3 {
            let repeat = t.on_key(VK_SPACE, true);
            assert!(repeat.swallow);
            assert_eq!(repeat.events, vec![(Hotkey::Talk, Phase::Activated)]);
        }
    }

    #[test]
    fn releasing_a_modifier_first_ends_the_chord_and_the_rest_stays_quiet() {
        let mut t = tracker();
        press_modifiers(&mut t, &[VK_LCONTROL, VK_LMENU]);
        t.on_key(VK_SPACE, true);
        let released = t.on_key(VK_LMENU, false);
        assert!(!released.swallow, "modifiers are never swallowed");
        assert_eq!(released.events, vec![(Hotkey::Talk, Phase::Deactivated)]);
        // Space is still down and repeating: swallowed, but it starts nothing.
        let repeat = t.on_key(VK_SPACE, true);
        assert!(repeat.swallow);
        assert!(repeat.events.is_empty());
        // Its release is swallowed once, and does not report a second Deactivated.
        let up = t.on_key(VK_SPACE, false);
        assert!(up.swallow);
        assert!(up.events.is_empty());
        // After that Space is an ordinary key again.
        assert_eq!(t.on_key(VK_SPACE, true), Outcome::default());
    }

    #[test]
    fn the_exact_modifiers_choose_the_shortcut() {
        let mut t = tracker();
        press_modifiers(&mut t, &[VK_LCONTROL, VK_LMENU, VK_LSHIFT]);
        let down = t.on_key(VK_SPACE, true);
        assert_eq!(down.events, vec![(Hotkey::TalkTerminal, Phase::Activated)]);
    }

    #[test]
    fn extra_or_missing_modifiers_pass_the_key_through() {
        let mut t = tracker();
        assert_eq!(t.on_key(VK_SPACE, true), Outcome::default());
        t.on_key(VK_SPACE, false);
        press_modifiers(&mut t, &[VK_LCONTROL]);
        assert_eq!(t.on_key(VK_SPACE, true), Outcome::default());
        t.on_key(VK_SPACE, false);
        press_modifiers(&mut t, &[VK_LMENU, VK_LWIN]);
        assert_eq!(t.on_key(VK_SPACE, true), Outcome::default());
    }

    #[test]
    fn unrelated_keys_are_never_touched() {
        let mut t = tracker();
        press_modifiers(&mut t, &[VK_LCONTROL, VK_LMENU]);
        assert_eq!(t.on_key('A' as u32, true), Outcome::default());
        assert_eq!(t.on_key('A' as u32, false), Outcome::default());
    }

    #[test]
    fn cancel_works_while_talk_is_held() {
        let mut t = tracker();
        press_modifiers(&mut t, &[VK_LCONTROL, VK_LMENU]);
        t.on_key(VK_SPACE, true);
        let cancel = t.on_key(VK_ESCAPE, true);
        assert_eq!(cancel.events, vec![(Hotkey::Cancel, Phase::Activated)]);
        assert_eq!(
            t.on_key(VK_ESCAPE, false).events,
            vec![(Hotkey::Cancel, Phase::Deactivated)]
        );
        // Talk is still held.
        assert_eq!(
            t.on_key(VK_SPACE, true).events,
            vec![(Hotkey::Talk, Phase::Activated)]
        );
    }

    #[test]
    fn releasing_a_shared_modifier_ends_every_chord() {
        let mut t = tracker();
        press_modifiers(&mut t, &[VK_LCONTROL, VK_LMENU]);
        t.on_key(VK_SPACE, true);
        t.on_key(VK_ESCAPE, true);
        let mut events = t.on_key(VK_LCONTROL, false).events;
        events.sort_by_key(|(h, _)| *h as u8);
        assert_eq!(
            events,
            vec![
                (Hotkey::Talk, Phase::Deactivated),
                (Hotkey::Cancel, Phase::Deactivated)
            ]
        );
    }

    #[test]
    fn left_and_right_modifiers_count_alike() {
        let mut t = tracker();
        press_modifiers(&mut t, &[VK_RCONTROL, VK_RMENU]);
        assert_eq!(
            t.on_key(VK_SPACE, true).events,
            vec![(Hotkey::Talk, Phase::Activated)]
        );
    }

    #[test]
    fn plain_text_is_one_unit_per_character() {
        assert_eq!(
            text_strokes("ab"),
            vec![Stroke::Unit('a' as u16), Stroke::Unit('b' as u16)]
        );
    }

    #[test]
    fn devanagari_and_urdu_are_single_units() {
        let strokes = text_strokes("नमस्ते اردو");
        assert_eq!(strokes.len(), "नमस्ते اردو".chars().count());
        assert_eq!(strokes[0], Stroke::Unit(0x0928));
    }

    #[test]
    fn characters_beyond_the_basic_plane_become_surrogate_pairs() {
        assert_eq!(
            text_strokes("😀"),
            vec![Stroke::Unit(0xD83D), Stroke::Unit(0xDE00)]
        );
    }

    #[test]
    fn line_breaks_become_enter_and_controls_are_dropped() {
        assert_eq!(
            text_strokes("a\r\nb\nc\td\u{7}\u{1b}"),
            vec![
                Stroke::Unit('a' as u16),
                Stroke::Enter,
                Stroke::Unit('b' as u16),
                Stroke::Enter,
                Stroke::Unit('c' as u16),
                Stroke::Tab,
                Stroke::Unit('d' as u16),
            ]
        );
    }
}

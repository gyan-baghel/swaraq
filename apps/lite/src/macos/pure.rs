//! The macOS backend's logic that does not call into macOS, so it is unit-tested on every platform
//! (this file is compiled for tests on Linux through a `#[path]` line in `lib.rs`).
//!
//! * [`Translator`] turns raw key events (macOS key codes plus modifier flags) into the Windows
//!   virtual-key events that [`ChordTracker`] understands, so the shortcut logic is shared.
//! * [`pieces`] splits dictated text into what one synthetic key event can carry.
//! * [`launch_agent_plist`] and [`notification_script`] build the text of the login item and of the
//!   notification command.
//!
//! macOS key codes are positions on an ANSI keyboard (`kVK_ANSI_A` is the key right of Caps Lock,
//! whatever it is labelled on a non-US layout), which is what the table below uses.

use crate::platform::Hotkey;
use crate::triggers::{
    ChordTracker, Phase, Stroke, Trigger, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1,
    VK_HOME, VK_INSERT, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_NEXT, VK_PRIOR,
    VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SPACE, VK_TAB, VK_UP,
};
use std::collections::HashSet;
use std::path::Path;

/// Device-independent modifier flags of `CGEventFlags`.
pub const FLAG_SHIFT: u64 = 0x0002_0000;
pub const FLAG_CONTROL: u64 = 0x0004_0000;
pub const FLAG_ALTERNATE: u64 = 0x0008_0000;
pub const FLAG_COMMAND: u64 = 0x0010_0000;
/// Shift, Control, Option and Command together.
pub const FLAGS_MODIFIERS: u64 = FLAG_SHIFT | FLAG_CONTROL | FLAG_ALTERNATE | FLAG_COMMAND;

pub const KEY_RETURN: u16 = 36;
pub const KEY_TAB: u16 = 48;

/// A modifier key: its Windows code (which side it is does not matter to the tracker) and the
/// flag that is set while a key of that kind is down.
fn modifier(keycode: u16) -> Option<(u32, u64)> {
    Some(match keycode {
        55 => (VK_LWIN, FLAG_COMMAND),
        54 => (VK_RWIN, FLAG_COMMAND),
        56 => (VK_LSHIFT, FLAG_SHIFT),
        60 => (VK_RSHIFT, FLAG_SHIFT),
        58 => (VK_LMENU, FLAG_ALTERNATE),
        61 => (VK_RMENU, FLAG_ALTERNATE),
        59 => (VK_LCONTROL, FLAG_CONTROL),
        62 => (VK_RCONTROL, FLAG_CONTROL),
        _ => return None,
    })
}

/// The Windows virtual-key code for a macOS key code, for the keys a shortcut can use.
pub fn vk_for(keycode: u16) -> Option<u32> {
    let letter = |c: char| Some(c as u32);
    match keycode {
        0 => letter('A'),
        11 => letter('B'),
        8 => letter('C'),
        2 => letter('D'),
        14 => letter('E'),
        3 => letter('F'),
        5 => letter('G'),
        4 => letter('H'),
        34 => letter('I'),
        38 => letter('J'),
        40 => letter('K'),
        37 => letter('L'),
        46 => letter('M'),
        45 => letter('N'),
        31 => letter('O'),
        35 => letter('P'),
        12 => letter('Q'),
        15 => letter('R'),
        1 => letter('S'),
        17 => letter('T'),
        32 => letter('U'),
        9 => letter('V'),
        13 => letter('W'),
        7 => letter('X'),
        16 => letter('Y'),
        6 => letter('Z'),
        29 => letter('0'),
        18 => letter('1'),
        19 => letter('2'),
        20 => letter('3'),
        21 => letter('4'),
        23 => letter('5'),
        22 => letter('6'),
        26 => letter('7'),
        28 => letter('8'),
        25 => letter('9'),
        49 => Some(VK_SPACE),
        53 => Some(VK_ESCAPE),
        KEY_RETURN => Some(VK_RETURN),
        KEY_TAB => Some(VK_TAB),
        51 => Some(VK_BACK),
        117 => Some(VK_DELETE),
        114 => Some(VK_INSERT),
        115 => Some(VK_HOME),
        119 => Some(VK_END),
        116 => Some(VK_PRIOR),
        121 => Some(VK_NEXT),
        123 => Some(VK_LEFT),
        124 => Some(VK_RIGHT),
        125 => Some(VK_DOWN),
        126 => Some(VK_UP),
        // F1 to F20. The Mac has no F21 to F24, so a shortcut using one can never fire.
        122 => Some(VK_F1),
        120 => Some(VK_F1 + 1),
        99 => Some(VK_F1 + 2),
        118 => Some(VK_F1 + 3),
        96 => Some(VK_F1 + 4),
        97 => Some(VK_F1 + 5),
        98 => Some(VK_F1 + 6),
        100 => Some(VK_F1 + 7),
        101 => Some(VK_F1 + 8),
        109 => Some(VK_F1 + 9),
        103 => Some(VK_F1 + 10),
        111 => Some(VK_F1 + 11),
        105 => Some(VK_F1 + 12),
        107 => Some(VK_F1 + 13),
        113 => Some(VK_F1 + 14),
        106 => Some(VK_F1 + 15),
        64 => Some(VK_F1 + 16),
        79 => Some(VK_F1 + 17),
        80 => Some(VK_F1 + 18),
        90 => Some(VK_F1 + 19),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    KeyDown,
    KeyUp,
    /// A modifier key changed; macOS reports it as one event type for both directions.
    FlagsChanged,
}

/// What the event tap should do with one event, and which shortcut events resulted.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    /// Do not pass the event on to the application (only an active tap can do this).
    pub swallow: bool,
    pub events: Vec<(Hotkey, Phase)>,
}

/// Turns macOS key events into chord events.
#[derive(Debug)]
pub struct Translator {
    tracker: ChordTracker,
    /// Modifier keys we believe are down. `FlagsChanged` carries no direction: an event for a key
    /// that is up means it went down, and one for a key that is down means it came up.
    down: HashSet<u16>,
}

impl Translator {
    pub fn new(bindings: Vec<(Hotkey, Trigger)>) -> Self {
        Self {
            tracker: ChordTracker::new(bindings),
            down: HashSet::new(),
        }
    }

    pub fn on_event(&mut self, kind: Kind, keycode: u16, flags: u64) -> Verdict {
        let outcome = match (kind, modifier(keycode)) {
            (Kind::FlagsChanged, Some((vk, flag))) => {
                let was_down = self.down.contains(&keycode);
                let held = flags & flag != 0;
                if held && !was_down {
                    self.down.insert(keycode);
                    self.tracker.on_key(vk, true)
                } else if !held {
                    // Nothing of this kind is held any more: forget both sides.
                    self.down
                        .retain(|k| modifier(*k).is_none_or(|(_, f)| f != flag));
                    self.tracker.on_key(vk, false)
                } else {
                    // One side of a pair came up while the other is still down: still held.
                    self.down.remove(&keycode);
                    return Verdict::default();
                }
            }
            (Kind::KeyDown | Kind::KeyUp, None) => match vk_for(keycode) {
                Some(vk) => self.tracker.on_key(vk, kind == Kind::KeyDown),
                None => return Verdict::default(),
            },
            // A flags change for a key that is no modifier, or a key event for a modifier.
            _ => return Verdict::default(),
        };
        Verdict {
            swallow: outcome.swallow,
            events: outcome.events,
        }
    }
}

/// UTF-16 units one synthetic key event carries at most. Events with longer strings are cut off by
/// some applications, so a dictation is typed in several.
pub const MAX_UNITS: usize = 16;

/// One synthetic key press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// A key event carrying this text (never more than [`MAX_UNITS`] units, and never ending in the
    /// middle of a surrogate pair).
    Text(Vec<u16>),
    Enter,
    Tab,
}

pub fn pieces(strokes: &[Stroke], max_units: usize) -> Vec<Piece> {
    let max_units = max_units.max(2);
    let mut out = Vec::new();
    let mut run: Vec<u16> = Vec::new();
    fn flush(run: &mut Vec<u16>, out: &mut Vec<Piece>, max: usize) {
        let mut rest = std::mem::take(run);
        while !rest.is_empty() {
            let mut cut = rest.len().min(max);
            // Do not separate a high surrogate from its low half.
            if cut < rest.len() && (0xD800..0xDC00).contains(&rest[cut - 1]) {
                cut -= 1;
            }
            let tail = rest.split_off(cut);
            out.push(Piece::Text(std::mem::replace(&mut rest, tail)));
        }
    }
    for stroke in strokes {
        match stroke {
            Stroke::Unit(unit) => run.push(*unit),
            Stroke::Enter => {
                flush(&mut run, &mut out, max_units);
                out.push(Piece::Enter);
            }
            Stroke::Tab => {
                flush(&mut run, &mut out, max_units);
                out.push(Piece::Tab);
            }
        }
    }
    flush(&mut run, &mut out, max_units);
    out
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The login item: a LaunchAgent that runs `<exe> run` when the user logs in.
pub fn launch_agent_plist(label: &str, exe: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe}</string>
        <string>run</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>ProcessType</key>
    <string>Interactive</string>
</dict>
</plist>
"#,
        label = xml_escape(label),
        exe = xml_escape(&exe.to_string_lossy()),
    )
}

/// An AppleScript string literal for `text`: quoted, with backslashes and quotes escaped, and line
/// breaks flattened to spaces (they would end the literal).
fn applescript_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The AppleScript that shows a notification.
pub fn notification_script(summary: &str, body: &str) -> String {
    format!(
        "display notification {} with title {}",
        applescript_string(body),
        applescript_string(summary)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::Trigger;
    use std::path::PathBuf;

    fn translator() -> Translator {
        let parse = |s| Trigger::parse(s).unwrap();
        Translator::new(vec![
            (Hotkey::Talk, parse("ctrl+alt+space")),
            (Hotkey::TalkTerminal, parse("ctrl+alt+shift+space")),
            (Hotkey::Cancel, parse("ctrl+alt+escape")),
            (Hotkey::NextLanguage, parse("ctrl+alt+l")),
        ])
    }

    const CTRL: u16 = 59;
    const OPTION: u16 = 58;
    const SHIFT: u16 = 56;
    const SPACE: u16 = 49;

    #[test]
    fn the_key_table_covers_every_trigger_key_the_parser_knows() {
        for (name, code) in [
            ("space", 49),
            ("escape", 53),
            ("enter", 36),
            ("tab", 48),
            ("backspace", 51),
            ("delete", 117),
            ("home", 115),
            ("end", 119),
            ("pageup", 116),
            ("pagedown", 121),
            ("left", 123),
            ("right", 124),
            ("up", 126),
            ("down", 125),
            ("a", 0),
            ("l", 37),
            ("z", 6),
            ("0", 29),
            ("5", 23),
            ("9", 25),
            ("f1", 122),
            ("f12", 111),
            ("f20", 90),
        ] {
            let trigger = Trigger::parse(&format!("ctrl+{name}")).unwrap();
            assert_eq!(vk_for(code), Some(trigger.key), "{name}");
        }
    }

    #[test]
    fn key_codes_are_not_mapped_twice() {
        let mut seen = HashSet::new();
        for code in 0..128u16 {
            if let Some(vk) = vk_for(code) {
                assert!(seen.insert(vk), "key code {code} repeats virtual key {vk}");
            }
        }
        // 26 letters, 10 digits, 20 function keys and 15 named keys.
        assert_eq!(seen.len(), 26 + 10 + 20 + 15);
    }

    #[test]
    fn hold_and_release_with_modifiers_first() {
        let mut t = translator();
        assert_eq!(
            t.on_event(Kind::FlagsChanged, CTRL, FLAG_CONTROL),
            Verdict::default()
        );
        assert_eq!(
            t.on_event(Kind::FlagsChanged, OPTION, FLAG_CONTROL | FLAG_ALTERNATE),
            Verdict::default()
        );
        let down = t.on_event(Kind::KeyDown, SPACE, FLAG_CONTROL | FLAG_ALTERNATE);
        assert!(down.swallow);
        assert_eq!(down.events, vec![(Hotkey::Talk, Phase::Activated)]);
        let repeat = t.on_event(Kind::KeyDown, SPACE, FLAG_CONTROL | FLAG_ALTERNATE);
        assert_eq!(repeat.events, vec![(Hotkey::Talk, Phase::Activated)]);
        let up = t.on_event(Kind::KeyUp, SPACE, FLAG_CONTROL | FLAG_ALTERNATE);
        assert!(up.swallow);
        assert_eq!(up.events, vec![(Hotkey::Talk, Phase::Deactivated)]);
    }

    #[test]
    fn releasing_a_modifier_first_ends_the_chord() {
        let mut t = translator();
        t.on_event(Kind::FlagsChanged, CTRL, FLAG_CONTROL);
        t.on_event(Kind::FlagsChanged, OPTION, FLAG_CONTROL | FLAG_ALTERNATE);
        t.on_event(Kind::KeyDown, SPACE, FLAG_CONTROL | FLAG_ALTERNATE);
        // Option comes up: the flags no longer contain it.
        let released = t.on_event(Kind::FlagsChanged, OPTION, FLAG_CONTROL);
        assert!(!released.swallow);
        assert_eq!(released.events, vec![(Hotkey::Talk, Phase::Deactivated)]);
        // The rest of the key's life stays quiet and swallowed.
        let up = t.on_event(Kind::KeyUp, SPACE, FLAG_CONTROL);
        assert!(up.swallow);
        assert!(up.events.is_empty());
    }

    #[test]
    fn the_terminal_shortcut_needs_shift_and_the_plain_one_does_not_fire_with_it() {
        let mut t = translator();
        let held = FLAG_CONTROL | FLAG_ALTERNATE | FLAG_SHIFT;
        t.on_event(Kind::FlagsChanged, CTRL, FLAG_CONTROL);
        t.on_event(Kind::FlagsChanged, OPTION, FLAG_CONTROL | FLAG_ALTERNATE);
        t.on_event(Kind::FlagsChanged, SHIFT, held);
        let down = t.on_event(Kind::KeyDown, SPACE, held);
        assert_eq!(down.events, vec![(Hotkey::TalkTerminal, Phase::Activated)]);
    }

    #[test]
    fn a_modifier_pressed_twice_without_a_release_is_a_release() {
        // `FlagsChanged` carries no direction: the second event for the same key is its release,
        // even if the flag is still set because the other side of the pair is held.
        let mut t = translator();
        t.on_event(Kind::FlagsChanged, 59, FLAG_CONTROL); // left control down
        t.on_event(Kind::FlagsChanged, 62, FLAG_CONTROL); // right control down
        t.on_event(Kind::FlagsChanged, 59, FLAG_CONTROL); // left control up, right still down
        assert!(!t.down.contains(&59));
        assert!(t.down.contains(&62));
        // The right control key still counts as Control being held.
        t.on_event(Kind::FlagsChanged, OPTION, FLAG_CONTROL | FLAG_ALTERNATE);
        let down = t.on_event(Kind::KeyDown, SPACE, FLAG_CONTROL | FLAG_ALTERNATE);
        assert_eq!(down.events, vec![(Hotkey::Talk, Phase::Activated)]);
        t.on_event(Kind::KeyUp, SPACE, FLAG_CONTROL | FLAG_ALTERNATE);
        t.on_event(Kind::FlagsChanged, 62, FLAG_ALTERNATE); // right control up, only Option held
        assert_eq!(t.down, HashSet::from([OPTION]));
        t.on_event(Kind::FlagsChanged, OPTION, 0); // Option up, nothing held
        assert!(t.down.is_empty());
    }

    #[test]
    fn unrelated_keys_are_left_alone() {
        let mut t = translator();
        // Caps Lock, Fn, an unmapped key and an ordinary letter without the modifiers.
        assert_eq!(
            t.on_event(Kind::FlagsChanged, 57, 0x0001_0000),
            Verdict::default()
        );
        assert_eq!(t.on_event(Kind::FlagsChanged, 63, 0), Verdict::default());
        assert_eq!(t.on_event(Kind::KeyDown, 10, 0), Verdict::default());
        assert_eq!(t.on_event(Kind::KeyDown, 37, 0), Verdict::default());
    }

    fn units(text: &str) -> Vec<Stroke> {
        text.encode_utf16().map(Stroke::Unit).collect()
    }

    #[test]
    fn text_is_cut_into_small_pieces_without_splitting_a_surrogate_pair() {
        let text = "नमस्ते, यह वनुकु डिक्टेट का परीक्षण है।";
        let strokes = units(text);
        let all = pieces(&strokes, MAX_UNITS);
        assert!(all.len() > 1);
        let mut joined = Vec::new();
        for piece in &all {
            let Piece::Text(t) = piece else {
                panic!("{piece:?}")
            };
            assert!(t.len() <= MAX_UNITS);
            joined.extend(t);
        }
        assert_eq!(String::from_utf16(&joined).unwrap(), text);

        // A character outside the basic plane (two units) at a cut point stays whole.
        for padding in 0..4 {
            let text = format!("{}😀😀😀", "a".repeat(padding + 13));
            for piece in pieces(&units(&text), MAX_UNITS) {
                let Piece::Text(t) = piece else { panic!() };
                assert!(String::from_utf16(&t).is_ok(), "{t:?} split a pair");
            }
        }
    }

    #[test]
    fn line_breaks_and_tabs_become_their_own_pieces() {
        let strokes = vec![
            Stroke::Unit('a' as u16),
            Stroke::Enter,
            Stroke::Unit('b' as u16),
            Stroke::Tab,
        ];
        assert_eq!(
            pieces(&strokes, MAX_UNITS),
            vec![
                Piece::Text(vec!['a' as u16]),
                Piece::Enter,
                Piece::Text(vec!['b' as u16]),
                Piece::Tab
            ]
        );
        assert!(pieces(&[], MAX_UNITS).is_empty());
    }

    #[test]
    fn the_launch_agent_is_valid_xml_with_the_path_escaped() {
        let plist = launch_agent_plist("com.vanuku.Dictate", &PathBuf::from("/Apps/A&B <x>/s"));
        assert!(plist.contains("<string>com.vanuku.Dictate</string>"));
        assert!(plist.contains("<string>/Apps/A&amp;B &lt;x&gt;/s</string>"));
        assert!(plist.contains("<string>run</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>\n    <true/>"));
    }

    #[test]
    fn notifications_cannot_break_out_of_the_script_string() {
        let script = notification_script("Vanuku \"Dictate\"", "line one\nback\\slash");
        assert_eq!(
            script,
            "display notification \"line one back\\\\slash\" with title \"Vanuku \\\"Dictate\\\"\""
        );
    }
}

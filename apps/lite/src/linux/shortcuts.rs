//! Hold-to-talk through the GlobalShortcuts portal.
//!
//! The user, not the app, decides the key: we suggest a trigger, the desktop asks, and what comes
//! back is what they approved. That is shown to them; we never assume our suggestion was taken.

use super::portal::{self, DEST, PATH, options, portal_error, request};
use crate::error::{Error, Result};
use crate::platform::{Event, Hotkey, KeyEvent};
use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use zbus::MatchRule;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, Value};

const IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
/// One shortcut to ask the desktop for.
#[derive(Debug, Clone, Copy)]
pub struct Binding<'a> {
    pub hotkey: Hotkey,
    pub description: &'static str,
    pub suggestion: &'a str,
}

impl Binding<'_> {
    fn id(&self) -> &'static str {
        id_of(self.hotkey)
    }
}

/// The id the desktop knows a shortcut by. The desktop remembers these, so they must never change.
fn id_of(hotkey: Hotkey) -> &'static str {
    match hotkey {
        Hotkey::Talk => "hold-to-talk",
        Hotkey::TalkTerminal => "hold-to-talk-terminal",
        Hotkey::Cancel => "cancel",
        Hotkey::NextLanguage => "next-language",
    }
}

/// Bind the shortcuts and start delivering their events.
///
/// The first time, the desktop shows an approval dialog, so this can take as long as the user does;
/// after that it answers at once.
/// Returns what the desktop says each shortcut is now, and the session that owns them (needed to
/// open the desktop's shortcut editor later). Events are sent to `events` from then on.
pub fn bind(
    conn: &Connection,
    bindings: &[Binding<'_>],
    wait: Duration,
    events: Sender<Event>,
) -> Result<(HashMap<Hotkey, String>, OwnedObjectPath)> {
    let (code, results) = request(conn, Duration::from_secs(20), |token| {
        let opts = options(
            token,
            vec![(
                "session_handle_token",
                Value::from(format!("{}s", portal::new_token())),
            )],
        );
        conn.call_method(Some(DEST), PATH, Some(IFACE), "CreateSession", &(opts,))
    })?;
    if code != 0 {
        return Err(Error::Portal(format!(
            "the shortcut session was refused (code {code})"
        )));
    }
    let session = results
        .get("session_handle")
        .and_then(portal::text_of)
        .ok_or_else(|| Error::Portal("the shortcut session has no handle".into()))?;
    let session_path = ObjectPath::try_from(session.as_str())
        .map_err(|e| portal_error("the shortcut session handle", e))?;

    // Subscribe before binding, so no press can be missed.
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(IFACE)
        .map_err(|e| portal_error("building a match rule", e))?
        .path(PATH)
        .map_err(|e| portal_error("building a match rule", e))?
        .build();
    let signals = MessageIterator::for_match_rule(rule, conn, Some(64))
        .map_err(|e| portal_error("listening for shortcut signals", e))?;

    let (code, results) = request(conn, wait, |token| {
        let shortcuts: Vec<(&str, HashMap<&str, Value<'_>>)> = bindings
            .iter()
            .map(|b| {
                let mut details: HashMap<&str, Value<'_>> = HashMap::new();
                details.insert("description", Value::from(b.description));
                details.insert("preferred_trigger", Value::from(b.suggestion));
                (b.id(), details)
            })
            .collect();
        conn.call_method(
            Some(DEST),
            PATH,
            Some(IFACE),
            "BindShortcuts",
            &(&session_path, shortcuts, "", options(token, vec![])),
        )
    })?;
    match code {
        0 => {}
        1 => return Err(Error::Portal("the shortcut was not approved".into())),
        n => {
            return Err(Error::Portal(format!(
                "binding the shortcut failed (code {n})"
            )));
        }
    }
    let granted = granted_triggers(results.get("shortcuts"));
    let triggers: HashMap<Hotkey, String> = bindings
        .iter()
        .filter_map(|b| Some((b.hotkey, granted.get(b.id())?.clone())))
        .collect();
    if !triggers.contains_key(&Hotkey::Talk) {
        return Err(Error::Portal("the desktop bound no shortcut".into()));
    }
    let known: Vec<Hotkey> = bindings.iter().map(|b| b.hotkey).collect();

    std::thread::spawn(move || {
        for message in signals {
            let Ok(message) = message else { continue };
            let header = message.header();
            let Some(member) = header.member().map(|m| m.as_str().to_owned()) else {
                continue;
            };
            let Ok((_session, id, _timestamp, _options)) = message.body().deserialize::<(
                ObjectPath<'_>,
                String,
                u64,
                HashMap<String, zbus::zvariant::OwnedValue>,
            )>() else {
                continue;
            };
            let Some(hotkey) = known.iter().copied().find(|h| id_of(*h) == id) else {
                continue;
            };
            let event = match member.as_str() {
                "Activated" => KeyEvent::Activated(Instant::now()),
                "Deactivated" => KeyEvent::Deactivated(Instant::now()),
                _ => continue,
            };
            if events.send(Event::Key(hotkey, event)).is_err() {
                break;
            }
        }
    });
    Ok((triggers, OwnedObjectPath::from(session_path)))
}

/// Ask the desktop to show its own editor for our shortcuts (portal version 2). The desktop owns
/// the shortcuts, so this is the only way to change them from inside the app. Whether the desktop
/// implements it is unverified on anything but the error path: it returns an error if it does not.
pub fn configure(conn: &Connection, session: &ObjectPath<'_>) -> Result<()> {
    let options: HashMap<&str, Value<'_>> = HashMap::new();
    conn.call_method(
        Some(DEST),
        PATH,
        Some(IFACE),
        "ConfigureShortcuts",
        &(session, "", options),
    )
    .map_err(|e| portal_error("opening the shortcut editor", e))?;
    Ok(())
}

/// The `trigger_description` of every bound shortcut, by id.
fn granted_triggers(value: Option<&zbus::zvariant::OwnedValue>) -> HashMap<String, String> {
    let mut found = HashMap::new();
    let Some(Value::Array(shortcuts)) = value.map(|v| &**v) else {
        return found;
    };
    for shortcut in shortcuts.iter() {
        let Value::Structure(structure) = shortcut else {
            continue;
        };
        let [Value::Str(id), Value::Dict(details)] = structure.fields() else {
            continue;
        };
        let key = Value::from("trigger_description");
        let description: Option<Value<'_>> = details.get(&key).ok().flatten();
        let description = match description {
            Some(Value::Str(description)) => description.to_string(),
            _ => String::new(),
        };
        found.insert(id.to_string(), description);
    }
    found
}

//! Hold-to-talk through the GlobalShortcuts portal.
//!
//! The user, not the app, decides the key: we suggest a trigger, the desktop asks, and what comes
//! back is what they approved. That is shown to them; we never assume our suggestion was taken.

use super::portal::{self, DEST, PATH, options, portal_error, request};
use crate::error::{Error, Result};
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use zbus::MatchRule;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{ObjectPath, Value};

const IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
const SHORTCUT_ID: &str = "hold-to-talk";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    Activated(Instant),
    Deactivated(Instant),
}

pub struct Shortcut {
    /// What the desktop says the shortcut is now, e.g. `Press <Control><Alt>space`.
    pub trigger: String,
    pub events: Receiver<KeyEvent>,
}

/// Bind the hold-to-talk shortcut and start delivering its events.
///
/// The first time, the desktop shows an approval dialog, so this can take as long as the user does;
/// after that it answers at once.
pub fn bind(conn: &Connection, suggestion: &str, wait: Duration) -> Result<Shortcut> {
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
        let mut details: HashMap<&str, Value<'_>> = HashMap::new();
        details.insert("description", Value::from("Hold to dictate"));
        details.insert("preferred_trigger", Value::from(suggestion));
        let shortcuts = vec![(SHORTCUT_ID, details)];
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
    let trigger = granted_trigger(results.get("shortcuts"))
        .ok_or_else(|| Error::Portal("the desktop bound no shortcut".into()))?;

    let (tx, rx) = mpsc::channel();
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
            if id != SHORTCUT_ID {
                continue;
            }
            let event = match member.as_str() {
                "Activated" => KeyEvent::Activated(Instant::now()),
                "Deactivated" => KeyEvent::Deactivated(Instant::now()),
                _ => continue,
            };
            if tx.send(event).is_err() {
                break;
            }
        }
    });
    Ok(Shortcut {
        trigger,
        events: rx,
    })
}

/// The `trigger_description` of the first bound shortcut.
fn granted_trigger(value: Option<&zbus::zvariant::OwnedValue>) -> Option<String> {
    let Value::Array(shortcuts) = &**value? else {
        return None;
    };
    for shortcut in shortcuts.iter() {
        let Value::Structure(structure) = shortcut else {
            continue;
        };
        let [id, details] = structure.fields() else {
            continue;
        };
        if !matches!(id, Value::Str(s) if s.as_str() == SHORTCUT_ID) {
            continue;
        }
        let Value::Dict(details) = details else {
            continue;
        };
        let key = Value::from("trigger_description");
        let found: Option<Value<'_>> = details.get(&key).ok().flatten();
        return Some(match found {
            Some(Value::Str(description)) => description.to_string(),
            _ => String::new(),
        });
    }
    None
}

//! The D-Bus plumbing shared by every portal: a registered connection and the Request/Response
//! round trip that most portal methods use.

use crate::error::{Error, Result};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::Duration;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{MatchRule, Message};

pub const DEST: &str = "org.freedesktop.portal.Desktop";
pub const PATH: &str = "/org/freedesktop/portal/desktop";

pub type Results = HashMap<String, OwnedValue>;

pub fn portal_error(context: &str, e: impl std::fmt::Display) -> Error {
    Error::Portal(format!("{context}: {e}"))
}

/// Open a session-bus connection and register `app_id` with the portal.
///
/// A host (not sandboxed) app has no application id of its own, and the portal answers everything
/// with "An app id is required" until it is registered. Registration must be the **first** portal
/// call on the connection, so this is done here, before anything else can touch it. The id must
/// match an installed `<id>.desktop` (see [`super::desktop`]).
///
/// Inside a Flatpak the portal already knows who we are, and `Register` is for host apps only, so
/// it is skipped there.
pub fn connect(app_id: &str) -> Result<Connection> {
    let conn = session_bus()?;
    if super::desktop::in_flatpak() {
        return Ok(conn);
    }
    let options: HashMap<&str, Value<'_>> = HashMap::new();
    conn.call_method(
        Some(DEST),
        PATH,
        Some("org.freedesktop.host.portal.Registry"),
        "Register",
        &(app_id, options),
    )
    .map_err(|e| {
        let text = e.to_string();
        if text.contains("App info not found") {
            Error::Portal(format!(
                "the desktop does not know `{app_id}`: its desktop entry is missing. \
                 Run `vanuku-dictate setup`"
            ))
        } else {
            portal_error("registering with the desktop portal", text)
        }
    })?;
    Ok(conn)
}

fn session_bus() -> Result<Connection> {
    Connection::session().map_err(|e| {
        portal_error(
            "cannot reach the session bus (is this a desktop session?)",
            e,
        )
    })
}

/// Ask the Background portal to start (or stop starting) this Flatpak at login.
///
/// A Flatpak cannot write the host's `~/.config/autostart`; this portal does it on its behalf. Not
/// available to host apps (it would refuse them), so only [`super::desktop`] calls it, inside a Flatpak.
pub fn set_background_autostart(enabled: bool) -> Result<()> {
    let conn = session_bus()?;
    let (code, _) = request(&conn, Duration::from_secs(30), |token| {
        let command: Vec<&str> = vec!["vanuku-dictate", "run"];
        let opts = options(
            token,
            vec![
                (
                    "reason",
                    Value::from("Dictation is always ready after you log in"),
                ),
                ("autostart", Value::from(enabled)),
                ("commandline", Value::from(command)),
            ],
        );
        conn.call_method(
            Some(DEST),
            PATH,
            Some("org.freedesktop.portal.Background"),
            "RequestBackground",
            &("", opts),
        )
    })?;
    if code == 0 {
        Ok(())
    } else {
        Err(Error::Portal(format!(
            "the desktop declined to change start at login (code {code})"
        )))
    }
}

static TOKENS: AtomicU32 = AtomicU32::new(0);

/// A handle token no other request of ours uses.
pub fn new_token() -> String {
    format!(
        "swq{}_{}",
        std::process::id(),
        TOKENS.fetch_add(1, Ordering::Relaxed)
    )
}

/// Call a portal method that answers with a `Response` signal on a Request object, and wait for it.
///
/// `send` is given the handle token to put into the method's options, and must make the call. The
/// signal is subscribed to **before** the call, because the answer can arrive before the call
/// returns. Returns the response code (0 is success, 1 means the user cancelled) and its results.
pub fn request(
    conn: &Connection,
    timeout: Duration,
    send: impl FnOnce(&str) -> zbus::Result<Message>,
) -> Result<(u32, Results)> {
    let token = new_token();
    let unique = conn
        .unique_name()
        .ok_or_else(|| Error::Portal("the connection has no unique name".into()))?;
    let sender = unique.as_str().trim_start_matches(':').replace('.', "_");
    let path = format!("{PATH}/request/{sender}/{token}");

    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .map_err(|e| portal_error("building a match rule", e))?
        .member("Response")
        .map_err(|e| portal_error("building a match rule", e))?
        .path(path.as_str())
        .map_err(|e| portal_error("building a match rule", e))?
        .build();
    let mut answers = MessageIterator::for_match_rule(rule, conn, Some(4))
        .map_err(|e| portal_error("listening for the portal's answer", e))?;

    send(&token).map_err(|e| portal_error("calling the portal", e))?;

    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(answers.next());
    });
    match rx.recv_timeout(timeout) {
        Ok(Some(Ok(message))) => message
            .body()
            .deserialize::<(u32, Results)>()
            .map_err(|e| portal_error("reading the portal's answer", e)),
        Ok(Some(Err(e))) => Err(portal_error("the portal's answer was an error", e)),
        Ok(None) => Err(Error::Portal("the portal connection closed".into())),
        Err(_) => Err(Error::Portal(format!(
            "no answer from the portal within {} s (is its permission dialog waiting?)",
            timeout.as_secs()
        ))),
    }
}

/// Options for a request: the token plus whatever else the method takes.
pub fn options<'a>(
    token: &'a str,
    extra: Vec<(&'a str, Value<'a>)>,
) -> HashMap<&'a str, Value<'a>> {
    let mut map: HashMap<&str, Value<'_>> = HashMap::new();
    map.insert("handle_token", Value::from(token));
    map.extend(extra);
    map
}

/// A string-like value (`s` or `o`) from a results dictionary.
pub fn text_of(value: &OwnedValue) -> Option<String> {
    match &**value {
        Value::Str(s) => Some(s.to_string()),
        Value::ObjectPath(p) => Some(p.to_string()),
        _ => None,
    }
}

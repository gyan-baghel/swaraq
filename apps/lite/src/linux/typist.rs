//! Inserting text into the focused window: set the portal clipboard, then press the paste keys.
//!
//! On GNOME this was the only method that delivered Hindi, Marathi and Urdu text (the spike): typing
//! Unicode keysyms is dropped by the compositor. One RemoteDesktop session carries both the keyboard
//! and the clipboard, and its permission is saved as a restore token, so the desktop asks once.

use super::portal::{self, DEST, PATH, options, portal_error, request};
use crate::config::PasteKey;
use crate::error::{Error, Result};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use zbus::MatchRule;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{ObjectPath, OwnedFd, OwnedObjectPath, Value};

const RD: &str = "org.freedesktop.portal.RemoteDesktop";
const CB: &str = "org.freedesktop.portal.Clipboard";
const MIME: &str = "text/plain;charset=utf-8";

// Linux evdev key codes.
const KEY_LEFTCTRL: i32 = 29;
const KEY_LEFTSHIFT: i32 = 42;
const KEY_V: i32 = 47;

/// How long to wait for the application to fetch the text after the paste keys.
const FETCH_WAIT: Duration = Duration::from_millis(1500);

pub struct Typist {
    conn: Connection,
    session: OwnedObjectPath,
    pending: Arc<Mutex<String>>,
    /// How many clipboard requests have been answered, and a way to wait for the next.
    served: Arc<(Mutex<u64>, Condvar)>,
}

impl Typist {
    /// Start the session. The first time the desktop asks the user for permission, so this can take
    /// as long as they do (`wait`); afterwards the saved token makes it immediate.
    pub fn open(conn: &Connection, token_file: &Path, wait: Duration) -> Result<Self> {
        let (code, results) = request(conn, Duration::from_secs(20), |token| {
            let opts = options(
                token,
                vec![(
                    "session_handle_token",
                    Value::from(format!("{}s", portal::new_token())),
                )],
            );
            conn.call_method(Some(DEST), PATH, Some(RD), "CreateSession", &(opts,))
        })?;
        if code != 0 {
            return Err(Error::Portal(format!(
                "the input session was refused (code {code})"
            )));
        }
        let handle = results
            .get("session_handle")
            .and_then(portal::text_of)
            .ok_or_else(|| Error::Portal("the input session has no handle".into()))?;
        let session = OwnedObjectPath::try_from(handle.as_str())
            .map_err(|e| portal_error("the input session handle", e))?;

        // The clipboard has to be requested before the session starts.
        let no_options: HashMap<&str, Value<'_>> = HashMap::new();
        conn.call_method(
            Some(DEST),
            PATH,
            Some(CB),
            "RequestClipboard",
            &(&session, no_options),
        )
        .map_err(|e| portal_error("this desktop has no clipboard portal", e))?;

        // Listen for clipboard requests before anything can set the selection.
        let pending = Arc::new(Mutex::new(String::new()));
        let served = Arc::new((Mutex::new(0u64), Condvar::new()));
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface(CB)
            .map_err(|e| portal_error("building a match rule", e))?
            .member("SelectionTransfer")
            .map_err(|e| portal_error("building a match rule", e))?
            .path(PATH)
            .map_err(|e| portal_error("building a match rule", e))?
            .build();
        let transfers = MessageIterator::for_match_rule(rule, conn, Some(16))
            .map_err(|e| portal_error("listening for clipboard requests", e))?;
        spawn_transfer_thread(
            conn.clone(),
            session.clone(),
            transfers,
            pending.clone(),
            served.clone(),
        );

        let saved = std::fs::read_to_string(token_file)
            .ok()
            .map(|t| t.trim().to_owned());
        let (code, _) = request(conn, Duration::from_secs(20), |token| {
            let mut extra = vec![
                ("types", Value::from(1u32)),        // keyboard
                ("persist_mode", Value::from(2u32)), // until revoked
            ];
            if let Some(saved) = saved.as_deref().filter(|t| !t.is_empty()) {
                extra.push(("restore_token", Value::from(saved)));
            }
            conn.call_method(
                Some(DEST),
                PATH,
                Some(RD),
                "SelectDevices",
                &(&session, options(token, extra)),
            )
        })?;
        if code != 0 {
            return Err(Error::Portal(format!(
                "selecting the keyboard failed (code {code})"
            )));
        }

        let (code, results) = request(conn, wait, |token| {
            conn.call_method(
                Some(DEST),
                PATH,
                Some(RD),
                "Start",
                &(&session, "", options(token, vec![])),
            )
        })?;
        match code {
            0 => {}
            1 => return Err(Error::Portal("keyboard access was not approved".into())),
            n => {
                return Err(Error::Portal(format!(
                    "starting the input session failed (code {n})"
                )));
            }
        }
        if let Some(token) = results.get("restore_token").and_then(portal::text_of) {
            save_token(token_file, &token);
        }

        Ok(Self {
            conn: conn.clone(),
            session,
            pending,
            served,
        })
    }

    /// Put `text` on the clipboard and press the paste keys, then wait for the application to take it.
    pub fn paste(&self, text: &str, delay: Duration, key: PasteKey) -> Result<()> {
        *self
            .pending
            .lock()
            .map_err(|_| Error::Other("clipboard state is poisoned".into()))? = text.to_owned();
        let before = *self
            .served
            .0
            .lock()
            .map_err(|_| Error::Other("clipboard state is poisoned".into()))?;

        let mut details: HashMap<&str, Value<'_>> = HashMap::new();
        details.insert("mime_types", Value::from(vec![MIME]));
        self.conn
            .call_method(
                Some(DEST),
                PATH,
                Some(CB),
                "SetSelection",
                &(&self.session, details),
            )
            .map_err(|e| portal_error("setting the clipboard", e))?;
        std::thread::sleep(delay);

        self.press_paste(key)?;

        let (lock, signal) = &*self.served;
        let guard = lock
            .lock()
            .map_err(|_| Error::Other("clipboard state is poisoned".into()))?;
        let (guard, timeout) = signal
            .wait_timeout_while(guard, FETCH_WAIT, |n| *n <= before)
            .map_err(|_| Error::Other("clipboard state is poisoned".into()))?;
        drop(guard);
        if timeout.timed_out() {
            // The text is on the clipboard, so the user can still paste it themselves.
            return Err(Error::Portal(
                "the application did not ask for the text; it is on the clipboard, press paste yourself".into(),
            ));
        }
        Ok(())
    }

    fn press_paste(&self, key: PasteKey) -> Result<()> {
        let mut down = vec![KEY_LEFTCTRL];
        if key == PasteKey::CtrlShiftV {
            down.push(KEY_LEFTSHIFT);
        }
        down.push(KEY_V);
        for code in &down {
            self.key(*code, true)?;
        }
        for code in down.iter().rev() {
            self.key(*code, false)?;
        }
        Ok(())
    }

    fn key(&self, code: i32, pressed: bool) -> Result<()> {
        let no_options: HashMap<&str, Value<'_>> = HashMap::new();
        self.conn
            .call_method(
                Some(DEST),
                PATH,
                Some(RD),
                "NotifyKeyboardKeycode",
                &(&self.session, no_options, code, u32::from(pressed)),
            )
            .map(|_| ())
            .map_err(|e| portal_error("pressing a key", e))
    }
}

fn spawn_transfer_thread(
    conn: Connection,
    session: OwnedObjectPath,
    transfers: MessageIterator,
    pending: Arc<Mutex<String>>,
    served: Arc<(Mutex<u64>, Condvar)>,
) {
    std::thread::spawn(move || {
        for message in transfers {
            let Ok(message) = message else { continue };
            let Ok((_session, _mime, serial)) = message
                .body()
                .deserialize::<(ObjectPath<'_>, String, u32)>()
            else {
                continue;
            };
            let ok = serve(&conn, &session, serial, &pending).is_ok();
            let _ = conn.call_method(
                Some(DEST),
                PATH,
                Some(CB),
                "SelectionWriteDone",
                &(&session, serial, ok),
            );
            let (lock, signal) = &*served;
            if let Ok(mut n) = lock.lock() {
                *n += 1;
                signal.notify_all();
            }
        }
    });
}

/// Hand the pending text to whoever asked for the clipboard.
fn serve(
    conn: &Connection,
    session: &OwnedObjectPath,
    serial: u32,
    pending: &Mutex<String>,
) -> Result<()> {
    let reply = conn
        .call_method(
            Some(DEST),
            PATH,
            Some(CB),
            "SelectionWrite",
            &(session, serial),
        )
        .map_err(|e| portal_error("opening the clipboard transfer", e))?;
    let fd: OwnedFd = reply
        .body()
        .deserialize()
        .map_err(|e| portal_error("reading the clipboard transfer", e))?;
    let mut file = std::fs::File::from(std::os::fd::OwnedFd::from(fd));
    let text = pending
        .lock()
        .map_err(|_| Error::Other("clipboard state is poisoned".into()))?
        .clone();
    file.write_all(text.as_bytes())
        .map_err(|e| Error::io("writing the clipboard transfer", e))
}

fn save_token(path: &Path, token: &str) {
    use std::os::unix::fs::PermissionsExt;
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(path, token).is_ok() {
        // The token restores a permission; keep it to the user.
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
}

/// Where the saved permission lives.
pub fn token_file() -> Result<PathBuf> {
    Ok(crate::paths::data_dir()?.join("input-permission"))
}

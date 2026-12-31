//! Inserting text into the focused window: set the portal clipboard, then press the paste keys.
//!
//! On GNOME this was the only method that delivered Hindi, Marathi and Urdu text (the spike): typing
//! Unicode keysyms is dropped by the compositor. One RemoteDesktop session carries both the keyboard
//! and the clipboard, and its permission is saved as a restore token, so the desktop asks once.

use super::portal::{self, DEST, PATH, options, portal_error, request};
use crate::config::PasteKey;
use crate::error::{Error, Result};
use crate::platform::{InsertStream, Inserter};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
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

/// How long to wait for the current clipboard text before giving up on restoring it.
const READ_WAIT: Duration = Duration::from_millis(600);

/// Never keep more than this much of the old clipboard.
const READ_LIMIT: u64 = 1 << 20;

pub struct Typist {
    conn: Connection,
    session: OwnedObjectPath,
    pending: Arc<Mutex<String>>,
    /// How many clipboard requests have been answered, and a way to wait for the next.
    served: Arc<(Mutex<u64>, Condvar)>,
    /// Whether this session currently owns the clipboard (so the text on it is `pending`).
    owns_clipboard: Arc<AtomicBool>,
    /// The text someone else last copied, read when they copied it (the portal's own answer to a
    /// later read was stale in testing). `None` for non-text or secret content.
    copied: Arc<Mutex<Option<String>>>,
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

        let owns_clipboard = Arc::new(AtomicBool::new(false));
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface(CB)
            .map_err(|e| portal_error("building a match rule", e))?
            .member("SelectionOwnerChanged")
            .map_err(|e| portal_error("building a match rule", e))?
            .path(PATH)
            .map_err(|e| portal_error("building a match rule", e))?
            .build();
        let owner_changes = MessageIterator::for_match_rule(rule, conn, Some(16))
            .map_err(|e| portal_error("listening for clipboard changes", e))?;
        let copied = Arc::new(Mutex::new(None));
        spawn_owner_thread(
            conn.clone(),
            session.clone(),
            owner_changes,
            owns_clipboard.clone(),
            copied.clone(),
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
            owns_clipboard,
            copied,
        })
    }

    /// Put `text` on the clipboard and press the paste keys, then wait for the application to take
    /// it. With `restore`, the text that was on the clipboard before is put back afterwards.
    pub fn paste(&self, text: &str, delay: Duration, key: PasteKey, restore: bool) -> Result<()> {
        // Read the old clipboard first: once we own the selection it is gone.
        let previous = if restore { self.read_text() } else { None };

        self.paste_once(text, delay, key)?;

        if let Some(previous) = previous {
            self.put_back(&previous);
        }
        Ok(())
    }

    /// Set the clipboard to `text`, press the paste keys, and wait until the application has asked
    /// for it. Does not touch what was on the clipboard before.
    fn paste_once(&self, text: &str, delay: Duration, key: PasteKey) -> Result<()> {
        let before = self.set_text(text).inspect_err(restart_if_session_ended)?;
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

    /// Give the clipboard its earlier text back, once the application has finished with ours.
    fn put_back(&self, previous: &str) {
        std::thread::sleep(Duration::from_millis(80));
        match self.set_text(previous) {
            Ok(_) => log::debug!(
                "clipboard restored ({} characters)",
                previous.chars().count()
            ),
            Err(e) => log::warn!("could not restore the clipboard: {e}"),
        }
    }

    /// Offer `text` as the clipboard. Returns the count of served requests before the change.
    fn set_text(&self, text: &str) -> Result<u64> {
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
        Ok(before)
    }

    /// The text that was on the clipboard before we change it, if it was text.
    fn read_text(&self) -> Option<String> {
        if self.owns_clipboard.load(Ordering::SeqCst) {
            // Our own earlier text is still there.
            let text = self.pending.lock().ok()?.clone();
            return (!text.is_empty()).then_some(text);
        }
        self.copied.lock().ok()?.clone()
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

/// A live dictation: the clipboard's text is read once, every sentence is pasted through the
/// clipboard, and the old text is put back once at the end.
struct TypistStream<'a> {
    typist: &'a Typist,
    delay: Duration,
    key: PasteKey,
    /// The text to give back, if the user wanted that and there was some.
    previous: Option<String>,
}

impl InsertStream for TypistStream<'_> {
    fn push(&mut self, text: &str) -> Result<()> {
        self.typist.paste_once(text, self.delay, self.key)
    }

    fn finish(self: Box<Self>) {
        let Some(previous) = self.previous else {
            return;
        };
        // If the user copied something else while dictating, the clipboard is theirs now: leave it.
        if self.typist.owns_clipboard.load(Ordering::SeqCst) {
            self.typist.put_back(&previous);
        } else {
            log::debug!("the clipboard changed during the dictation; leaving it");
        }
    }
}

/// The desktop can end our input session behind our back (seen once on GNOME: the compositor said
/// the session no longer existed). Nothing can be pasted after that and no call brings it back, so
/// start over. The input permission is remembered, so this needs no dialog. The text being pasted
/// is lost; the next dictation works.
fn restart_if_session_ended(error: &Error) {
    if is_session_ended(error) {
        log::error!("the desktop ended the input session; restarting");
        let failed = crate::instance::restart();
        log::error!("{failed}");
    }
}

fn is_session_ended(error: &Error) -> bool {
    error.to_string().contains("Invalid session")
}

/// Follow clipboard ownership. When someone else copies text, read it straight away, so it can be
/// put back after a dictation.
impl Inserter for Typist {
    fn begin<'a>(
        &'a self,
        delay: Duration,
        key: PasteKey,
        restore: bool,
    ) -> Result<Box<dyn InsertStream + 'a>> {
        Ok(Box::new(TypistStream {
            typist: self,
            delay,
            key,
            previous: if restore { self.read_text() } else { None },
        }))
    }

    fn paste(&self, text: &str, delay: Duration, key: PasteKey, restore: bool) -> Result<()> {
        Typist::paste(self, text, delay, key, restore)
    }
}

fn spawn_owner_thread(
    conn: Connection,
    session: OwnedObjectPath,
    changes: MessageIterator,
    owns: Arc<AtomicBool>,
    copied: Arc<Mutex<Option<String>>>,
) {
    std::thread::spawn(move || {
        for message in changes {
            let Ok(message) = message else { continue };
            let Ok((_session, details)) = message
                .body()
                .deserialize::<(ObjectPath<'_>, HashMap<String, zbus::zvariant::OwnedValue>)>()
            else {
                continue;
            };
            let mine = details
                .get("session_is_owner")
                .and_then(|v| bool::try_from(v.try_clone().ok()?).ok())
                .unwrap_or(false);
            owns.store(mine, Ordering::SeqCst);
            if mine {
                continue;
            }
            let mimes: Vec<String> = details
                .get("mime_types")
                .and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok())
                .unwrap_or_default();
            let mime = text_mime(&mimes);
            log::debug!("clipboard offers {} formats; reading {mime:?}", mimes.len());
            let text = mime.and_then(|mime| read_selection(&conn, &session, mime));
            log::debug!(
                "clipboard changed: {}",
                text.as_ref().map_or("no text kept".to_owned(), |t| format!(
                    "{} characters kept",
                    t.chars().count()
                ))
            );
            if let Ok(mut slot) = copied.lock() {
                *slot = text;
            }
        }
    });
}

/// Which of the offered formats to read as text, or `None` if it is not text or is marked secret.
fn text_mime(offered: &[String]) -> Option<&'static str> {
    if offered.iter().any(|m| m.contains("passwordManagerHint")) {
        return None;
    }
    ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"]
        .into_iter()
        .find(|wanted| offered.iter().any(|m| m == wanted))
}

/// Read the current selection as UTF-8 text, giving up quickly if its owner is slow.
fn read_selection(conn: &Connection, session: &OwnedObjectPath, mime: &str) -> Option<String> {
    let reply = conn
        .call_method(
            Some(DEST),
            PATH,
            Some(CB),
            "SelectionRead",
            &(session, mime),
        )
        .map_err(|e| log::debug!("clipboard not readable: {e}"))
        .ok()?;
    let fd: OwnedFd = reply
        .body()
        .deserialize()
        .map_err(|e| log::debug!("clipboard read gave no descriptor: {e}"))
        .ok()?;
    let file = std::fs::File::from(std::os::fd::OwnedFd::from(fd));
    // The owner writes at its own pace, so read on a thread we can abandon.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = file.take(READ_LIMIT).read_to_end(&mut bytes);
        let _ = tx.send(bytes);
    });
    let bytes = rx
        .recv_timeout(READ_WAIT)
        .map_err(|_| log::debug!("clipboard read timed out"))
        .ok()?;
    log::debug!("clipboard read returned {} bytes", bytes.len());
    let text = String::from_utf8(bytes).ok()?;
    (!text.is_empty()).then_some(text)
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

#[cfg(test)]
mod tests {
    #[test]
    fn a_session_the_desktop_ended_is_recognised_by_its_error() {
        let ended = Error::Portal(
            "setting the clipboard: org.freedesktop.DBus.Error.AccessDenied: Invalid session"
                .into(),
        );
        assert!(is_session_ended(&ended));
        let other = Error::Portal("the application did not ask for the text".into());
        assert!(!is_session_ended(&other));
    }

    use super::{Error, is_session_ended, text_mime};

    fn offered(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn plain_text_is_read_in_the_best_available_format() {
        let both = offered(&["UTF8_STRING", "text/plain", "text/plain;charset=utf-8"]);
        assert_eq!(text_mime(&both), Some("text/plain;charset=utf-8"));
        assert_eq!(
            text_mime(&offered(&["STRING", "UTF8_STRING"])),
            Some("UTF8_STRING")
        );
    }

    #[test]
    fn images_and_secrets_are_not_kept() {
        assert_eq!(text_mime(&offered(&["image/png"])), None);
        assert_eq!(text_mime(&offered(&[])), None);
        let secret = offered(&["text/plain;charset=utf-8", "x-kde-passwordManagerHint"]);
        assert_eq!(text_mime(&secret), None);
    }
}

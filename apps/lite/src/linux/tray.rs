//! The status icon: a StatusNotifierItem with a small menu (language, quit).
//!
//! Plain GNOME shows no tray; it needs the AppIndicator extension. So the tray is optional by
//! nature: if no host is listening, we say so once and keep dictating, and if the extension is
//! enabled later, the icon appears then (we register again when the watcher shows up).
//!
//! The protocol is two D-Bus interfaces: `org.kde.StatusNotifierItem` (the icon) and
//! `com.canonical.dbusmenu` (the menu). Only the parts desktops actually read are implemented.

use crate::platform::{Event, Status};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type as MessageType;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{Dict, ObjectPath, OwnedValue, StructureBuilder, Value};
use zbus::{MatchRule, interface};

const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";

const QUIT_ID: i32 = 99;
const FIRST_LANGUAGE_ID: i32 = 10;

type Pixmaps = Vec<(i32, i32, Vec<u8>)>;
/// `(id, properties, children)`, the shape the menu protocol uses for a layout node.
type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

/// What the icon and menu show, shared by both interfaces and the daemon.
struct Shared {
    status: Status,
    language: String,
    /// `(name, code)` for each language of the pack.
    languages: Vec<(&'static str, &'static str)>,
    /// Bumped whenever the menu changes, so hosts know to ask again.
    revision: AtomicU32,
}

impl Shared {
    fn status_text(&self) -> &'static str {
        match self.status {
            Status::Loading => "starting",
            Status::Idle => "ready",
            Status::Listening => "listening",
            Status::Working => "recognising",
        }
    }

    fn language_name(&self) -> &str {
        self.languages
            .iter()
            .find(|(_, code)| *code == self.language)
            .map_or(self.language.as_str(), |(name, _)| *name)
    }

    fn icon(&self) -> &'static str {
        match self.status {
            Status::Loading => "emblem-synchronizing-symbolic",
            Status::Idle => "audio-input-microphone-symbolic",
            Status::Listening => "media-record-symbolic",
            Status::Working => "view-refresh-symbolic",
        }
    }
}

struct Item {
    shared: Arc<Mutex<Shared>>,
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> String {
        "ApplicationStatus".into()
    }
    #[zbus(property)]
    fn id(&self) -> String {
        "swaraq-lite".into()
    }
    #[zbus(property)]
    fn title(&self) -> String {
        "Swaraq Lite".into()
    }
    #[zbus(property)]
    fn status(&self) -> String {
        "Active".into()
    }
    #[zbus(property)]
    fn window_id(&self) -> u32 {
        0
    }
    #[zbus(property)]
    fn icon_name(&self) -> String {
        self.shared
            .lock()
            .map_or(String::new(), |s| s.icon().into())
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Pixmaps {
        Vec::new()
    }
    #[zbus(property)]
    fn overlay_icon_name(&self) -> String {
        String::new()
    }
    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> Pixmaps {
        Vec::new()
    }
    #[zbus(property)]
    fn attention_icon_name(&self) -> String {
        String::new()
    }
    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Pixmaps {
        Vec::new()
    }
    #[zbus(property)]
    fn attention_movie_name(&self) -> String {
        String::new()
    }
    #[zbus(property)]
    fn tool_tip(&self) -> (String, Pixmaps, String, String) {
        let (icon, text) = self
            .shared
            .lock()
            .map_or((String::new(), String::new()), |s| {
                (
                    s.icon().to_owned(),
                    format!("{}, language: {}", s.status_text(), s.language_name()),
                )
            });
        (icon, Vec::new(), "Swaraq Lite".into(), text)
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        ObjectPath::from_static_str_unchecked(MENU_PATH)
    }

    fn context_menu(&self, _x: i32, _y: i32) {}
    fn activate(&self, _x: i32, _y: i32) {}
    fn secondary_activate(&self, _x: i32, _y: i32) {}
    fn scroll(&self, _delta: i32, _orientation: String) {}

    #[zbus(signal)]
    async fn new_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

struct Menu {
    shared: Arc<Mutex<Shared>>,
    events: Mutex<Sender<Event>>,
}

/// One entry: its id, and the properties the menu protocol wants.
fn entries(shared: &Shared) -> Vec<(i32, HashMap<String, Value<'static>>)> {
    let prop = |pairs: Vec<(&str, Value<'static>)>| {
        pairs
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect::<HashMap<_, _>>()
    };
    let mut list = vec![
        (
            1,
            prop(vec![
                (
                    "label",
                    Value::from(format!(
                        "Swaraq Lite: {} ({})",
                        shared.status_text(),
                        shared.language_name()
                    )),
                ),
                ("enabled", Value::from(false)),
            ]),
        ),
        (2, prop(vec![("type", Value::from("separator"))])),
    ];
    for (n, (name, code)) in shared.languages.iter().enumerate() {
        list.push((
            FIRST_LANGUAGE_ID + n as i32,
            prop(vec![
                ("label", Value::from((*name).to_owned())),
                ("toggle-type", Value::from("radio")),
                (
                    "toggle-state",
                    Value::from(i32::from(*code == shared.language)),
                ),
            ]),
        ));
    }
    list.push((3, prop(vec![("type", Value::from("separator"))])));
    list.push((QUIT_ID, prop(vec![("label", Value::from("Quit"))])));
    list
}

fn dict(props: HashMap<String, Value<'static>>) -> Dict<'static, 'static> {
    Dict::from(props)
}

/// A layout node: `(id, properties, children)`, children being variants holding nodes.
fn node(
    id: i32,
    props: HashMap<String, Value<'static>>,
    children: Vec<OwnedValue>,
) -> Value<'static> {
    let children: Vec<Value<'static>> = children.into_iter().map(Value::from).collect();
    Value::Structure(
        StructureBuilder::new()
            .add_field(id)
            .add_field(Value::Dict(dict(props)))
            .add_field(children)
            .build()
            .expect("a layout node always has fields"),
    )
}

#[interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }
    #[zbus(property)]
    fn text_direction(&self) -> String {
        "ltr".into()
    }
    #[zbus(property)]
    fn status(&self) -> String {
        "normal".into()
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    fn get_layout(&self, _parent: i32, _depth: i32, _properties: Vec<String>) -> (u32, Layout) {
        let Ok(shared) = self.shared.lock() else {
            return (0, (0, HashMap::new(), Vec::new()));
        };
        let children = entries(&shared)
            .into_iter()
            .filter_map(|(id, props)| OwnedValue::try_from(node(id, props, Vec::new())).ok())
            .collect();
        let mut root = HashMap::new();
        if let Ok(v) = OwnedValue::try_from(Value::from("submenu")) {
            root.insert("children-display".to_owned(), v);
        }
        (shared.revision.load(Ordering::SeqCst), (0, root, children))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        _properties: Vec<String>,
    ) -> Vec<(i32, HashMap<String, OwnedValue>)> {
        let Ok(shared) = self.shared.lock() else {
            return Vec::new();
        };
        entries(&shared)
            .into_iter()
            .filter(|(id, _)| ids.is_empty() || ids.contains(id))
            .map(|(id, props)| {
                let props = props
                    .into_iter()
                    .filter_map(|(k, v)| Some((k, OwnedValue::try_from(v).ok()?)))
                    .collect();
                (id, props)
            })
            .collect()
    }

    fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<OwnedValue> {
        let shared = self
            .shared
            .lock()
            .map_err(|_| zbus::fdo::Error::Failed("menu state is poisoned".into()))?;
        entries(&shared)
            .into_iter()
            .find(|(i, _)| *i == id)
            .and_then(|(_, mut props)| props.remove(&name))
            .and_then(|v| OwnedValue::try_from(v).ok())
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("no such property".into()))
    }

    fn event(&self, id: i32, event_id: String, _data: Value<'_>, _timestamp: u32) {
        if event_id != "clicked" {
            return;
        }
        let event = if id == QUIT_ID {
            Event::Quit
        } else if id >= FIRST_LANGUAGE_ID {
            let code = self.shared.lock().ok().and_then(|s| {
                s.languages
                    .get((id - FIRST_LANGUAGE_ID) as usize)
                    .map(|(_, code)| (*code).to_owned())
            });
            match code {
                Some(code) => Event::SetLanguage(code),
                None => return,
            }
        } else {
            return;
        };
        if let Ok(sender) = self.events.lock() {
            let _ = sender.send(event);
        }
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    #[zbus(signal)]
    async fn layout_updated(
        emitter: &SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;
}

pub struct Tray {
    conn: Connection,
    shared: Arc<Mutex<Shared>>,
}

impl Tray {
    /// Publish the icon. Never fails the app: without a tray host the icon simply is not shown.
    pub fn start(
        languages: Vec<(&'static str, &'static str)>,
        language: &str,
        events: Sender<Event>,
    ) -> Option<Self> {
        match Self::try_start(languages, language, events) {
            Ok(tray) => Some(tray),
            Err(e) => {
                log::warn!("no tray icon: {e}");
                None
            }
        }
    }

    fn try_start(
        languages: Vec<(&'static str, &'static str)>,
        language: &str,
        events: Sender<Event>,
    ) -> zbus::Result<Self> {
        let shared = Arc::new(Mutex::new(Shared {
            status: Status::Loading,
            language: language.to_owned(),
            languages,
            revision: AtomicU32::new(1),
        }));
        let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
        let conn = zbus::blocking::connection::Builder::session()?
            .name(name.as_str())?
            .serve_at(
                ITEM_PATH,
                Item {
                    shared: shared.clone(),
                },
            )?
            .serve_at(
                MENU_PATH,
                Menu {
                    shared: shared.clone(),
                    events: Mutex::new(events),
                },
            )?
            .build()?;

        // Follow the watcher: register now if it exists, and again whenever it (re)appears.
        let rule = MatchRule::builder()
            .msg_type(MessageType::Signal)
            .sender("org.freedesktop.DBus")?
            .interface("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?
            .arg(0, WATCHER)?
            .build();
        let changes = MessageIterator::for_match_rule(rule, &conn, Some(8))?;
        if watcher_present(&conn) {
            register(&conn, &name);
        } else {
            log::info!(
                "no tray host is running; the icon appears if one starts \
                 (GNOME needs the AppIndicator extension)"
            );
        }
        let watcher_conn = conn.clone();
        std::thread::spawn(move || {
            for message in changes {
                let Ok(message) = message else { continue };
                let Ok((_name, _old, new)) =
                    message.body().deserialize::<(String, String, String)>()
                else {
                    continue;
                };
                if !new.is_empty() {
                    register(&watcher_conn, &name);
                }
            }
        });
        Ok(Self { conn, shared })
    }

    /// Update what the icon, tooltip and menu show.
    fn update(&self, change: impl FnOnce(&mut Shared)) {
        let revision = {
            let Ok(mut shared) = self.shared.lock() else {
                return;
            };
            change(&mut shared);
            shared.revision.fetch_add(1, Ordering::SeqCst) + 1
        };
        let server = self.conn.object_server();
        if let Ok(item) = server.interface::<_, Item>(ITEM_PATH) {
            let _ = zbus::block_on(Item::new_icon(item.signal_emitter()));
            let _ = zbus::block_on(Item::new_tool_tip(item.signal_emitter()));
        }
        if let Ok(menu) = server.interface::<_, Menu>(MENU_PATH) {
            let _ = zbus::block_on(Menu::layout_updated(menu.signal_emitter(), revision, 0));
        }
    }

    pub fn set_status(&self, status: Status) {
        self.update(|s| s.status = status);
    }

    pub fn set_language(&self, code: &str) {
        self.update(|s| s.language = code.to_owned());
    }
}

/// Whether something is listening for tray icons right now.
pub fn host_present() -> bool {
    Connection::session().is_ok_and(|conn| watcher_present(&conn))
}

fn watcher_present(conn: &Connection) -> bool {
    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "NameHasOwner",
        &WATCHER,
    )
    .ok()
    .and_then(|m| m.body().deserialize::<bool>().ok())
    .unwrap_or(false)
}

fn register(conn: &Connection, name: &str) {
    let result = conn.call_method(
        Some(WATCHER),
        "/StatusNotifierWatcher",
        Some(WATCHER),
        "RegisterStatusNotifierItem",
        &name,
    );
    match result {
        Ok(_) => log::info!("tray icon registered"),
        Err(e) => log::warn!("could not register the tray icon: {e}"),
    }
}

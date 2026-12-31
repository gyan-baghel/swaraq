//! The status icon: a StatusNotifierItem with a small menu (status, language and mode drop-downs,
//! shortcuts, quit).
//!
//! Plain GNOME shows no tray; it needs the AppIndicator extension. So the tray is optional by
//! nature: if no host is listening, we say so once and keep dictating, and if the extension is
//! enabled later, the icon appears then (we register again when the watcher shows up).
//!
//! The protocol is two D-Bus interfaces: `org.kde.StatusNotifierItem` (the icon) and
//! `com.canonical.dbusmenu` (the menu). Only the parts desktops actually read are implemented.

use crate::config::Decoding;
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

const HEADER_ID: i32 = 1;
const LANGUAGE_MENU_ID: i32 = 3;
const MODE_MENU_ID: i32 = 4;
const QUIT_ID: i32 = 99;
const FIRST_LANGUAGE_ID: i32 = 10;
const WHEN_RELEASED_ID: i32 = 60;
const WHILE_SPEAKING_ID: i32 = 61;
const SHORTCUTS_ID: i32 = 62;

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
    /// When text is inserted: the menu shows the current one.
    decoding: Decoding,
    /// Provisional text of a live dictation, shown in the tooltip while it is not empty.
    partial: String,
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
            Status::Loading => "content-loading-symbolic",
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
        "vanuku-dictate".into()
    }
    #[zbus(property)]
    fn title(&self) -> String {
        "Vanuku Dictate".into()
    }
    #[zbus(property)]
    fn status(&self) -> String {
        "Active".into()
    }
    #[zbus(property)]
    fn window_id(&self) -> i32 {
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
                let text = if s.partial.is_empty() {
                    format!("{}, language: {}", s.status_text(), s.language_name())
                } else {
                    s.partial.clone()
                };
                (s.icon().to_owned(), text)
            });
        (icon, Vec::new(), "Vanuku Dictate".into(), text)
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

/// The shape of the menu: the top-level ids in order, each with the ids of its children.
///
/// ```text
/// Vanuku Dictate · ready                  (header, greyed, with the status icon)
/// ──────────
/// Language: Hindi          ▾           Hindi / Marathi / Urdu, as radio items
/// Mode: Live               ▸           Standard / Live (experimental)
/// ──────────
/// Change shortcuts…        (keyboard icon)
/// Quit                     (power icon)
/// ```
fn tree(shared: &Shared) -> Vec<(i32, Vec<i32>)> {
    let languages = (0..shared.languages.len())
        .map(|n| FIRST_LANGUAGE_ID + n as i32)
        .collect();
    vec![
        (HEADER_ID, Vec::new()),
        (2, Vec::new()),
        (LANGUAGE_MENU_ID, languages),
        (MODE_MENU_ID, vec![WHEN_RELEASED_ID, WHILE_SPEAKING_ID]),
        (5, Vec::new()),
        (SHORTCUTS_ID, Vec::new()),
        (QUIT_ID, Vec::new()),
    ]
}

/// Every entry of the menu, parents before their children: its id, and the properties the menu
/// protocol wants. `icon-name` is a symbolic icon of the desktop's theme, so it follows light and
/// dark. GNOME draws it at the right end of the row, and not at all on a row that has a submenu.
fn entries(shared: &Shared) -> Vec<(i32, HashMap<String, Value<'static>>)> {
    let prop = |pairs: Vec<(&str, Value<'static>)>| {
        pairs
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect::<HashMap<_, _>>()
    };
    let separator = || prop(vec![("type", Value::from("separator"))]);
    let submenu = |label: String| {
        prop(vec![
            ("label", Value::from(label)),
            ("children-display", Value::from("submenu")),
        ])
    };
    let mut list = vec![
        (
            HEADER_ID,
            prop(vec![
                (
                    "label",
                    Value::from(format!("Vanuku Dictate · {}", shared.status_text())),
                ),
                ("enabled", Value::from(false)),
                ("icon-name", Value::from(shared.icon())),
            ]),
        ),
        (2, separator()),
        (
            LANGUAGE_MENU_ID,
            submenu(format!("Language: {}", shared.language_name())),
        ),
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
    let mode = match shared.decoding {
        Decoding::OnRelease => "Standard",
        Decoding::Live => "Live",
    };
    list.push((MODE_MENU_ID, submenu(format!("Mode: {mode}"))));
    for (id, label, choice) in [
        (WHEN_RELEASED_ID, "Standard", Decoding::OnRelease),
        (WHILE_SPEAKING_ID, "Live (experimental)", Decoding::Live),
    ] {
        list.push((
            id,
            prop(vec![
                ("label", Value::from(label)),
                ("toggle-type", Value::from("radio")),
                (
                    "toggle-state",
                    Value::from(i32::from(shared.decoding == choice)),
                ),
            ]),
        ));
    }
    list.push((5, separator()));
    list.push((
        SHORTCUTS_ID,
        prop(vec![
            ("label", Value::from("Change shortcuts…")),
            ("icon-name", Value::from("input-keyboard-symbolic")),
        ]),
    ));
    list.push((
        QUIT_ID,
        prop(vec![
            ("label", Value::from("Quit")),
            ("icon-name", Value::from("system-shutdown-symbolic")),
        ]),
    ));
    list
}

fn dict(props: HashMap<String, Value<'static>>) -> Dict<'static, 'static> {
    Dict::from(props)
}

/// A layout node: `(id, properties, children)`, children being variants holding nodes.
///
/// The properties must be appended as a `Value` (`append_field`). `add_field(Value::Dict(..))` makes the
/// builder see a `v` and wrap the dictionary in a variant, which turns the node into `(ivav)`.
/// GNOME's AppIndicator extension then reads every item's properties as empty, so its menu
/// never refreshed a label or a radio dot after the first draw.
fn node(
    id: i32,
    props: HashMap<String, Value<'static>>,
    children: Vec<OwnedValue>,
) -> Value<'static> {
    let children: Vec<Value<'static>> = children.into_iter().map(Value::from).collect();
    Value::Structure(
        StructureBuilder::new()
            .add_field(id)
            .append_field(Value::Dict(dict(props)))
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
        let props: HashMap<i32, HashMap<String, Value<'static>>> =
            entries(&shared).into_iter().collect();
        let make = |id: i32, kids: &[i32]| -> Option<OwnedValue> {
            let kids = kids
                .iter()
                .filter_map(|kid| {
                    OwnedValue::try_from(node(*kid, props.get(kid)?.clone(), Vec::new())).ok()
                })
                .collect();
            OwnedValue::try_from(node(id, props.get(&id)?.clone(), kids)).ok()
        };
        let children = tree(&shared)
            .into_iter()
            .filter_map(|(id, kids)| make(id, &kids))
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
        log::debug!("tray menu: {event_id} on item {id}");
        if event_id != "clicked" {
            return;
        }
        let event = if id == QUIT_ID {
            Event::Quit
        } else if id == SHORTCUTS_ID {
            Event::EditShortcuts
        } else if id == WHEN_RELEASED_ID {
            Event::SetDecoding(Decoding::OnRelease)
        } else if id == WHILE_SPEAKING_ID {
            Event::SetDecoding(Decoding::Live)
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

    /// Never ask the host to fetch the menu again from here.
    ///
    /// GNOME's AppIndicator extension rebuilds a row with a submenu every time the menu is fetched
    /// (it re-applies `children-display`, and any such property change replaces the row). It asks
    /// `AboutToShow` as a drop-down opens, so answering `true` destroyed the drop-down the moment
    /// it opened. The extension already refetches by itself when it opens after a `LayoutUpdated`
    /// signal, which is what keeps the labels and ticks current.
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
            decoding: Decoding::OnRelease,
            partial: String::new(),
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

    pub fn set_decoding(&self, decoding: Decoding) {
        self.update(|s| s.decoding = decoding);
    }

    /// Show the provisional text of a live dictation in the tooltip. Only the tooltip changes, so
    /// the menu is not rebuilt for every word.
    pub fn set_partial(&self, text: &str) {
        let Ok(mut shared) = self.shared.lock() else {
            return;
        };
        if shared.partial == text {
            return;
        }
        shared.partial = text.to_owned();
        drop(shared);
        if let Ok(item) = self.conn.object_server().interface::<_, Item>(ITEM_PATH) {
            let _ = zbus::block_on(Item::new_tool_tip(item.signal_emitter()));
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(decoding: Decoding) -> Shared {
        Shared {
            status: Status::Idle,
            language: "hi".into(),
            languages: vec![("Hindi", "hi"), ("Marathi", "mr"), ("Urdu", "ur")],
            revision: AtomicU32::new(1),
            decoding,
            partial: String::new(),
        }
    }

    fn state_of(list: &[(i32, HashMap<String, Value<'static>>)], id: i32) -> Option<i32> {
        let (_, props) = list.iter().find(|(i, _)| *i == id)?;
        i32::try_from(props.get("toggle-state")?.clone()).ok()
    }

    #[test]
    fn the_menu_marks_the_current_insertion_mode() {
        let list = entries(&shared(Decoding::OnRelease));
        assert_eq!(state_of(&list, WHEN_RELEASED_ID), Some(1));
        assert_eq!(state_of(&list, WHILE_SPEAKING_ID), Some(0));
        let list = entries(&shared(Decoding::Live));
        assert_eq!(state_of(&list, WHEN_RELEASED_ID), Some(0));
        assert_eq!(state_of(&list, WHILE_SPEAKING_ID), Some(1));
    }

    #[test]
    fn opening_a_drop_down_does_not_make_the_host_rebuild_it() {
        let (events, _rx) = std::sync::mpsc::channel();
        let menu = Menu {
            shared: Arc::new(Mutex::new(shared(Decoding::Live))),
            events: Mutex::new(events),
        };
        for id in [0, LANGUAGE_MENU_ID, MODE_MENU_ID] {
            assert!(!menu.about_to_show(id));
        }
    }

    /// Regression: the nodes went out as `(ivav)`, with the properties wrapped in a variant, and
    /// GNOME's extension then saw every item without properties and never redrew a label or a dot.
    #[test]
    fn every_layout_node_is_the_dbusmenu_type_with_plain_properties() {
        let (events, _rx) = std::sync::mpsc::channel();
        let menu = Menu {
            shared: Arc::new(Mutex::new(shared(Decoding::Live))),
            events: Mutex::new(events),
        };
        let (_revision, (_id, _props, children)) = menu.get_layout(0, -1, Vec::new());
        assert!(!children.is_empty());
        for child in children {
            let value: &Value<'_> = &child;
            assert_eq!(value.value_signature().to_string(), "(ia{sv}av)");
        }
    }

    /// `(id, number of children)` for each top-level node of a reply to `GetLayout`.
    fn shape(menu: &Menu) -> Vec<(i32, usize)> {
        let (_revision, (_id, _props, children)) = menu.get_layout(0, -1, Vec::new());
        children
            .iter()
            .map(|child| {
                let value: &Value<'_> = child;
                let Value::Structure(node) = value else {
                    panic!("a layout node is a structure");
                };
                let [Value::I32(id), _props, Value::Array(kids)] = node.fields() else {
                    panic!("a layout node is (id, properties, children)");
                };
                for kid in kids.iter() {
                    let Value::Value(kid) = kid else {
                        panic!("children are variants");
                    };
                    assert_eq!(kid.value_signature().to_string(), "(ia{sv}av)");
                }
                (*id, kids.len())
            })
            .collect()
    }

    fn label_of(list: &[(i32, HashMap<String, Value<'static>>)], id: i32) -> String {
        let (_, props) = list.iter().find(|(i, _)| *i == id).expect("an entry");
        match props.get("label") {
            Some(Value::Str(label)) => label.to_string(),
            _ => String::new(),
        }
    }

    #[test]
    fn language_and_mode_are_drop_downs_with_their_choices_inside() {
        let (events, _rx) = std::sync::mpsc::channel();
        let menu = Menu {
            shared: Arc::new(Mutex::new(shared(Decoding::Live))),
            events: Mutex::new(events),
        };
        assert_eq!(
            shape(&menu),
            vec![
                (HEADER_ID, 0),
                (2, 0),
                (LANGUAGE_MENU_ID, 3), // Hindi, Marathi, Urdu
                (MODE_MENU_ID, 2),     // Standard, Live
                (5, 0),
                (SHORTCUTS_ID, 0),
                (QUIT_ID, 0),
            ]
        );
    }

    #[test]
    fn the_rows_say_the_status_the_language_and_the_mode() {
        let list = entries(&shared(Decoding::Live));
        assert_eq!(label_of(&list, HEADER_ID), "Vanuku Dictate · ready");
        assert_eq!(label_of(&list, LANGUAGE_MENU_ID), "Language: Hindi");
        assert_eq!(label_of(&list, MODE_MENU_ID), "Mode: Live");
        let list = entries(&shared(Decoding::OnRelease));
        assert_eq!(label_of(&list, MODE_MENU_ID), "Mode: Standard");
    }

    #[test]
    fn choosing_change_shortcuts_asks_the_daemon_to_open_the_editor() {
        let (events, rx) = std::sync::mpsc::channel();
        let menu = Menu {
            shared: Arc::new(Mutex::new(shared(Decoding::Live))),
            events: Mutex::new(events),
        };
        let ids: Vec<i32> = entries(&shared(Decoding::Live))
            .iter()
            .map(|(id, _)| *id)
            .collect();
        let at = |wanted| ids.iter().position(|id| *id == wanted);
        assert!(at(SHORTCUTS_ID) < at(QUIT_ID) && at(SHORTCUTS_ID).is_some());
        menu.event(SHORTCUTS_ID, "clicked".into(), Value::from(0_i32), 0);
        assert!(matches!(rx.try_recv(), Ok(Event::EditShortcuts)));
    }

    #[test]
    fn menu_ids_are_unique_and_do_not_overlap_the_languages() {
        let list = entries(&shared(Decoding::Live));
        let mut ids: Vec<i32> = list.iter().map(|(id, _)| *id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), before);
        // The mode items must stay clear of the language items of every pack.
        let most = crate::asr::catalog::PACKS
            .iter()
            .map(|pack| pack.languages.len())
            .max()
            .unwrap_or(0);
        assert!(FIRST_LANGUAGE_ID + (most as i32) < WHEN_RELEASED_ID);
    }
}

//! The status-bar icon: shows the state next to the language, and offers a language menu and Quit.
//!
//! AppKit objects belong to the main thread. The daemon runs on a worker thread, so the [`Ui`] it
//! holds never touches AppKit itself: it queues a closure on the main dispatch queue, and that
//! closure finds the icon in a thread-local that only the main thread can see.

use crate::error::{Error, Result};
use crate::platform::{Event, Status};
use dispatch2::DispatchQueue;
use objc2::DefinedClass;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSControlStateValueOff, NSControlStateValueOn,
    NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSObject, NSString, ns_string};
use std::cell::RefCell;
use std::sync::mpsc::Sender;

struct Ivars {
    /// The language codes, in menu order; a menu item's tag is an index into this.
    codes: Vec<String>,
    events: Sender<Event>,
}

define_class!(
    /// Receives the menu's actions.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "VanukuDictateMenuTarget"]
    #[ivars = Ivars]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(chooseLanguage:))]
        fn choose_language(&self, sender: &NSMenuItem) {
            let ivars = self.ivars();
            if let Some(code) = usize::try_from(sender.tag())
                .ok()
                .and_then(|i| ivars.codes.get(i))
            {
                let _ = ivars.events.send(Event::SetLanguage(code.clone()));
            }
        }

        #[unsafe(method(quit:))]
        fn quit(&self, _sender: Option<&AnyObject>) {
            let _ = self.ivars().events.send(Event::Quit);
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker, codes: Vec<String>, events: Sender<Event>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars { codes, events });
        // SAFETY: NSObject's `init`.
        unsafe { msg_send![super(this), init] }
    }
}

/// Everything the icon needs after it is built; lives in a thread-local of the main thread.
struct Icon {
    item: Retained<NSStatusItem>,
    header: Retained<NSMenuItem>,
    languages: Vec<(String, Retained<NSMenuItem>)>,
    // The menu keeps only a weak reference to its target, so the icon must hold it.
    _target: Retained<Target>,
    status: Status,
    language: String,
}

thread_local! {
    static ICON: RefCell<Option<Icon>> = const { RefCell::new(None) };
}

fn glyph(status: Status) -> &'static str {
    match status {
        Status::Loading => "…",
        Status::Idle => "🎙",
        Status::Listening => "🔴",
        Status::Working => "⌛",
    }
}

fn describe(status: Status) -> &'static str {
    match status {
        Status::Loading => "Vanuku Dictate: loading the model",
        Status::Idle => "Vanuku Dictate: ready",
        Status::Listening => "Vanuku Dictate: listening",
        Status::Working => "Vanuku Dictate: recognising",
    }
}

impl Icon {
    fn refresh(&self, mtm: MainThreadMarker) {
        if let Some(button) = self.item.button(mtm) {
            let title = format!("{} {}", glyph(self.status), self.language.to_uppercase());
            button.setTitle(&NSString::from_str(&title));
        }
        self.header
            .setTitle(&NSString::from_str(describe(self.status)));
        for (code, item) in &self.languages {
            item.setState(if *code == self.language {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        }
    }
}

/// Run `change` on the icon, on the main thread, when the main run loop gets to it.
fn on_main(change: impl FnOnce(&mut Icon, MainThreadMarker) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        ICON.with(|icon| {
            if let Some(icon) = icon.borrow_mut().as_mut() {
                change(icon, mtm);
                icon.refresh(mtm);
            }
        });
    });
}

pub fn set_status(status: Status) {
    on_main(move |icon, _| icon.status = status);
}

pub fn set_language(code: &str) {
    let code = code.to_owned();
    on_main(move |icon, _| icon.language = code);
}

/// The icon, before it is built. Building and running it must happen on the main thread.
pub struct Tray {
    languages: Vec<(&'static str, &'static str)>,
    language: String,
    events: Sender<Event>,
}

impl Tray {
    pub fn new(
        languages: Vec<(&'static str, &'static str)>,
        language: &str,
        events: Sender<Event>,
    ) -> Self {
        Self {
            languages,
            language: language.to_owned(),
            events,
        }
    }

    /// Build the icon and run the AppKit event loop. Returns only if the loop is stopped; the
    /// daemon ends the process when it finishes.
    pub fn run(self) -> Result<()> {
        let mtm = MainThreadMarker::new().ok_or_else(|| {
            Error::Other("the status bar icon must be created on the main thread".into())
        })?;
        let app = NSApplication::sharedApplication(mtm);
        // No Dock icon and no menu bar of our own.
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

        let codes: Vec<String> = self
            .languages
            .iter()
            .map(|(_, c)| (*c).to_owned())
            .collect();
        let target = Target::new(mtm, codes, self.events);
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);

        // SAFETY: the selectors exist on `Target`, and the key equivalent is a plain string.
        let header = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                mtm.alloc(),
                ns_string!("Vanuku Dictate"),
                None,
                ns_string!(""),
            )
        };
        header.setEnabled(false);
        menu.addItem(&header);
        menu.addItem(&NSMenuItem::separatorItem(mtm));

        let mut languages = Vec::new();
        for (index, (name, code)) in self.languages.iter().enumerate() {
            // SAFETY: as above; the action is implemented by `Target`.
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    mtm.alloc(),
                    &NSString::from_str(name),
                    Some(sel!(chooseLanguage:)),
                    ns_string!(""),
                )
            };
            item.setTag(index as isize);
            // SAFETY: `Target` outlives the menu, because the icon keeps it.
            unsafe { item.setTarget(Some(&target)) };
            menu.addItem(&item);
            languages.push(((*code).to_owned(), item));
        }

        menu.addItem(&NSMenuItem::separatorItem(mtm));
        // SAFETY: as above.
        let quit = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                mtm.alloc(),
                ns_string!("Quit Vanuku Dictate"),
                Some(sel!(quit:)),
                ns_string!(""),
            )
        };
        // SAFETY: as above.
        unsafe { quit.setTarget(Some(&target)) };
        menu.addItem(&quit);

        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        item.setMenu(Some(&menu));

        let icon = Icon {
            item,
            header,
            languages,
            _target: target,
            status: Status::Loading,
            language: self.language,
        };
        icon.refresh(mtm);
        ICON.with(|slot| *slot.borrow_mut() = Some(icon));

        app.run();
        Ok(())
    }
}

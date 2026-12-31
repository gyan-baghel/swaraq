//! The notification-area icon: shows the state, offers a language menu and Quit, and carries the
//! balloon notifications.
//!
//! The icon lives on its own thread with a hidden window, because a window belongs to the thread
//! that made it and must run a message loop. Other threads change the icon by updating a shared
//! state and posting a message to that window.

use crate::platform::{Event, Status, Ui};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, IDI_APPLICATION, IDI_ERROR, IDI_INFORMATION,
    IDI_QUESTION, LoadIconW, MF_CHECKED, MF_SEPARATOR, MF_STRING, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_CLOSE, WM_DESTROY, WM_LBUTTONUP,
    WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};

/// The icon's own notification message.
const WM_TRAY: u32 = WM_APP + 1;
/// Posted to redraw the icon and tooltip from the shared state.
const WM_REFRESH: u32 = WM_APP + 2;
/// Posted to show the pending balloon.
const WM_BALLOON: u32 = WM_APP + 3;

const ICON_ID: u32 = 1;
const QUIT_COMMAND: usize = 99;
const FIRST_LANGUAGE_COMMAND: usize = 10;

struct Shared {
    status: Status,
    language: String,
    /// `(name, code)` for each language of the pack.
    languages: Vec<(&'static str, &'static str)>,
    events: Sender<Event>,
    balloon: Option<(String, String)>,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);
/// The hidden window, as an integer so it can sit in a static. Zero means none.
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// What the daemon sees when the tray is turned off: messages go to the log, nothing else.
pub struct LogOnly;

impl Ui for LogOnly {
    fn notify(&self, summary: &str, body: &str) {
        log::info!("{summary}: {body}");
    }
    fn set_status(&self, _status: Status) {}
    fn set_language(&self, _code: &str) {}
}

struct TrayUi;

impl Ui for TrayUi {
    fn notify(&self, summary: &str, body: &str) {
        log::info!("{summary}: {body}");
        with_shared(|s| s.balloon = Some((summary.to_owned(), body.to_owned())));
        post(WM_BALLOON);
    }

    fn set_status(&self, status: Status) {
        with_shared(|s| s.status = status);
        post(WM_REFRESH);
    }

    fn set_language(&self, code: &str) {
        with_shared(|s| s.language = code.to_owned());
        post(WM_REFRESH);
    }
}

fn with_shared<R>(f: impl FnOnce(&mut Shared) -> R) -> Option<R> {
    SHARED.lock().ok()?.as_mut().map(f)
}

fn post(message: u32) {
    let window = WINDOW.load(Ordering::SeqCst);
    if window != 0 {
        // SAFETY: posting to a window handle is safe even if the window has gone; it just fails.
        unsafe { PostMessageW(window as HWND, message, 0, 0) };
    }
}

/// Start the icon. If it cannot be created the daemon still works, only without an icon.
pub fn start(
    languages: Vec<(&'static str, &'static str)>,
    language: &str,
    events: Sender<Event>,
) -> Arc<dyn Ui> {
    if let Ok(mut shared) = SHARED.lock() {
        *shared = Some(Shared {
            status: Status::Loading,
            language: language.to_owned(),
            languages,
            events,
            balloon: None,
        });
    }
    let (ready_tx, ready_rx) = mpsc::channel::<bool>();
    let spawned = std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || run_window(ready_tx));
    match (spawned, ready_rx.recv_timeout(Duration::from_secs(5))) {
        (Ok(_), Ok(true)) => Arc::new(TrayUi),
        _ => {
            log::warn!("no tray icon could be created; continuing without one");
            Arc::new(LogOnly)
        }
    }
}

/// Take the icon away. Without this a ghost icon stays in the notification area until the mouse
/// passes over it.
pub fn remove() {
    post(WM_CLOSE);
    // Give the window thread a moment to delete the icon before the process exits.
    std::thread::sleep(Duration::from_millis(150));
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Copy `text` into a fixed-size, NUL-terminated UTF-16 field, cutting it if it is too long.
fn fill<const N: usize>(field: &mut [u16; N], text: &str) {
    let mut written = 0;
    for unit in text.encode_utf16().take(N - 1) {
        field[written] = unit;
        written += 1;
    }
    field[written] = 0;
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    // SAFETY: NOTIFYICONDATAW is plain data; all-zero is a valid empty value.
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = ICON_ID;
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = WM_TRAY;
    let (status, tip) = with_shared(|s| {
        let name = s
            .languages
            .iter()
            .find(|(_, code)| *code == s.language)
            .map_or(s.language.as_str(), |(name, _)| *name);
        let state = match s.status {
            Status::Loading => "starting",
            Status::Idle => "ready",
            Status::Listening => "listening",
            Status::Working => "recognising",
        };
        (s.status, format!("Vanuku Dictate: {state} ({name})"))
    })
    .unwrap_or((Status::Loading, "Vanuku Dictate".to_owned()));
    // Stock icons: nothing to ship, and the state is readable at a glance.
    let stock = match status {
        Status::Loading => IDI_QUESTION,
        Status::Idle => IDI_APPLICATION,
        Status::Listening => IDI_ERROR,
        Status::Working => IDI_INFORMATION,
    };
    // SAFETY: a null instance with a stock icon id loads a system icon.
    data.hIcon = unsafe { LoadIconW(std::ptr::null_mut(), stock) };
    fill(&mut data.szTip, &tip);
    data
}

fn run_window(ready: Sender<bool>) {
    // SAFETY: plain Win32 window creation and message loop, all on this thread.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class_name = wide("VanukuDictateTray");
        let class = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&class);
        let title = wide("Vanuku Dictate");
        let window = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if window.is_null() {
            let _ = ready.send(false);
            return;
        }
        WINDOW.store(window as isize, Ordering::SeqCst);
        let added = Shell_NotifyIconW(NIM_ADD, &icon_data(window));
        let _ = ready.send(added != 0);
        if added == 0 {
            WINDOW.store(0, Ordering::SeqCst);
            DestroyWindow(window);
            return;
        }
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: called by Windows on the window's own thread with valid arguments.
    unsafe {
        match message {
            WM_REFRESH => {
                Shell_NotifyIconW(NIM_MODIFY, &icon_data(window));
                0
            }
            WM_BALLOON => {
                if let Some(Some((title, body))) = with_shared(|s| s.balloon.take()) {
                    let mut data = icon_data(window);
                    data.uFlags |= NIF_INFO;
                    data.dwInfoFlags = NIIF_INFO;
                    fill(&mut data.szInfoTitle, &title);
                    fill(&mut data.szInfo, &body);
                    Shell_NotifyIconW(NIM_MODIFY, &data);
                }
                0
            }
            WM_TRAY => {
                let mouse = lparam as u32;
                if mouse == WM_RBUTTONUP || mouse == WM_LBUTTONUP {
                    show_menu(window);
                }
                0
            }
            WM_CLOSE => {
                DestroyWindow(window);
                0
            }
            WM_DESTROY => {
                Shell_NotifyIconW(NIM_DELETE, &icon_data(window));
                WINDOW.store(0, Ordering::SeqCst);
                PostQuitMessage(0);
                0
            }
            _ => {
                // After Explorer restarts, every icon has to be added again.
                static TASKBAR_CREATED: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
                let restart = *TASKBAR_CREATED
                    .get_or_init(|| RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
                if message == restart {
                    Shell_NotifyIconW(NIM_ADD, &icon_data(window));
                    return 0;
                }
                DefWindowProcW(window, message, wparam, lparam)
            }
        }
    }
}

/// The language list and Quit, shown where the user clicked.
fn show_menu(window: HWND) {
    let Some((languages, current)) = with_shared(|s| (s.languages.clone(), s.language.clone()))
    else {
        return;
    };
    // SAFETY: standard popup-menu sequence on the window's own thread.
    unsafe {
        let menu = CreatePopupMenu();
        for (n, (name, code)) in languages.iter().enumerate() {
            let flags = if *code == current {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            AppendMenuW(menu, flags, FIRST_LANGUAGE_COMMAND + n, wide(name).as_ptr());
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, QUIT_COMMAND, wide("Quit").as_ptr());

        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        // Without this the menu does not close when the user clicks elsewhere.
        SetForegroundWindow(window);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            window,
            std::ptr::null(),
        ) as usize;
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);

        let event = if command == QUIT_COMMAND {
            Some(Event::Quit)
        } else if command >= FIRST_LANGUAGE_COMMAND {
            languages
                .get(command - FIRST_LANGUAGE_COMMAND)
                .map(|(_, code)| Event::SetLanguage((*code).to_owned()))
        } else {
            None
        };
        if let Some(event) = event {
            with_shared(|s| {
                let _ = s.events.send(event);
            });
        }
    }
}

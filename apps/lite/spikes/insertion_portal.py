#!/usr/bin/env python3
"""
SPIKE (throwaway): can Swaraq Lite insert Hindi, Marathi and Urdu text on a Wayland desktop?

This answers one question from Architecture.md, "Text insertion: the hard problem", for desktops that
offer the xdg-desktop-portal RemoteDesktop interface (GNOME, KDE). It is not part of the build and is
deliberately not Rust: it exists to find out what works, and what it learns goes into the design.

It opens its own small test window and injects input ONLY while that window is the active one. Before
every key it checks, and it stops at once if focus moved. So it cannot type into any other program.

Three methods are tried against each text:

  typing      RemoteDesktop.NotifyKeyboardKeysym, one Unicode keysym per character; no clipboard
  wl-copy     wl-copy (a background process, like a daemon) then Ctrl+V via RemoteDesktop
  portal      Clipboard portal SetSelection then Ctrl+V via RemoteDesktop

Each result is PASS only if the text box then holds exactly the expected text.

Run (needs PyGObject with GTK 4, and wl-copy for the second method):

    python3 apps/lite/spikes/insertion_portal.py            # native Wayland window
    python3 apps/lite/spikes/insertion_portal.py --x11      # the same, as an XWayland client
    python3 apps/lite/spikes/insertion_portal.py --forget   # drop the saved permission

The desktop asks once for permission to control the keyboard. The permission is saved (a restore
token in ~/.cache/swaraq-lite-spike/token, mode 0600) so a second run shows whether it is remembered.
"""

import argparse
import json
import os
import random
import subprocess
import sys
import time
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("--x11", action="store_true", help="run the test window as an X11 client")
parser.add_argument("--forget", action="store_true", help="delete the saved permission and exit")
parser.add_argument("--delay-ms", type=int, default=0,
                    help="pause after every key press and release when typing (default 0)")
parser.add_argument("--only", choices=["typing", "wl-copy", "portal"], help="run one method")
args = parser.parse_args()

TOKEN_FILE = Path.home() / ".cache" / "swaraq-lite-spike" / "token"
if args.forget:
    TOKEN_FILE.unlink(missing_ok=True)
    print("saved permission removed")
    sys.exit(0)

if args.x11:
    os.environ["GDK_BACKEND"] = "x11"

import gi  # noqa: E402

gi.require_version("Gtk", "4.0")
from gi.repository import Gio, GLib, Gtk  # noqa: E402

PORTAL = "org.freedesktop.portal.Desktop"
PATH = "/org/freedesktop/portal/desktop"
RD = "org.freedesktop.portal.RemoteDesktop"
CB = "org.freedesktop.portal.Clipboard"
V = GLib.Variant

TEXTS = {
    "Hindi": "नमस्ते दुनिया, यह हिन्दी में परीक्षण है।",
    "Marathi": "मराठी चाचणी: आज पाऊस पडतो आहे.",
    "Urdu": "یہ اردو کا ٹیسٹ ہے۔",
    "Mixed": "Hello दुनिया 123, ok!",
}
KEY_LEFTCTRL, KEY_V = 29, 47  # Linux evdev key codes

bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
ctx = GLib.MainContext.default()


def pump(until, timeout):
    """Run the GLib main loop until `until()` is true or `timeout` seconds pass."""
    end = time.monotonic() + timeout
    while not until():
        if time.monotonic() > end:
            return False
        ctx.iteration(False)
        time.sleep(0.003)
    return True


def pause(seconds):
    """Really wait, while still serving the GLib main loop."""
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        ctx.iteration(False)
        time.sleep(0.002)


def portal_request(iface, method, fixed, options, timeout=120):
    """Call a portal method that answers through a Request object. Returns (code, results)."""
    token = f"swq{random.randrange(10**9)}"
    options = dict(options, handle_token=V("s", token))
    sender = bus.get_unique_name()[1:].replace(".", "_")
    request_path = f"{PATH}/request/{sender}/{token}"
    box = {}

    def on_response(_c, _s, _p, _i, _n, params):
        box["answer"] = (params[0], params[1])

    sub = bus.signal_subscribe(
        PORTAL, "org.freedesktop.portal.Request", "Response", request_path, None,
        Gio.DBusSignalFlags.NONE, on_response,
    )
    try:
        bus.call_sync(
            PORTAL, PATH, iface, method,
            V.new_tuple(*fixed, V("a{sv}", options)), None, Gio.DBusCallFlags.NONE, -1, None,
        )
        if not pump(lambda: "answer" in box, timeout):
            raise TimeoutError(f"{method}: no answer in {timeout} s")
    finally:
        bus.signal_unsubscribe(sub)
    return box["answer"]


def portal_property(iface, name):
    try:
        r = bus.call_sync(
            PORTAL, PATH, "org.freedesktop.DBus.Properties", "Get", V("(ss)", (iface, name)),
            None, Gio.DBusCallFlags.NONE, -1, None,
        )
        return r[0]
    except GLib.Error:
        return None


class Session:
    """A RemoteDesktop session with keyboard control and the clipboard enabled."""

    def __init__(self):
        self.handle = None
        self.restore_token = None
        self.prompted = None
        self.pending_text = None
        self.transfers = 0

    def open(self):
        code, res = portal_request(
            RD, "CreateSession", [],
            {"session_handle_token": V("s", f"swq{random.randrange(10**9)}")},
        )
        if code != 0:
            raise RuntimeError(f"CreateSession refused (code {code})")
        self.handle = res["session_handle"]

        # The clipboard must be requested before Start.
        try:
            bus.call_sync(PORTAL, PATH, CB, "RequestClipboard",
                          V("(oa{sv})", (self.handle, {})), None, Gio.DBusCallFlags.NONE, -1, None)
            self.clipboard = True
        except GLib.Error as e:
            self.clipboard = False
            print(f"  (clipboard portal unavailable: {e.message})")

        options = {"types": V("u", 1), "persist_mode": V("u", 2)}  # keyboard; keep until revoked
        if TOKEN_FILE.exists():
            options["restore_token"] = V("s", TOKEN_FILE.read_text().strip())
        code, _ = portal_request(RD, "SelectDevices", [V("o", self.handle)], options)
        if code != 0:
            raise RuntimeError(f"SelectDevices refused (code {code})")

        t0 = time.monotonic()
        print("  asking to start the session; if a permission dialog appears, allow it ...")
        code, res = portal_request(RD, "Start", [V("o", self.handle), V("s", "")], {}, timeout=180)
        self.start_seconds = time.monotonic() - t0
        if code != 0:
            raise RuntimeError(f"Start refused or cancelled (code {code})")
        self.devices = res.get("devices", 0)
        token = res.get("restore_token")
        if token:
            TOKEN_FILE.parent.mkdir(parents=True, exist_ok=True)
            TOKEN_FILE.write_text(token)
            TOKEN_FILE.chmod(0o600)
        self.restore_token = bool(token)
        self.had_saved_token = "restore_token" in options

        if self.clipboard:
            bus.signal_subscribe(
                PORTAL, CB, "SelectionTransfer", PATH, None, Gio.DBusSignalFlags.NONE, self._transfer,
            )

    def _transfer(self, _c, _s, _p, _i, _n, params):
        """The desktop asks for the clipboard contents: write them to the descriptor it gives us."""
        _session, _mime, serial = params
        self.transfers += 1
        try:
            reply, fds = bus.call_with_unix_fd_list_sync(
                PORTAL, PATH, CB, "SelectionWrite", V("(ou)", (self.handle, serial)),
                None, Gio.DBusCallFlags.NONE, -1, None, None,
            )
            fd = fds.get(reply[0])
            os.write(fd, (self.pending_text or "").encode())
            os.close(fd)
            ok = True
        except Exception as e:  # noqa: BLE001
            print(f"  clipboard transfer failed: {e}")
            ok = False
        bus.call_sync(PORTAL, PATH, CB, "SelectionWriteDone",
                      V("(oub)", (self.handle, serial, ok)), None, Gio.DBusCallFlags.NONE, -1, None)

    # Input. Every call is guarded: nothing is sent unless the test window is the active window.
    def keysym(self, sym, down):
        bus.call_sync(PORTAL, PATH, RD, "NotifyKeyboardKeysym",
                      V("(oa{sv}iu)", (self.handle, {}, sym, 1 if down else 0)),
                      None, Gio.DBusCallFlags.NONE, -1, None)

    def keycode(self, code, down):
        bus.call_sync(PORTAL, PATH, RD, "NotifyKeyboardKeycode",
                      V("(oa{sv}iu)", (self.handle, {}, code, 1 if down else 0)),
                      None, Gio.DBusCallFlags.NONE, -1, None)

    def set_clipboard(self, text):
        self.pending_text = text
        bus.call_sync(
            PORTAL, PATH, CB, "SetSelection",
            V("(oa{sv})", (self.handle, {"mime_types": V("as", ["text/plain;charset=utf-8"])})),
            None, Gio.DBusCallFlags.NONE, -1, None,
        )

    def close(self):
        if self.handle:
            try:
                bus.call_sync(PORTAL, self.handle, "org.freedesktop.portal.Session", "Close",
                              None, None, Gio.DBusCallFlags.NONE, -1, None)
            except GLib.Error:
                pass


def keysym_for(ch):
    cp = ord(ch)
    return cp if cp < 0x100 else 0x01000000 | cp


class Aborted(Exception):
    pass


results = []


def run(app):
    win = Gtk.ApplicationWindow(application=app, title="Swaraq Lite insertion spike")
    win.set_default_size(560, 260)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
    label = Gtk.Label(label="Keep this window focused. It is the only place input is sent.")
    view = Gtk.TextView(wrap_mode=Gtk.WrapMode.WORD, vexpand=True)
    box.append(label)
    box.append(view)
    win.set_child(box)
    # What the toolkit receives, before any input method: tells "the compositor dropped the key"
    # apart from "the text widget discarded it".
    received = []
    keys = Gtk.EventControllerKey()
    keys.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
    keys.connect("key-pressed", lambda _c, keyval, keycode, _state: received.append((keyval, keycode)) or False)
    win.add_controller(keys)
    win.present()
    view.grab_focus()
    buf = view.get_buffer()

    def text():
        return buf.get_text(buf.get_start_iter(), buf.get_end_iter(), False)

    def active():
        ctx.iteration(False)
        return win.is_active()

    def guard():
        if not active():
            raise Aborted("the test window lost focus; input stopped")

    if not pump(active, 20):
        print("The test window is not focused. Click on it, then run the spike again.")
        app.quit()
        return

    info = {
        "session": os.environ.get("XDG_SESSION_TYPE"),
        "desktop": os.environ.get("XDG_CURRENT_DESKTOP"),
        "window_backend": "x11" if args.x11 else "default (wayland)",
        "RemoteDesktop_version": portal_property(RD, "version"),
        "Clipboard_version": portal_property(CB, "version"),
        "gtk": f"{Gtk.get_major_version()}.{Gtk.get_minor_version()}",
    }
    print("environment:", json.dumps(info, ensure_ascii=False))

    session = Session()
    try:
        session.open()
    except Exception as e:  # noqa: BLE001
        print("could not start a RemoteDesktop session:", e)
        app.quit()
        return
    print(f"  session started in {session.start_seconds:.1f} s; saved permission used: "
          f"{session.had_saved_token}; new restore token issued: {session.restore_token}; "
          f"clipboard enabled: {session.clipboard}")

    def attempt(method, name, expected, action):
        buf.set_text("")
        received.clear()
        view.grab_focus()
        # A permission dialog or a notification can take focus for a moment; wait for it back.
        if not pump(active, 20):
            print("  (waiting: click on the test window to give it focus)")
            pump(active, 40)
        t0 = time.monotonic()
        try:
            guard()
            action()
            pump(lambda: text() == expected, 3)
            got, ok = text(), text() == expected
            note = ""
        except Aborted as e:
            got, ok, note = text(), False, str(e)
        except Exception as e:  # noqa: BLE001
            got, ok, note = text(), False, f"{type(e).__name__}: {e}"
        dt = time.monotonic() - t0
        if method == "typing":
            sent = [keysym_for(c) for c in expected]
            got_syms = [k for k, _ in received]
            note = (note + " " if note else "") + (
                f"[key events received: {len(received)} of {len(sent)}; "
                f"non-ASCII received: {sum(1 for k in got_syms if k > 0x7f)}; "
                f"keycodes seen: {sorted({c for _, c in received})[:8]}]")
        results.append({"method": method, "text": name, "ok": ok, "seconds": round(dt, 2), "got": got, "note": note})
        print(f"  {'PASS' if ok else 'FAIL'}  {method:8} {name:8} {dt:5.2f}s"
              + ("" if ok else f"   got {got!r} {note}"))

    def type_text(s):
        for ch in s:
            guard()
            sym = keysym_for(ch)
            session.keysym(sym, True)
            pause(args.delay_ms / 1000)
            session.keysym(sym, False)
            pause(args.delay_ms / 1000)

    def paste():
        guard()
        session.keycode(KEY_LEFTCTRL, True)
        session.keycode(KEY_V, True)
        session.keycode(KEY_V, False)
        session.keycode(KEY_LEFTCTRL, False)

    methods = [args.only] if args.only else ["typing", "wl-copy", "portal"]
    try:
        for method in methods:
            print(f"\nmethod: {method}")
            for name, s in TEXTS.items():
                if method == "typing":
                    attempt(method, name, s, lambda s=s: type_text(s))
                elif method == "wl-copy":
                    def act(s=s):
                        t = time.monotonic()
                        subprocess.run(["wl-copy", "--", s], check=True, timeout=5)
                        lost = not active()
                        # wl-copy can take focus for a moment on GNOME; give it time to come back.
                        regained = pump(active, 3)
                        print(f"    focus lost after wl-copy: {lost}; back after "
                              f"{time.monotonic() - t:.2f} s: {regained}")
                        paste()
                    attempt(method, name, s, act)
                elif method == "portal":
                    if not session.clipboard:
                        print("  skipped: clipboard portal not available")
                        break
                    def act(s=s):
                        session.set_clipboard(s)
                        pause(0.15)
                        paste()
                    attempt(method, name, s, act)
    finally:
        session.close()

    print("\nsummary")
    for method in ("typing", "wl-copy", "portal"):
        rows = [r for r in results if r["method"] == method]
        if rows:
            print(f"  {method:8} {sum(r['ok'] for r in rows)}/{len(rows)} passed, "
                  f"slowest {max(r['seconds'] for r in rows):.2f} s")
    print("\nraw results:", json.dumps(results, ensure_ascii=False))
    app.quit()


app = Gtk.Application(application_id="org.swaraq.lite.spike")
app.connect("activate", run)
app.run([])

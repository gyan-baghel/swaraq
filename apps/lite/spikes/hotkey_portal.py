#!/usr/bin/env python3
"""
SPIKE (throwaway): can Swaraq Lite do hold-to-talk through the GlobalShortcuts portal, with no root
access and no /dev/input permission?

Hold-to-talk needs two things from a hotkey: a signal when it goes DOWN and another when it goes UP.
The GlobalShortcuts portal has `Activated` and `Deactivated` signals for exactly this. This script
binds one shortcut and measures what the desktop actually sends.

To need nobody at the keyboard it presses the keys itself, through the RemoteDesktop portal
(the permission saved by insertion_portal.py is reused). That tests the compositor's shortcut
handling, not a physical keyboard. Input is sent only while this script's own test window is active.

Trials: a quick tap, short and long holds, and releasing the modifier BEFORE the main key (which is
what people do). For each it reports how many Activated and Deactivated signals arrived and how long
after the key event they arrived.

    python3 apps/lite/spikes/hotkey_portal.py
    python3 apps/lite/spikes/hotkey_portal.py --trigger "CTRL+ALT+space"

GNOME may show one dialog to approve the shortcut. Run it twice to see whether the binding is kept.
"""

import argparse
import json
import os
import random
import sys
import time
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("--trigger", default="CTRL+ALT+space", help="preferred shortcut, XDG syntax")
parser.add_argument("--app-id", default="org.swaraq.lite.spike")
parser.add_argument("--shortcut-id", default="hold-to-talk",
                    help="a new id gets a fresh suggestion; an id already approved keeps its trigger")
parser.add_argument("--cleanup", action="store_true", help="remove the desktop entry this script creates")
args = parser.parse_args()

# The portal validates a host app's id against a desktop entry of the same name, so one is needed.
# It is hidden from launchers (NoDisplay) and removed with --cleanup.
DESKTOP_ENTRY = Path.home() / ".local" / "share" / "applications" / f"{args.app_id}.desktop"
if args.cleanup:
    DESKTOP_ENTRY.unlink(missing_ok=True)
    print(f"removed {DESKTOP_ENTRY}")
    sys.exit(0)
if not DESKTOP_ENTRY.exists():
    DESKTOP_ENTRY.parent.mkdir(parents=True, exist_ok=True)
    DESKTOP_ENTRY.write_text(
        "[Desktop Entry]\nType=Application\nName=Swaraq Lite spike\nExec=/bin/true\nNoDisplay=true\n"
    )
    print(f"created {DESKTOP_ENTRY} (remove with --cleanup)")

TOKEN_FILE = Path.home() / ".cache" / "swaraq-lite-spike" / "token"

import gi  # noqa: E402

gi.require_version("Gtk", "4.0")
from gi.repository import Gio, GLib, Gtk  # noqa: E402

PORTAL = "org.freedesktop.portal.Desktop"
PATH = "/org/freedesktop/portal/desktop"
RD = "org.freedesktop.portal.RemoteDesktop"
GS = "org.freedesktop.portal.GlobalShortcuts"
V = GLib.Variant
KEY_LEFTCTRL, KEY_LEFTALT, KEY_SPACE = 29, 56, 57
KEY_F9 = 67

# A private connection: the portal wants a host app to register its app id before ANY other portal
# call on the connection, and GTK has already talked to the portal on the shared one.
bus = Gio.DBusConnection.new_for_address_sync(
    Gio.dbus_address_get_for_bus_sync(Gio.BusType.SESSION, None),
    Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION,
    None, None,
)
ctx = GLib.MainContext.default()


def pause(seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        ctx.iteration(False)
        time.sleep(0.001)


def pump(until, timeout):
    end = time.monotonic() + timeout
    while not until():
        if time.monotonic() > end:
            return False
        ctx.iteration(False)
        time.sleep(0.003)
    return True


def portal_request(iface, method, fixed, options, timeout=120):
    token = f"swq{random.randrange(10**9)}"
    options = dict(options, handle_token=V("s", token))
    sender = bus.get_unique_name()[1:].replace(".", "_")
    path = f"{PATH}/request/{sender}/{token}"
    box = {}
    sub = bus.signal_subscribe(
        PORTAL, "org.freedesktop.portal.Request", "Response", path, None,
        Gio.DBusSignalFlags.NONE, lambda *a: box.setdefault("answer", (a[5][0], a[5][1])),
    )
    try:
        bus.call_sync(PORTAL, PATH, iface, method, V.new_tuple(*fixed, V("a{sv}", options)),
                      None, Gio.DBusCallFlags.NONE, -1, None)
        if not pump(lambda: "answer" in box, timeout):
            raise TimeoutError(f"{method}: no answer in {timeout} s")
    finally:
        bus.signal_unsubscribe(sub)
    return box["answer"]


events = []  # (monotonic seconds, "Activated" | "Deactivated", portal timestamp)


def on_signal(name):
    def handler(_c, _s, _p, _i, _n, params):
        events.append((time.monotonic(), name, params[2]))
    return handler


def register_app_id():  # must be the first portal call on the connection
    """Host (non-sandboxed) apps have no app id; newer portals let them register one."""
    try:
        bus.call_sync(PORTAL, PATH, "org.freedesktop.host.portal.Registry", "Register",
                      V("(sa{sv})", (args.app_id, {})), None, Gio.DBusCallFlags.NONE, -1, None)
        return "registered"
    except GLib.Error as e:
        return f"not registered ({e.message.split(':')[-1].strip()})"


def open_rd_session():
    code, res = portal_request(RD, "CreateSession", [],
                               {"session_handle_token": V("s", f"swq{random.randrange(10**9)}")})
    if code != 0:
        raise RuntimeError("RemoteDesktop CreateSession refused")
    handle = res["session_handle"]
    options = {"types": V("u", 1), "persist_mode": V("u", 2)}
    if TOKEN_FILE.exists():
        options["restore_token"] = V("s", TOKEN_FILE.read_text().strip())
    portal_request(RD, "SelectDevices", [V("o", handle)], options)
    t0 = time.monotonic()
    code, res = portal_request(RD, "Start", [V("o", handle), V("s", "")], {}, timeout=180)
    if code != 0:
        raise RuntimeError("RemoteDesktop Start refused")
    token = res.get("restore_token")
    if token:
        TOKEN_FILE.parent.mkdir(parents=True, exist_ok=True)
        TOKEN_FILE.write_text(token)
        TOKEN_FILE.chmod(0o600)
    print(f"  keyboard-injection session ready in {time.monotonic() - t0:.1f} s")
    return handle


def key(handle, code, down):
    bus.call_sync(PORTAL, PATH, RD, "NotifyKeyboardKeycode",
                  V("(oa{sv}iu)", (handle, {}, code, 1 if down else 0)),
                  None, Gio.DBusCallFlags.NONE, -1, None)


def run(app):
    win = Gtk.ApplicationWindow(application=app, title="Swaraq Lite hotkey spike")
    win.set_default_size(420, 120)
    win.set_child(Gtk.Label(label="Keep this window focused. Synthetic keys are sent only here."))
    win.present()

    def active():
        ctx.iteration(False)
        return win.is_active()

    if not pump(active, 20):
        print("The test window is not focused. Click on it and run again.")
        app.quit()
        return

    info = {
        "desktop": os.environ.get("XDG_CURRENT_DESKTOP"),
        "session": os.environ.get("XDG_SESSION_TYPE"),
        "GlobalShortcuts_version": None,
    }
    try:
        info["GlobalShortcuts_version"] = bus.call_sync(
            PORTAL, PATH, "org.freedesktop.DBus.Properties", "Get", V("(ss)", (GS, "version")),
            None, Gio.DBusCallFlags.NONE, -1, None)[0]
    except GLib.Error as e:
        print("GlobalShortcuts portal is not available:", e.message)
        app.quit()
        return
    print("environment:", json.dumps(info))
    print("app id:", REGISTERED)

    code, res = portal_request(GS, "CreateSession", [],
                               {"session_handle_token": V("s", f"swq{random.randrange(10**9)}")})
    if code != 0:
        print(f"GlobalShortcuts CreateSession failed (code {code})")
        app.quit()
        return
    gs = res["session_handle"]
    for name in ("Activated", "Deactivated"):
        bus.signal_subscribe(PORTAL, GS, name, PATH, None, Gio.DBusSignalFlags.NONE, on_signal(name))

    code, res = portal_request(GS, "ListShortcuts", [V("o", gs)], {})
    existing = res.get("shortcuts", []) if code == 0 else []
    print("shortcuts already bound for this app:",
          [(s[0], s[1].get("trigger_description")) for s in existing] or "none")

    t0 = time.monotonic()
    print(f"binding {args.trigger!r}; if GNOME shows a dialog, approve it ...")
    shortcut = (args.shortcut_id, {"description": V("s", "Hold to dictate"),
                                 "preferred_trigger": V("s", args.trigger)})
    code, res = portal_request(GS, "BindShortcuts",
                               [V("o", gs), V("a(sa{sv})", [shortcut]), V("s", "")], {}, timeout=180)
    print(f"  BindShortcuts answered in {time.monotonic() - t0:.1f} s (code {code})")
    bound = res.get("shortcuts", []) if code == 0 else []
    if not bound:
        print("no shortcut was bound; stopping")
        app.quit()
        return
    desc = bound[0][1].get("trigger_description")
    print(f"  bound: id={bound[0][0]!r} trigger={desc!r}")

    try:
        rd = open_rd_session()
    except Exception as e:  # noqa: BLE001
        print("cannot inject keys:", e)
        app.quit()
        return

    single = "+" not in args.trigger
    trials = [
        ("tap 60 ms", 0.06, "together"),
        ("hold 400 ms", 0.4, "together"),
        ("hold 1.5 s", 1.5, "together"),
        ("hold 4 s", 4.0, "together"),
    ]
    if not single:
        trials += [
            ("hold 1.5 s, modifiers released first", 1.5, "modifiers-first"),
            ("hold 1.5 s, main key released first", 1.5, "key-first"),
        ]
    rows = []
    for label, hold, order in trials:
        if not pump(active, 20):
            print("  the test window lost focus; stopping")
            break
        pause(0.5)
        events.clear()
        sent = {}
        if not single:
            for code_ in (KEY_LEFTCTRL, KEY_LEFTALT):
                key(rd, code_, True)
        MAIN = KEY_F9 if single else KEY_SPACE
        key(rd, MAIN, True)
        sent["down"] = time.monotonic()
        pause(hold)
        if order == "together":
            key(rd, MAIN, False)
            sent["up"] = time.monotonic()
            if not single:
                for code_ in (KEY_LEFTALT, KEY_LEFTCTRL):
                    key(rd, code_, False)
        elif order == "modifiers-first":
            for code_ in (KEY_LEFTALT, KEY_LEFTCTRL):
                key(rd, code_, False)
            sent["up"] = time.monotonic()
            pause(0.3)
            key(rd, KEY_SPACE, False)
        else:
            key(rd, KEY_SPACE, False)
            sent["up"] = time.monotonic()
            for code_ in (KEY_LEFTALT, KEY_LEFTCTRL):
                key(rd, code_, False)
        pause(0.8)  # let late signals arrive
        acts = [t for t, n, _ in events if n == "Activated"]
        deacts = [t for t, n, _ in events if n == "Deactivated"]
        row = {
            "trial": label,
            "activated": len(acts),
            "deactivated": len(deacts),
            "down_to_activated_ms": round((acts[0] - sent["down"]) * 1000) if acts else None,
            "up_to_deactivated_ms": round((deacts[-1] - sent["up"]) * 1000) if deacts else None,
            "held_ms_as_seen": round((deacts[-1] - acts[0]) * 1000) if acts and deacts else None,
        }
        rows.append(row)
        print(f"  {label:40} Activated x{row['activated']}  Deactivated x{row['deactivated']}  "
              f"down->Activated {row['down_to_activated_ms']} ms  "
              f"up->Deactivated {row['up_to_deactivated_ms']} ms  "
              f"(as seen: held {row['held_ms_as_seen']} ms, key held {round(hold * 1000)} ms)")

    for handle, iface in ((rd, "org.freedesktop.portal.Session"), (gs, "org.freedesktop.portal.Session")):
        try:
            bus.call_sync(PORTAL, handle, iface, "Close", None, None, Gio.DBusCallFlags.NONE, -1, None)
        except GLib.Error:
            pass
    print("\nraw results:", json.dumps(rows))
    app.quit()


REGISTERED = register_app_id()


def safe_run(app):
    try:
        run(app)
    except BaseException:  # noqa: BLE001
        import traceback
        traceback.print_exc()
        app.quit()


app = Gtk.Application(application_id=args.app_id)
app.connect("activate", safe_run)
app.run([])

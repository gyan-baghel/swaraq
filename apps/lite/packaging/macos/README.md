# Vanuku Dictate on macOS

**Status: written on Linux, never run on a Mac.** The code compiles for `aarch64-apple-darwin` and
`x86_64-apple-darwin` (with the microphone and download layers replaced by stand-ins, because those
need the macOS SDK), and its pure logic is unit-tested. Nothing has been tried on real hardware, so
expect to find bugs, and please report them.

## Build

On a Mac with the Rust toolchain (1.89 or newer):

```sh
cd apps/lite
cargo build --release
packaging/macos/build-app.sh            # writes target/Vanuku-Dictate/Vanuku Dictate.app
```

`build-app.sh` wraps the binary in a minimal app bundle (`Info.plist` with the microphone usage
text and `LSUIElement`, so there is no Dock icon) and signs it **ad hoc** (`codesign --sign -`).
You can also skip the bundle and run `target/release/vanuku-dictate` from a terminal, but then macOS
attaches the permissions below to the terminal application instead.

## First run

```sh
vanuku-dictate setup        # settings, language pack, login item, and the permission prompts
vanuku-dictate start        # or open the .app; `vanuku-dictate stop` ends it
vanuku-dictate doctor       # what is granted and what is missing
```

Hold **Ctrl+Option+Space**, speak, let go. (`Alt` in the settings file means Option and `Win` means
Command. The other defaults are `Ctrl+Option+Shift+Space` for terminals, `Ctrl+Option+Escape` to
cancel and `Ctrl+Option+L` for the next language. Change them in the settings file,
`~/Library/Application Support/vanuku-dictate/config.toml`, which `vanuku-dictate setup` creates.)

## Permissions

macOS asks for each one the first time it is needed, then lists the program in **System Settings >
Privacy & Security**, where it must be ticked. A permission is tied to the program that asked, so
when you run the bare binary from a terminal, tick the terminal; with the `.app`, tick Vanuku Dictate.

| Permission       | Why                                                                                                                                               |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| Microphone       | Hearing you. Asked when the microphone first opens (`setup` does this).                                                                           |
| Accessibility    | Typing the text into the focused app, and keeping the shortcut's key from also reaching that app.                                                 |
| Input Monitoring | Seeing the shortcut at all. Without Accessibility the app falls back to a watch-only event tap that needs this one; typing still needs the other. |

A permission granted while Vanuku Dictate is running may need it restarted before it takes effect.

## What is different from the other systems

- Text is **typed** as synthetic key events (like Windows), not pasted: the clipboard is never
  touched, so `paste` and `restore_clipboard` in the settings do nothing here.
- Shortcut keys are positions on the keyboard (an ANSI layout), not the characters printed on them.
  `L` is the key where a US keyboard has L, whatever your layout calls it. F1 to F20 exist; F21 to
  F24 do not.
- The default `Ctrl+Option+Space` is also macOS's "select the next input source" shortcut when more
  than one input source is installed. The app drops the key when it has Accessibility, but if
  switching input sources still happens, pick another `trigger` in the settings or turn the system
  shortcut off (Keyboard > Keyboard Shortcuts > Input Sources).
- Notifications come from `osascript`, so macOS shows them as coming from "Script Editor".
- Start at login is a LaunchAgent: `~/Library/LaunchAgents/com.vanuku.Dictate.plist`.

## Giving it to someone else: Gatekeeper and notarization

The bundle is **ad-hoc signed and not notarized**: that needs a paid Apple Developer account, which
this project does not have. A copy downloaded from the internet carries a quarantine flag, and
macOS then refuses to open it ("cannot be opened because the developer cannot be verified"). Two
ways round that, both the recipient's decision:

- right-click the app and choose **Open** once; or
- run `xattr -dr com.apple.quarantine "Vanuku Dictate.app"` after unzipping.

Building it yourself on your own Mac avoids all of this. Proper distribution would mean a Developer
ID signature plus notarization (`xcrun notarytool`), which is not done and not scripted here.

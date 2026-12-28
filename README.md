# Jazeera Notch

A small island at the top of the screen: now playing with controls, a file shelf, clipboard history,
the next meeting, battery and Bluetooth alerts, a focus timer, notes and things to do, the notifications of the apps
you choose, volume and brightness, a sign while the microphone or camera is in use, and cards to answer Claude Code and Codex.
Native Rust with no browser engine inside.

The icon is `crates/windows/jazeera-notch.ico`.

## Use

Start `jazeera-notch.exe`. A copy from before the new name keeps its file name, `notch-island.exe`, and still
updates itself. A thin handle appears at the top middle of the main screen. It moves only as much
as Windows' own "Animation effects" setting allows.

- **Point at it** to open it. The icons are home, shelf, clipboard, notes, focus timer and
  settings.
- **Shelf:** drop files on the handle. They show the same previews and icons as in Explorer. Click one to open it,
  or drag it out. Files are never moved.
- **Clipboard:** click a line to copy it again. History holds text only, lives in memory and is gone after
  quitting. Copies that password managers mark as private are skipped.
- **Notes:** a list of things to do and a list of notes. Click the field and write; Enter keeps it, Escape does not.
  In a note, Shift and Enter begins a new line. Click something to do to tick it off, or a note to change it. The
  island stays open while you write, and clicking elsewhere keeps what you wrote. Notes are in the settings file, as
  plain text.
- **Notifications:** what other apps announce shows for a few seconds. Click it to open the app. Choose the apps under
  Settings, App, Notifications. Windows shows its own pop-up too, which a program cannot prevent; you can turn those
  off in Windows' settings for each app, "Show notification banners". Nothing shows while Do Not Disturb is on. The
  texts are not kept.
- **Calendar:** up to six calendars (Google, Outlook, iCloud or any other iCal link) in one list of the next seven days.
  Copy a calendar's private iCal link, then add it under Settings, App, Calendars. The buttons above the list show and
  hide each one. Click an event with a meeting link to join. The island only reads, every ten minutes. The links are
  stored encrypted for your Windows account.
- **Claude Code and Codex:** under Settings, Claude, open one of the two and click the profiles to connect. If yours
  is missing, choose "Add a profile..." and pick its settings file. When a session on this PC wants to run
  something, a card shows what it is, with Deny, Allow and, where Claude offers it, Always allow. Questions with
  options can be answered there too. Closing a card leaves the decision to the session's own window.
  - Claude Code shows its own prompt at the same time, and whichever you answer first counts.
  - Codex waits for the island before it shows its prompt. While you are looking at Codex, it asks there as usual.
    It also asks once whether you trust the new hooks. Its questions exist only in plan mode, and it lists an
    answer from the island as "Blocked by hook", although it does get the answer.
  - This adds hooks to Claude Code's `settings.json` or Codex's `hooks.json` and keeps a copy of the original
    beside it. Cloud sessions are not covered. Sessions that are already open may need a restart.
  - **Keys:** while a card waits, Alt with the letter or digit on a button answers it. If the card has closed again, the
    first press only brings it back. At all other times these keys belong to your other programs, and a key that
    another program already holds is not shown.
- **Volume and brightness:** the volume keys show on the island in place of Windows' own pop-up. When the
  brightness changes the island shows it too, but Windows does not let a program replace its brightness pop-up.
- **Microphone and camera:** an orange or green sign shows while a program uses one, and its name when it begins.
- **Settings:** five tabs.
  - *Look:* three kinds of glass, plain colours or your own picture; notch or floating; whether music shows while
    closed. Glass copies the part of the screen behind the island once a second while something is on show. The
    copy never leaves memory.
  - *Place:* left, middle, right or dragged anywhere; on which screens, one or several.
  - *Features:* every part of the island, each with a switch. One that is off does no work.
  - *Claude:* the connections, and whether requests open a card or only show an icon.
  - *App:* version and updates, starting with Windows, notifications, calendars, clipboard history.
- **Updates:** the island looks for a new version when it starts and once a day, and shows a small notice when
  there is one. Update or check yourself under Settings, App, or by right-clicking the island. It downloads the new version, checks it against
  the published SHA-256, swaps the file and restarts. The check only reads a public file.
- **Quit:** right-click, then "Quit".

The island hides while another window is full screen.

## On a Mac

macOS 14 or newer, Apple silicon and Intel. `Jazeera Notch.app` works as above, with these differences:

- On a MacBook with a camera notch the closed island is the notch, and it opens out of it. On other screens it is a thin
  handle at the top.
- Glass is the system's own, so nothing is copied from the screen.
- What is playing comes from a small helper that runs only while there is sound. Since macOS 15.4 only programs signed by
  Apple may read it, so the helper is a library inside the system's own `perl`.
- **Keys** for Claude's cards are Control and Option with the letter or digit on the button.
- The volume shows on the island in addition to the system's own pop-up. The brightness does not show.
- macOS does not let a program read the notifications of others, so that feature is not there.
- Calendar links are in a settings file that only your account can open:
  `~/Library/Application Support/Jazeera Notch/settings.json`.
- The first time, macOS asks you to allow the app under System Settings, Privacy & Security, unless it was signed with a paid
  Apple Developer account.

## Linux

`crates/linux` is one program without anything to install beside it. It works on Wayland desktops that have a place for
bars (KDE Plasma, Sway, Hyprland, COSMIC), and through X11 on GNOME and everything older. So far it was only tried on
Sway, GNOME and Openbox, without a real screen.

    ./install.sh                     # downloads the newest version to ~/.local/bin and starts it
    ./install.sh <program>           # the same with one you built

What differs from Windows:

- **Keys** for Claude's cards only work in an X11 session. Wayland does not hand keys to other programs.
- **Full screen:** on GNOME with Wayland the island stays in front of windows that fill the screen.
- **Glass** shows what is behind the island in an X11 session, and the wallpaper on Wayland.
- **Pop-ups:** the desktop's own volume and notification pop-ups still show.
- **Writing** works with keyboard layouts and dead keys, not with input methods such as those for Chinese.
- **Calendar links** are in `~/.config/jazeera-notch/settings.json`, which only your account can read. They are not
  encrypted.
- **Choosing a file** needs `xdg-desktop-portal`, which most desktops have.

## Publish an update

Installed copies read `latest.json` from the `updates` branch, which holds only that file and the newest program.

1. Raise `version` in `Cargo.toml` and build.
2. With a checkout of the `updates` branch in some folder: `./publish.sh <folder> "What is new"`.
3. Commit and push that folder.

Macs read `latest-mac.json` on the same branch. Build on a Mac with `crates/mac/bundle.sh`, or take the zip that the Mac
workflow made, then `crates/mac/publish.sh <folder> <zip> "What is new"`. The website offers the Mac download as soon as
that file is there.

Linux copies read `latest-linux.json` there. Use `./publish-linux.sh` in the same way.

## Build

    cargo build --release --target x86_64-pc-windows-gnu   # from Linux, with mingw-w64
    cargo build --release                                  # on Windows
    crates/mac/bundle.sh                                   # on a Mac, makes the app and its zip
    cargo build --release -p jazeera-notch-linux --target x86_64-unknown-linux-musl
    cargo test -p island-core
    cargo run -p island-core --example preview -- regular.ttf bold.ttf preview.ppm   # every view in one picture

`crates/core` holds everything that does not depend on the system: state, drawing, hook and calendar rules.
`crates/windows`, `crates/linux` and `crates/mac` hold the window and system events. `crates/mac-music` is the Mac's music helper.
The Mac workflow starts the app on a Mac at GitHub, uses it with a pretend mouse, and prints the pictures into its log.
`[try pages]` in the commit message limits that to one part of `crates/mac/test`.

## License

The code is under the [MIT License](LICENSE). The name Jazeera Notch and its logo are not part of that: please give a
changed version its own. The packages it is built with have their own licenses, listed in
[THIRD-PARTY.txt](THIRD-PARTY.txt), which `third-party.py` writes.

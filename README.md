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

- **Point at it** to open it. The icons are home, calendar, notifications, shelf, clipboard,
  notes, focus timer and settings. A page with settings of its own has a small button for them, which opens them
  right there.
- **Shelf:** drop files on the handle. They show the same previews and icons as in Explorer. Click one to open it,
  or drag it out. Files are never moved.
- **Clipboard:** click a line to copy it again. History holds the last 20 texts. It comes back after a
  restart from a file of its own, `clipboard.bin`, encrypted for your Windows account. "Keep after a
  restart", in the settings of this page, turns that off, which deletes the file, and so does clearing the history. Copies that password managers
  mark as private are skipped, but a password copied from elsewhere is text like any other.
- **Notes:** a list of things to do and a list of notes. Click the field and write; Enter keeps it, Escape does not.
  In a note, Shift and Enter begins a new line. Click something to do to tick it off, or a note to change it. The
  island stays open while you write, and clicking elsewhere keeps what you wrote. Notes are in the settings file, as
  plain text.
- **Notifications:** what other apps announce shows with all of its text, and the longer the text, the longer it
  stays: from 5 to 40 seconds, and while the pointer is on it. Click it to open the app. The bell keeps the last 50 for
  a week; click one to read it again, copy it, open its app or delete it. What arrives during Do Not Disturb goes
  there without showing. The history is in a file of its own, `notifications.bin`, encrypted for your Windows account.
  - In the settings of the bell page: show the full text or only one line, keep the history after a restart or not
    (off deletes the file), and which apps may speak.
  - Windows shows its own pop-up too, which a program cannot prevent; you can turn those off in Windows' settings for
    each app, "Show notification banners".
- **Calendar (beta):** up to six calendars (Google, Outlook, iCloud or any other iCal link) in one list of the next seven days.
  Copy a calendar's private iCal link, then add it in the settings of the calendar page. The buttons above the list show and
  hide each one. Click an event with a meeting link to join. The island only reads, every ten minutes. The links are
  stored encrypted for your Windows account.
- **Claude Code and Codex:** under Settings, Claude, open one of the two and click the profiles to connect. If yours
  is missing, choose "Add a profile..." and pick its settings file. When a session on this PC wants to run
  something, a card shows what it is, with Deny, Allow and, where Claude offers it, Always allow. Questions with
  options can be answered there too. Closing a card leaves the decision to the session's own window.
  - **In your own words:** each card has a text field (click it or press Alt+R). In a question it is your own answer. In a
    request it means "no, do this instead". Enter sends, Shift+Enter starts a new line, Esc leaves the field.
  - **When Claude has finished** in a window you are not looking at, the card shows its last message, and what you write
    becomes your next one. For that Claude waits up to two minutes, and its session looks busy meanwhile ("running stop
    hook"). It lets go when you close the card or go to its window. After eight replies in a row the next message has to be
    typed in the session itself. Not offered for sessions started by a script, for those whose window is not found, or for
    Codex. To never wait, turn off "Reply when Claude is done" under Settings, Claude.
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
- **What it remembers:** everything you set, your notes, the shelf, the calendars and the focus timer are saved as you
  change them, in `%APPDATA%\NotchIsland`. A restart, an update or moving the program does not touch them.
- **Settings:** five tabs.
  - *Look:* three kinds of glass, plain colours, your own picture, or your own colour: pick it on the bar, then
    choose a deep, rich or glass finish. The size of everything; notch or floating. Glass copies the part of the screen behind the island once a second while something is on show. The
    copy never leaves memory.
  - *Place:* left, middle, right or dragged anywhere; on which screens, one or several.
  - *Features:* every part of the island, each with a switch. One that is off does no work.
  - *Claude:* the connections, and whether requests open a card or only show an icon, and replying when Claude is done.
  - *App:* version and updates, starting with Windows, and whether the island opens on the music each time or on
    what you used last.
  - Everything about one page is on that page: whether music shows while the island is closed, the calendars, the
    notifications and the clipboard history.
- **Updates:** the island looks for a new version when it starts and once a day, and shows a small notice when
  there is one. Update or check yourself under Settings, App, or by right-clicking the island. It downloads the new version, checks it against
  the published SHA-256, swaps the file and restarts. The check only reads a public file.
- **Quit:** right-click, then "Quit".

The island hides while another window is full screen.

## Publish an update

Installed copies read `latest.json` from the `updates` branch, which holds only that file and the newest program.

1. Raise `version` in `Cargo.toml` and build.
2. With a checkout of the `updates` branch in some folder: `./publish.sh <folder> "What is new"`.
3. Commit and push that folder.

## Build

    cargo build --release --target x86_64-pc-windows-gnu   # from Linux, with mingw-w64
    cargo build --release                                  # on Windows
    cargo test -p island-core
    cargo run -p island-core --example preview -- regular.ttf bold.ttf preview.ppm   # every view in one picture

`crates/core` holds everything that does not depend on the system: state, drawing, hook and calendar rules.
`crates/windows` holds the window and system events. A Mac app would be a third crate on the same core.

## License

The code is under the [MIT License](LICENSE). The name Jazeera Notch and its logo are not part of that: please give a
changed version its own. The packages it is built with have their own licenses, listed in
[THIRD-PARTY.txt](THIRD-PARTY.txt), which `third-party.py` writes.

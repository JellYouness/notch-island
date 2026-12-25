# Notch Island

A small island at the top of the screen: now playing with controls, a file shelf, clipboard history,
the next meeting, battery and Bluetooth alerts, a focus timer, and an alert when Claude Code needs you.
Native Rust with no browser engine inside.

## Use

Start `notch-island.exe`. A thin handle appears at the top middle of the main screen. It moves only as much
as Windows' own "Animation effects" setting allows.

- **Point at it** to open it. The icons are home, shelf, clipboard, focus timer and
  settings.
- **Shelf:** drop files on the handle. They show the same previews and icons as in Explorer. Click one to open it,
  or drag it out. Files are never moved.
- **Clipboard:** click a line to copy it again. History holds text only, lives in memory and is gone after
  quitting. Copies that password managers mark as private are skipped.
- **Meetings:** copy your calendar's private iCal link, right-click the island, then choose
  "Use the calendar link I copied". The link is stored encrypted for your Windows account.
- **Claude Code:** right-click the island, then "Connect Claude Code...". This adds hooks to Claude Code's
  `settings.json` and keeps a copy of the original beside it. It covers sessions on this PC, not cloud sessions.
  Connect again if you move the program.
- **Settings:** three kinds of glass, plain colours or your own picture; notch or floating; left, middle, right or
  dragged anywhere; which screen;
  whether music shows while closed; whether Claude and meetings open a card or only show an icon. Glass copies the
  part of the screen behind the island once a second while something is on show. The copy never leaves memory.
- **Updates:** the island looks for a new version when it starts and once a day, and shows a small notice when
  there is one. Right-click it to update, or to check yourself. It downloads the new version, checks it against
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

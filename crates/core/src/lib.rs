//! Everything about the island that does not depend on the operating system:
//! what it shows, how it is drawn, what Claude Code's hooks mean and what a
//! calendar feed says. A platform crate supplies the window, the text
//! rasteriser and the system events.

pub mod ask;
pub mod calendar;
pub mod canvas;
pub mod claude;
pub mod feature;
pub mod look;
pub mod motion;
pub mod notes;
pub mod pane;
pub mod platform;
pub mod privacy;
pub mod state;
pub mod update;
pub mod view;

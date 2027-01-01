//! Everything about the island that does not depend on the operating system:
//! what it shows, how it is drawn and what Claude Code's hooks mean. A platform
//! crate supplies the window, the text rasteriser and the system events.

pub mod ask;
pub mod call;
pub mod canvas;
pub mod claude;
pub mod cover;
pub mod discord;
pub mod feature;
pub mod look;
pub mod motion;
pub mod notes;
pub mod privacy;
pub mod state;
pub mod update;
pub mod view;

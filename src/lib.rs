//! aura-win: a tiling window manager for Windows with the core of aura.
//!
//! `geom`, `layout`, `physics`, `shell` and `rules` come from aura and know nothing about
//! Windows, and neither do `guide`, the page about the keys, and `glide`, the way that a window
//! takes to its place. `manager` brings them together with what is on the desktop, which it only
//! sees through a trait. `win32` is that desktop, and the only place with system calls.

pub mod config;
pub mod curve;
pub mod geom;
pub mod glide;
pub mod guide;
pub mod keys;
pub mod layout;
pub mod manager;
pub mod physics;
pub mod rules;
pub mod shell;
#[cfg(windows)]
pub mod win32;

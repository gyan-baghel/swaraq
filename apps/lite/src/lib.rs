//! Vanuku Dictate: a small, offline dictation app for Hindi, Marathi and Urdu, built on Telegram's
//! TinyASR. See `docs/Architecture.md` for the design and the milestones.
//!
//! This crate is independent of the other apps in the repository: it depends on nothing outside
//! `apps/lite`.

#[cfg(target_os = "linux")]
pub mod app;
pub mod asr;
pub mod audio;
pub mod cli;
pub mod config;
pub mod daemon;
pub mod error;
pub mod hold;
#[cfg(unix)]
pub mod instance;
#[cfg(target_os = "linux")]
pub mod linux;
pub mod live;
#[cfg(target_os = "macos")]
pub mod macos;
// The macOS backend's pure logic (key-code mapping, text pieces, login item text), compiled for
// tests everywhere so it is unit-tested on Linux too.
pub mod logging;
#[cfg(any(target_os = "macos", test))]
#[path = "macos/pure.rs"]
pub mod macos_pure;
pub mod paths;
pub mod platform;
pub mod state;
pub mod triggers;
#[cfg(windows)]
pub mod windows;

pub use error::{Error, Result};

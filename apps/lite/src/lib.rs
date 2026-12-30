//! Swaraq Lite: a small, offline dictation app for Hindi, Marathi and Urdu, built on Telegram's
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
pub mod logging;
pub mod paths;
pub mod platform;
pub mod state;
pub mod triggers;
#[cfg(windows)]
pub mod windows;

pub use error::{Error, Result};

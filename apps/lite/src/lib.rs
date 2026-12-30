//! Swaraq Lite: a small, offline dictation app for Hindi, Marathi and Urdu, built on Telegram's
//! TinyASR. See `Architecture.md` for the design and the milestones.
//!
//! This crate is independent of the other apps in the repository: it depends on nothing outside
//! `apps/lite`.

pub mod asr;
pub mod audio;
pub mod cli;
pub mod error;
pub mod paths;

pub use error::{Error, Result};

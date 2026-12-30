//! Speech recognition: which models exist, how they are installed, where they load from, and the
//! engine that runs them. TinyASR is only ever imported by [`engine`].

pub mod catalog;
pub mod engine;
pub mod fetch;
pub mod install;
pub mod source;

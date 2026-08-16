//! Microphone capture, resampling and endpointing.
//!
//! Audio is captured natively rather than in the webview. That removes the
//! `getUserMedia` permission dance entirely (on Linux it needed a WebKitGTK
//! signal handler just to avoid a bare `NotAllowedError`), lets recording
//! continue while the window is hidden, and keeps samples in-process — they
//! never cross the IPC boundary on their way to the model.

pub mod capture;
pub mod resample;
pub mod vad;

pub use capture::{input_devices, Block, Capture};
pub use vad::{Endpoint, Endpointer, VadConfig};

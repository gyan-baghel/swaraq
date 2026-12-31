//! Getting bytes from a URL. The only thing a [`Fetcher`] does.

mod http;
pub use http::HttpFetcher;

use crate::error::Result;
use std::io::Write;

/// Streams a URL into a writer.
///
/// A fetcher never buffers the whole file and never verifies it: verification belongs to
/// [`crate::asr::install`], which hands the fetcher a writer that hashes as it writes. A new
/// fetcher therefore cannot weaken the checksum, because it never sees it.
pub trait Fetcher {
    /// `progress(received, total)` is called as data arrives; `total` is `None` when unknown.
    /// `received` never decreases.
    fn fetch(
        &self,
        url: &str,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<()>;
}

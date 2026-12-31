//! The in-process HTTPS client: the default, and for now the only, [`Fetcher`].

use super::Fetcher;
use crate::error::{Error, Result};
use std::io::{Read, Write};

pub struct HttpFetcher;

impl Fetcher for HttpFetcher {
    fn fetch(
        &self,
        url: &str,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<()> {
        // ureq is built without a TLS provider; install `ring` once for the whole process. An
        // error only means a provider is already installed, which is fine.
        //
        // rustls deprecates its `ring` provider because it lacks post-quantum key exchange. That
        // does not matter here: we only fetch public files, and every one is verified against a
        // pinned SHA-256 before use. The alternative, `aws-lc-rs`, needs cmake and a C toolchain
        // and adds to the binary, which is what this app is trying to avoid.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        // The default agent follows redirects (Hugging Face answers with one).
        let response = ureq::get(url)
            .call()
            .map_err(|e| Error::Fetch(format!("{url}: {e}")))?;
        let total = response
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
        let mut body = response.into_body().into_reader();

        let mut buf = vec![0u8; 64 * 1024];
        let mut received = 0u64;
        loop {
            let n = body
                .read(&mut buf)
                .map_err(|e| Error::Fetch(format!("{url}: {e}")))?;
            if n == 0 {
                break;
            }
            sink.write_all(&buf[..n])
                .map_err(|e| Error::io("writing the download", e))?;
            received += n as u64;
            progress(received, total);
        }
        // A connection that drops early can look like a clean end of stream.
        if let Some(total) = total
            && received != total
        {
            return Err(Error::Fetch(format!(
                "{url}: connection ended after {received} of {total} bytes"
            )));
        }
        Ok(())
    }
}

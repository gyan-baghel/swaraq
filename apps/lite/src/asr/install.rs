//! The install protocol: download, verify, unpack, then move into place.
//!
//! For each file of a pack:
//!
//! 1. stream the download into `<name>.gz.part`, hashing as it is written;
//! 2. compare the SHA-256 with the catalog's; a mismatch deletes the part file and fails;
//! 3. gunzip into `<name>.unpacked`, and check the size;
//! 4. rename it to `<name>`.
//!
//! The final rename is the commit point. The installed name only ever holds a complete, verified
//! file, so killing the process at any moment leaves either nothing or the previous state, and
//! running `install` again simply carries on. Verification lives here, never in a
//! [`Fetcher`], so every way of fetching gets it.

use super::catalog::{Pack, PackFile};
use super::fetch::Fetcher;
use crate::error::{Error, Result};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

/// Where a pack is installed under the models directory.
pub fn pack_dir(models_dir: &Path, pack: &Pack) -> PathBuf {
    models_dir.join(pack.id)
}

/// A pack counts as installed when every file is present at its unpacked size. Files only ever
/// appear under their final name by atomic rename after verification, so size is enough here.
pub fn is_installed(models_dir: &Path, pack: &Pack) -> bool {
    let dir = pack_dir(models_dir, pack);
    pack.files.iter().all(|f| file_is_complete(&dir, f))
}

fn file_is_complete(dir: &Path, file: &PackFile) -> bool {
    fs::metadata(dir.join(file.local)).is_ok_and(|m| m.is_file() && m.len() == file.unpacked_bytes)
}

/// What an install reports while it runs.
#[derive(Debug, Clone)]
pub struct Progress<'a> {
    /// Installed name of the file being fetched.
    pub file: &'a str,
    pub received: u64,
    pub total: Option<u64>,
    /// 1-based index of this file, and how many there are.
    pub index: usize,
    pub count: usize,
}

/// Install `pack` under `models_dir`. Returns its directory. Files that are already complete are
/// skipped, so this is safe to rerun after an interruption.
pub fn install(
    models_dir: &Path,
    pack: &Pack,
    fetcher: &dyn Fetcher,
    progress: &mut dyn FnMut(Progress<'_>),
) -> Result<PathBuf> {
    let dir = pack_dir(models_dir, pack);
    fs::create_dir_all(&dir).map_err(|e| Error::io(format!("creating {}", dir.display()), e))?;

    for (i, file) in pack.files.iter().enumerate() {
        if file_is_complete(&dir, file) {
            continue;
        }
        let part = dir.join(format!("{}.gz.part", file.local));
        let unpacked = dir.join(format!("{}.unpacked", file.local));
        let result = install_file(
            pack,
            file,
            &dir,
            &part,
            &unpacked,
            fetcher,
            &mut |received, total| {
                progress(Progress {
                    file: file.local,
                    received,
                    total: total.or(Some(file.download_bytes)),
                    index: i + 1,
                    count: pack.files.len(),
                });
            },
        );
        // Whatever happened, leave no temporary files behind.
        let _ = fs::remove_file(&part);
        let _ = fs::remove_file(&unpacked);
        result?;
    }
    Ok(dir)
}

fn install_file(
    pack: &Pack,
    file: &PackFile,
    dir: &Path,
    part: &Path,
    unpacked: &Path,
    fetcher: &dyn Fetcher,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<()> {
    // 1. Download, hashing on the way through.
    let out =
        fs::File::create(part).map_err(|e| Error::io(format!("creating {}", part.display()), e))?;
    let mut sink = HashingWriter::new(BufWriter::new(out));
    fetcher.fetch(&pack.url(file), &mut sink, progress)?;
    let (mut out, digest) = sink.finish();
    out.flush()
        .map_err(|e| Error::io("writing the download", e))?;
    drop(out);

    // 2. Verify.
    if digest != file.sha256 {
        return Err(Error::Checksum {
            file: file.remote.to_string(),
            expected: file.sha256.to_string(),
            actual: digest,
        });
    }

    // 3. Unpack, and check what came out.
    gunzip(part, unpacked).map_err(|source| Error::Unpack {
        file: file.remote.to_string(),
        source,
    })?;
    let size = fs::metadata(unpacked)
        .map_err(|e| Error::io(format!("reading {}", unpacked.display()), e))?
        .len();
    if size != file.unpacked_bytes {
        return Err(Error::Unpack {
            file: file.remote.to_string(),
            source: io::Error::other(format!(
                "unpacked to {size} bytes, expected {}",
                file.unpacked_bytes
            )),
        });
    }

    // 4. Commit.
    let target = dir.join(file.local);
    fs::rename(unpacked, &target)
        .map_err(|e| Error::io(format!("installing {}", target.display()), e))
}

/// Delete an installed pack, including leftovers from an interrupted install.
pub fn remove(models_dir: &Path, pack: &Pack) -> Result<()> {
    let dir = pack_dir(models_dir, pack);
    match fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::io(format!("removing {}", dir.display()), e)),
    }
}

fn gunzip(from: &Path, to: &Path) -> io::Result<()> {
    let mut input = flate2::read::GzDecoder::new(BufReader::new(fs::File::open(from)?));
    let mut output = BufWriter::new(fs::File::create(to)?);
    io::copy(&mut input, &mut output)?;
    output.flush()
}

/// A writer that hashes what passes through it.
struct HashingWriter<W: Write> {
    inner: W,
    hasher: Sha256,
}

impl<W: Write> HashingWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
        }
    }

    /// The inner writer and the lower-case hex digest of everything written.
    fn finish(self) -> (W, String) {
        let digest = self.hasher.finalize();
        let mut hex = String::with_capacity(64);
        for byte in digest {
            hex.push_str(&format!("{byte:02x}"));
        }
        (self.inner, hex)
    }
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    fn sha(data: &[u8]) -> String {
        let mut w = HashingWriter::new(Vec::new());
        w.write_all(data).unwrap();
        w.finish().1
    }

    /// A pack of one small file, leaked so it satisfies the catalog's `'static` fields.
    fn test_pack(plain: &[u8], packed: &[u8]) -> &'static Pack {
        let files: &'static [PackFile] = Box::leak(Box::new([PackFile {
            remote: "models/test.bin.gz",
            local: "test.bin",
            sha256: Box::leak(sha(packed).into_boxed_str()),
            download_bytes: packed.len() as u64,
            unpacked_bytes: plain.len() as u64,
        }]));
        Box::leak(Box::new(Pack {
            id: "test",
            label: "Test",
            repo: "x/y",
            revision: "0000000000000000000000000000000000000000",
            languages: &[("Test", "xx")],
            files,
        }))
    }

    /// Serves fixed bytes, optionally failing after `fail_after` bytes.
    struct Fake {
        body: Vec<u8>,
        fail_after: Option<usize>,
        calls: Cell<u32>,
    }

    impl Fake {
        fn new(body: Vec<u8>) -> Self {
            Self {
                body,
                fail_after: None,
                calls: Cell::new(0),
            }
        }
    }

    impl Fetcher for Fake {
        fn fetch(
            &self,
            _url: &str,
            sink: &mut dyn Write,
            progress: &mut dyn FnMut(u64, Option<u64>),
        ) -> Result<()> {
            self.calls.set(self.calls.get() + 1);
            let end = self
                .fail_after
                .unwrap_or(self.body.len())
                .min(self.body.len());
            let mut sent = 0;
            for chunk in self.body[..end].chunks(7) {
                sink.write_all(chunk).unwrap();
                sent += chunk.len() as u64;
                progress(sent, Some(self.body.len() as u64));
            }
            if self.fail_after.is_some() {
                return Err(Error::Fetch("connection reset".into()));
            }
            Ok(())
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("vanuku-dictate-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn leftovers(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .map(|rd| {
                rd.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn installs_verifies_and_unpacks() {
        let plain: Vec<u8> = (0..50_000u32).map(|n| (n % 251) as u8).collect();
        let packed = gz(&plain);
        let pack = test_pack(&plain, &packed);
        let root = scratch("ok");

        let mut last = 0;
        let dir = install(&root, pack, &Fake::new(packed), &mut |p| {
            assert!(p.received >= last, "progress went backwards");
            last = p.received;
        })
        .unwrap();

        assert_eq!(fs::read(dir.join("test.bin")).unwrap(), plain);
        assert_eq!(leftovers(&dir), ["test.bin"]);
        assert!(is_installed(&root, pack));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_complete_install_is_not_downloaded_again() {
        let plain = vec![9u8; 4_000];
        let packed = gz(&plain);
        let pack = test_pack(&plain, &packed);
        let root = scratch("again");
        let fetcher = Fake::new(packed);
        install(&root, pack, &fetcher, &mut |_| {}).unwrap();
        install(&root, pack, &fetcher, &mut |_| {}).unwrap();
        assert_eq!(fetcher.calls.get(), 1);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_checksum_mismatch_installs_nothing() {
        let plain = vec![1u8; 4_000];
        let packed = gz(&plain);
        let pack = test_pack(&plain, &packed);
        let mut tampered = packed.clone();
        let last = tampered.len() - 12;
        tampered[last] ^= 0xff;
        let root = scratch("tamper");

        let err = install(&root, pack, &Fake::new(tampered), &mut |_| {}).unwrap_err();
        assert!(matches!(err, Error::Checksum { .. }), "{err}");
        assert!(!is_installed(&root, pack));
        assert!(leftovers(&pack_dir(&root, pack)).is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_interrupted_download_installs_nothing_and_can_be_retried() {
        let plain: Vec<u8> = (0..20_000u32).map(|n| (n % 13) as u8).collect();
        let packed = gz(&plain);
        let pack = test_pack(&plain, &packed);
        let root = scratch("cut");

        let mut cut = Fake::new(packed.clone());
        cut.fail_after = Some(packed.len() / 2);
        assert!(install(&root, pack, &cut, &mut |_| {}).is_err());
        assert!(!is_installed(&root, pack));
        assert!(leftovers(&pack_dir(&root, pack)).is_empty());

        install(&root, pack, &Fake::new(packed), &mut |_| {}).unwrap();
        assert!(is_installed(&root, pack));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_wrong_unpacked_size_is_rejected() {
        let plain = vec![5u8; 4_000];
        let packed = gz(&plain);
        // The catalog expects a different unpacked size than the archive holds.
        let wrong = test_pack(&vec![5u8; 3_999], &packed);
        let root = scratch("size");
        let err = install(&root, wrong, &Fake::new(packed), &mut |_| {}).unwrap_err();
        assert!(matches!(err, Error::Unpack { .. }), "{err}");
        assert!(!is_installed(&root, wrong));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn remove_deletes_the_pack_and_tolerates_absence() {
        let plain = vec![2u8; 100];
        let packed = gz(&plain);
        let pack = test_pack(&plain, &packed);
        let root = scratch("rm");
        install(&root, pack, &Fake::new(packed), &mut |_| {}).unwrap();
        remove(&root, pack).unwrap();
        assert!(!is_installed(&root, pack));
        remove(&root, pack).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }
}

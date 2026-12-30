//! The language packs Swaraq Lite knows about. Data only: no download or load logic lives here, so
//! a second way of obtaining a pack never has to touch this file.
//!
//! Every pack is pinned to a revision of Telegram's Hugging Face repository, and every file to a
//! SHA-256, so the bytes cannot change under us.

/// A file inside a pack, as published and as installed.
pub struct PackFile {
    /// Path inside the repository. The file is published gzipped.
    pub remote: &'static str,
    /// Name once installed (gunzipped) in the pack directory.
    pub local: &'static str,
    /// SHA-256 of the file **as downloaded** (the `.gz`), lower-case hex.
    pub sha256: &'static str,
    /// Size of the download.
    pub download_bytes: u64,
    /// Size once unpacked. Used to recognise a complete install.
    pub unpacked_bytes: u64,
}

pub struct Pack {
    pub id: &'static str,
    pub label: &'static str,
    /// Hugging Face repository.
    pub repo: &'static str,
    /// The commit the files are pinned to.
    pub revision: &'static str,
    /// Languages inside the pack, as `(display name, TinyASR code)`. A session recognises one.
    pub languages: &'static [(&'static str, &'static str)],
    pub files: &'static [PackFile],
}

/// File name of the ASR model after install.
pub const MODEL_FILE: &str = "model.tzf";
/// File name of the voice-activity model after install.
pub const VAD_FILE: &str = "silero_vad.onnx";

pub static PACKS: &[Pack] = &[Pack {
    id: "hi-mr-ur",
    label: "Hindi, Marathi, Urdu",
    repo: "TelegramMessenger/TinyASR",
    revision: "0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239",
    languages: &[("Hindi", "hi"), ("Marathi", "mr"), ("Urdu", "ur")],
    files: &[
        PackFile {
            remote: "models/hi-mr-ur.tzf.gz",
            local: MODEL_FILE,
            sha256: "e3e961db0dfb0fc7508b70015280a1e7aae97d5a458840ca08b7d475e59a94ed",
            download_bytes: 31_845_582,
            unpacked_bytes: 42_916_681,
        },
        PackFile {
            remote: "models/silero_vad.onnx.gz",
            local: VAD_FILE,
            sha256: "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
            download_bytes: 1_936_861,
            unpacked_bytes: 2_204_103,
        },
    ],
}];

pub fn find(id: &str) -> Option<&'static Pack> {
    PACKS.iter().find(|p| p.id == id)
}

impl Pack {
    pub fn download_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.download_bytes).sum()
    }

    pub fn url(&self, file: &PackFile) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repo, self.revision, file.remote
        )
    }

    /// The TinyASR code for a language, accepting the code (`hi`), a locale (`hi-IN`) or the name
    /// (`Hindi`), in any case.
    pub fn language_code(&self, wanted: &str) -> Option<&'static str> {
        let primary = wanted.trim().split(['-', '_']).next().unwrap_or_default();
        self.languages
            .iter()
            .find(|(name, code)| {
                code.eq_ignore_ascii_case(primary) || name.eq_ignore_ascii_case(wanted.trim())
            })
            .map(|(_, code)| *code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digests_are_sha256_hex() {
        for pack in PACKS {
            for f in pack.files {
                assert_eq!(f.sha256.len(), 64, "{}", f.remote);
                assert!(
                    f.sha256
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                );
                assert!(f.remote.ends_with(".gz"));
            }
            assert_eq!(pack.revision.len(), 40);
        }
    }

    #[test]
    fn languages_resolve_from_codes_locales_and_names() {
        let pack = find("hi-mr-ur").unwrap();
        assert_eq!(pack.language_code("hi"), Some("hi"));
        assert_eq!(pack.language_code("mr-IN"), Some("mr"));
        assert_eq!(pack.language_code("UR_PK"), Some("ur"));
        assert_eq!(pack.language_code("Marathi"), Some("mr"));
        assert_eq!(pack.language_code("en"), None);
        assert_eq!(pack.language_code(""), None);
    }

    #[test]
    fn url_is_pinned_to_the_revision() {
        let pack = find("hi-mr-ur").unwrap();
        assert_eq!(
            pack.url(&pack.files[0]),
            "https://huggingface.co/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models/hi-mr-ur.tzf.gz"
        );
    }
}

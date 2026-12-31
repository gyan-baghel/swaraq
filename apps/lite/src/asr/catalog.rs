//! The language packs Vanuku Dictate knows about. Data only: no download or load logic lives here, so
//! a second way of obtaining a pack never has to touch this file.
//!
//! Every pack is pinned to a revision of Telegram's Hugging Face repository, and every file to a
//! SHA-256, so the bytes cannot change under us. The sizes and digests were read from the Hugging
//! Face API at that revision (the LFS object id is the SHA-256 of the file), and the unpacked
//! size from the gzip trailer of each file; the language codes are the ones written inside each
//! model file.

/// A file inside a pack, as published and as installed.
#[derive(Debug)]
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

#[derive(Debug)]
pub struct Pack {
    pub id: &'static str,
    pub label: &'static str,
    /// Hugging Face repository.
    pub repo: &'static str,
    /// The commit the files are pinned to.
    pub revision: &'static str,
    /// Languages inside the pack, as `(display name, TinyASR code)`. A session recognises one. The
    /// first is the pack's default.
    pub languages: &'static [(&'static str, &'static str)],
    pub files: &'static [PackFile],
}

/// File name of the ASR model after install.
pub const MODEL_FILE: &str = "model.tzf";
/// File name of the voice-activity model after install.
pub const VAD_FILE: &str = "silero_vad.onnx";

/// The pack used when neither the command line nor the settings name one.
pub const DEFAULT_PACK: &str = "hi-mr-ur";

const REPO: &str = "TelegramMessenger/TinyASR";
const REVISION: &str = "0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239";

/// The voice-activity model every pack is used with. Each pack directory gets its own copy.
const VAD: PackFile = PackFile {
    remote: "models/silero_vad.onnx.gz",
    local: VAD_FILE,
    sha256: "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
    download_bytes: 1_936_861,
    unpacked_bytes: 2_204_103,
};

/// One catalog entry: the pack named `$id` upstream (`models/<id>.tzf.gz`), plus the shared VAD.
macro_rules! pack {
    ($id:literal, $label:literal, $sha:literal, $download:literal, $unpacked:literal,
     [$(($name:literal, $code:literal)),+ $(,)?]) => {
        Pack {
            id: $id,
            label: $label,
            repo: REPO,
            revision: REVISION,
            languages: &[$(($name, $code)),+],
            files: &[
                PackFile {
                    remote: concat!("models/", $id, ".tzf.gz"),
                    local: MODEL_FILE,
                    sha256: $sha,
                    download_bytes: $download,
                    unpacked_bytes: $unpacked,
                },
                VAD,
            ],
        }
    };
}

/// Every pack Telegram publishes for the pinned revision. Ids are the upstream names, and are
/// stored in settings, so they must never change. The default pack comes first, then the packs
/// with English, then the rest in alphabetical order.
pub static PACKS: &[Pack] = &[
    pack!(
        "hi-mr-ur",
        "Hindi, Marathi, Urdu",
        "e3e961db0dfb0fc7508b70015280a1e7aae97d5a458840ca08b7d475e59a94ed",
        31_845_582,
        42_916_681,
        [("Hindi", "hi"), ("Marathi", "mr"), ("Urdu", "ur")]
    ),
    pack!(
        "en-es-it-pt",
        "English, Spanish, Italian, Portuguese",
        "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20",
        32_201_841,
        36_923_569,
        [
            ("English", "en"),
            ("Spanish", "es"),
            ("Italian", "it"),
            ("Portuguese", "pt")
        ]
    ),
    pack!(
        "en-ru-uk",
        "English, Russian, Ukrainian",
        "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53",
        33_400_935,
        38_257_705,
        [("English", "en"), ("Russian", "ru"), ("Ukrainian", "uk")]
    ),
    pack!(
        "en-fa",
        "English, Persian",
        "026ec5da9f9eede7619f2c18e1fe2766a389dd6368f998572d2edc7cb9e36411",
        30_111_631,
        34_619_127,
        [("English", "en"), ("Persian", "fa")]
    ),
    pack!(
        "en-km",
        "English, Khmer",
        "3c967ecf85208ef859f8610084df306b844f01a82f072aeda1413f960774d590",
        30_127_841,
        34_618_350,
        [("English", "en"), ("Khmer", "km")]
    ),
    pack!(
        "am",
        "Amharic",
        "51a75b6df8bdc1b1d220015c5a9849499dfe63b8e1c59b7e9d4fa5777f6bb827",
        36_730_123,
        41_182_851,
        [("Amharic", "am")]
    ),
    pack!(
        "ar",
        "Arabic, with regional dialects",
        "ab77dcb6a17fd2b4b0d0ecf1534f6b1147ab28dbabcd6e5a4c4340bdd5eeb4e3",
        31_288_180,
        47_732_701,
        [
            ("Arabic", "ar"),
            ("Arabic (Egyptian)", "ar-EG"),
            ("Arabic (Levantine)", "ar-Levantine"),
            ("Arabic (Gulf)", "ar-Gulf"),
            ("Arabic (Iraqi)", "ar-IQ"),
            ("Arabic (Moroccan)", "ar-MA"),
            ("Arabic (Algerian)", "ar-DZ"),
            ("Arabic (Tunisian)", "ar-TN"),
            ("Arabic (Libyan)", "ar-LY"),
            ("Arabic (Sudanese)", "ar-SD"),
            ("Arabic (Yemeni)", "ar-YE"),
            ("Arabic (Mauritanian)", "ar-MR")
        ]
    ),
    pack!(
        "be",
        "Belarusian",
        "550c75a2e67f7d9a8f9a294a30d174ea3d4e6823035ce7905581f034c406f744",
        36_771_925,
        41_182_431,
        [("Belarusian", "be")]
    ),
    pack!(
        "bg-sr-hr-bs-sl-mk",
        "Bulgarian, Serbian, Croatian, Bosnian, Slovenian, Macedonian",
        "5a0818f88129b4ca15a6e5684901329a056661d9b8b8025d69ac8bb242d9d189",
        36_792_910,
        41_178_617,
        [
            ("Bulgarian", "bg"),
            ("Serbian (Cyrillic)", "sr"),
            ("Serbian (Latin)", "sr_latn"),
            ("Croatian", "hr"),
            ("Bosnian", "bs"),
            ("Slovenian", "sl"),
            ("Macedonian", "mk")
        ]
    ),
    pack!(
        "bn",
        "Bengali",
        "acf676cdf33b97072f83224a5af7af105f1a4d86d7e448b6a4afc5d387cba791",
        35_834_382,
        40_115_488,
        [("Bengali", "bn")]
    ),
    pack!(
        "el",
        "Greek",
        "d3f8672c1908d2bcc34c92ee33b32ea89deea0c0e94559b923d5b4a7f3cc2361",
        35_845_004,
        40_113_843,
        [("Greek", "el")]
    ),
    pack!(
        "fa",
        "Persian",
        "88dce8f9af55e337f325834222808017fe5764a35e5a8ac52375b4779808e71f",
        35_815_690,
        40_114_515,
        [("Persian", "fa")]
    ),
    pack!(
        "fr-de",
        "French, German",
        "bad824503ae2250abab9004e36e863746e540209e01200a2294314e185a6b226",
        32_274_593,
        37_013_290,
        [("French", "fr"), ("German", "de")]
    ),
    pack!(
        "gu-bn-pa-si-or-as",
        "Gujarati, Bengali, Punjabi, Sinhala, Odia, Assamese",
        "5199fb8981ed019731d7baa1b078043607814b9c10ee76f0ef741a4583d9c83d",
        38_290_793,
        42_788_832,
        [
            ("Gujarati", "gu"),
            ("Bengali", "bn"),
            ("Punjabi", "pa"),
            ("Sinhala", "si"),
            ("Odia", "or"),
            ("Assamese", "as")
        ]
    ),
    pack!(
        "he",
        "Hebrew",
        "dcda824d137c690816796803af6dfccaab82beb3a1d9387e446803b12aa2d365",
        37_799_563,
        42_249_722,
        [("Hebrew", "he")]
    ),
    pack!(
        "hu-fi-et",
        "Hungarian, Finnish, Estonian",
        "1a9748a89206e1dd0d34111d36e9c26e6ce81118da9258287601adcaaebca353",
        37_774_766,
        42_240_304,
        [("Hungarian", "hu"), ("Finnish", "fi"), ("Estonian", "et")]
    ),
    pack!(
        "id-ms",
        "Indonesian, Malay",
        "5f4dc3a9a59b4ffbac3dfcef3cbd487c1859cb3967f38c1400e7a85230ae7eac",
        31_307_736,
        37_020_915,
        [("Indonesian", "id"), ("Malay", "ms")]
    ),
    pack!(
        "ja",
        "Japanese",
        "a45ae9ceefd835f445129186d305162ee40a2c7603b2c8bd762e4a51cbb303d7",
        38_764_152,
        43_302_166,
        [
            ("Japanese", "ja"),
            ("Japanese (Hiragana only)", "ja-Hira"),
            ("Japanese (Katakana only)", "ja-Kana")
        ]
    ),
    pack!(
        "ka-hy",
        "Georgian, Armenian",
        "28977ea8f4dae34968e1bc8f717dc8c34773fdbad97e5991c4fa369e22e5d73b",
        36_813_389,
        41_183_471,
        [("Georgian", "ka"), ("Armenian", "hy")]
    ),
    pack!(
        "kk-ky",
        "Kazakh, Kyrgyz",
        "9af0bc3bb49824d7c5e02a9f81118b19d5d8984af75479a8ab18e8e0ccc7bd12",
        37_766_858,
        42_249_763,
        [("Kazakh", "kk"), ("Kyrgyz", "ky")]
    ),
    pack!(
        "ko",
        "Korean",
        "90628502ceb88b0d06f7d47a0d01f2a2c5be7ff5df940050c8a58837396a24f0",
        37_771_646,
        42_241_406,
        [("Korean", "ko")]
    ),
    pack!(
        "ku",
        "Kurdish (Kurmanji, Sorani)",
        "142e1985f19571e75761fecd7d40d27d67f6c21090e4245cdebbb28205b08ae8",
        36_787_158,
        41_178_347,
        [
            ("Kurdish (Kurmanji)", "ku-Kurmanji"),
            ("Kurdish (Sorani)", "ku-Sorani")
        ]
    ),
    pack!(
        "lt-lv",
        "Lithuanian, Latvian",
        "908d833e27a77289c20ff114b9567e45836d33eb7b79af037df649906b7d6991",
        36_807_639,
        41_175_992,
        [("Lithuanian", "lt"), ("Latvian", "lv")]
    ),
    pack!(
        "mn",
        "Mongolian",
        "4ad0c074a4996f2e7de27a96504b5967fb53dc218b1c701c7c7b34d87f50f295",
        36_715_471,
        41_184_009,
        [("Mongolian", "mn")]
    ),
    pack!(
        "my",
        "Burmese",
        "d0deec7b8c745e5f66424c3b98e745d300b0c5f881372a040216dfcbdffda7ce",
        35_838_550,
        40_117_529,
        [("Burmese", "my")]
    ),
    pack!(
        "nl-sv-no-da-is-af",
        "Dutch, Swedish, Norwegian, Danish, Icelandic, Afrikaans",
        "f3953e13b986071c11fc333ae6d9ca973fc0a67e9364fb5203e4ac7082e8d234",
        38_278_216,
        42_774_575,
        [
            ("Dutch", "nl"),
            ("Swedish", "sv"),
            ("Norwegian (Bokmål)", "no-Bokmål"),
            ("Norwegian (Nynorsk)", "no-Nynorsk"),
            ("Danish", "da"),
            ("Icelandic", "is"),
            ("Afrikaans", "af")
        ]
    ),
    pack!(
        "pl-cs-sk",
        "Polish, Czech, Slovak",
        "66ecf9a7b787e9dc77e8b1eb56357e38f309101ea8c531825b34961f8da891fd",
        31_813_763,
        39_697_123,
        [("Polish", "pl"), ("Czech", "cs"), ("Slovak", "sk")]
    ),
    pack!(
        "ro-sq",
        "Romanian, Albanian",
        "3ded1e7a2330cf38ebabbf1521d90f91ab6f3c32fbf01be009910fc190546d91",
        36_809_390,
        41_175_750,
        [("Romanian", "ro"), ("Albanian", "sq")]
    ),
    pack!(
        "ta-te-kn-ml",
        "Tamil, Telugu, Kannada, Malayalam",
        "650a602c38c3472f0edc7aed79419fa059dc1b8887dc2e49e2333503add04853",
        38_749_394,
        43_324_246,
        [
            ("Tamil", "ta"),
            ("Telugu", "te"),
            ("Kannada", "kn"),
            ("Malayalam", "ml")
        ]
    ),
    pack!(
        "tg",
        "Tajik",
        "362f72d70df36b7c7dfeb78b440165d2c3035468dcb39eed0997aa371ebe2f69",
        36_742_394,
        41_182_427,
        [("Tajik", "tg")]
    ),
    pack!(
        "th-lo",
        "Thai, Lao",
        "0293cfe94a3a344c308365e348570427d6436f7bcc737da961d69eedc4c2b7d8",
        36_804_870,
        41_183_271,
        [("Thai", "th"), ("Lao", "lo")]
    ),
    pack!(
        "tk",
        "Turkmen",
        "17c8a03f92f6a80f3d20536fea81b685b8fe801f7b2226c767cf0f27fb27c967",
        36_778_359,
        41_178_490,
        [("Turkmen", "tk")]
    ),
    pack!(
        "tr-az",
        "Turkish, Azerbaijani",
        "8c24de3262e4615cb0734a32be7ebf9e48eaddf60d9a9bfd4f95d16bb0691a78",
        31_313_496,
        37_020_527,
        [("Turkish", "tr"), ("Azerbaijani", "az")]
    ),
    pack!(
        "tt-ba",
        "Tatar, Bashkir",
        "3417ec872ce7cd9fff0935534a01d788d05b66d5c3e1b6c84f2b46d020442052",
        37_754_681,
        42_248_672,
        [("Tatar", "tt"), ("Bashkir", "ba")]
    ),
    pack!(
        "uz",
        "Uzbek",
        "28593eb4d94907077162a508c3953913e25ee1ae7e1c49888812e86e4a955546",
        34_192_838,
        39_151_265,
        [
            ("Uzbek (Latin)", "uz-Latn"),
            ("Uzbek (mixed)", "uz-Latin-Russian"),
            ("Uzbek (Cyrillic)", "uz-Cyrl")
        ]
    ),
    pack!(
        "vi",
        "Vietnamese",
        "57435cb0ccc03aabd571b15fe550dcb5474f7abc75d4e7f541aaa7d5cf6d25fe",
        36_794_068,
        41_179_177,
        [("Vietnamese", "vi")]
    ),
    pack!(
        "yue",
        "Cantonese",
        "8e7cce5aed5c546930259bb7f0eb5073b72194c2a403775b5b30e00c32fec29e",
        39_728_127,
        44_359_429,
        [("Cantonese", "yue")]
    ),
    pack!(
        "zh",
        "Chinese (Simplified, Traditional)",
        "533cd1ccf30fc6f4e0308dfa81f80f0323bacc51a927c1850a24e7a8e176bb59",
        37_248_428,
        49_852_403,
        [
            ("Chinese (Simplified)", "zh-Hans"),
            ("Chinese (Traditional)", "zh-Hant")
        ]
    ),
];

pub fn find(id: &str) -> Option<&'static Pack> {
    PACKS.iter().find(|p| p.id == id)
}

/// The ids of every pack, for messages.
pub fn ids() -> Vec<&'static str> {
    PACKS.iter().map(|p| p.id).collect()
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

    /// The code of the pack's default language: its first.
    pub fn default_language(&self) -> &'static str {
        self.languages.first().map_or("", |(_, code)| code)
    }

    /// The codes of every language, comma separated, for messages.
    pub fn language_codes(&self) -> String {
        self.languages
            .iter()
            .map(|(_, code)| *code)
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The display name of a language code of this pack.
    pub fn language_name(&self, code: &str) -> Option<&'static str> {
        self.languages
            .iter()
            .find(|(_, c)| *c == code)
            .map(|(name, _)| *name)
    }

    /// The TinyASR code for a language, accepting the code (`hi`, `ar-EG`), a locale (`hi-IN`) or
    /// the name (`Hindi`), in any case, with `-` or `_`. A bare language (`zh`, `uz`) or a locale
    /// without a variant of its own (`ja-JP`) means the first variant the pack has.
    pub fn language_code(&self, wanted: &str) -> Option<&'static str> {
        let wanted = wanted.trim();
        if wanted.is_empty() {
            return None;
        }
        let same = |a: &str, b: &str| {
            a.len() == b.len()
                && a.bytes().zip(b.bytes()).all(|(a, b)| {
                    a.eq_ignore_ascii_case(&b)
                        || (matches!(a, b'-' | b'_') && matches!(b, b'-' | b'_'))
                })
        };
        let primary = |s: &str| s.split(['-', '_']).next().unwrap_or_default().to_owned();
        self.languages
            .iter()
            .find(|(_, code)| same(code, wanted))
            .or_else(|| {
                self.languages
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
            })
            .or_else(|| {
                let wanted = primary(wanted);
                self.languages
                    .iter()
                    .find(|(_, code)| primary(code).eq_ignore_ascii_case(&wanted))
            })
            .map(|(_, code)| *code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn digests_are_sha256_hex() {
        for pack in PACKS {
            assert_eq!(pack.files.len(), 2, "{}", pack.id);
            for f in pack.files {
                assert_eq!(f.sha256.len(), 64, "{}", f.remote);
                assert!(
                    f.sha256
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                );
                assert!(f.remote.ends_with(".gz"));
                assert!(f.download_bytes > 1_000_000 && f.unpacked_bytes > f.download_bytes);
            }
            assert_eq!(pack.revision.len(), 40);
        }
    }

    #[test]
    fn ids_are_unique_and_match_their_files() {
        let mut seen = HashSet::new();
        for pack in PACKS {
            assert!(seen.insert(pack.id), "duplicate pack id {}", pack.id);
            assert_eq!(
                pack.files[0].remote,
                format!("models/{}.tzf.gz", pack.id),
                "{}",
                pack.id
            );
            assert_eq!(pack.files[0].local, MODEL_FILE);
            assert_eq!(pack.files[1].local, VAD_FILE);
            // Two different packs are never the same file.
            assert!(
                PACKS
                    .iter()
                    .filter(|p| p.files[0].sha256 == pack.files[0].sha256)
                    .count()
                    == 1,
                "{}",
                pack.id
            );
        }
    }

    #[test]
    fn the_default_pack_exists_and_comes_first() {
        assert_eq!(PACKS[0].id, DEFAULT_PACK);
        assert_eq!(find(DEFAULT_PACK).unwrap().default_language(), "hi");
        assert!(find("nope").is_none());
    }

    #[test]
    fn every_pack_has_distinct_languages() {
        for pack in PACKS {
            assert!(!pack.languages.is_empty(), "{}", pack.id);
            assert!(!pack.label.is_empty());
            let mut names = HashSet::new();
            let mut codes = HashSet::new();
            for (name, code) in pack.languages {
                assert!(!name.is_empty() && !code.is_empty(), "{}", pack.id);
                assert!(names.insert(*name), "{}: duplicate name {name}", pack.id);
                assert!(
                    codes.insert(code.to_ascii_lowercase()),
                    "{}: duplicate code {code}",
                    pack.id
                );
                // Each language must resolve to itself, by code and by name.
                assert_eq!(pack.language_code(code), Some(*code), "{}", pack.id);
                assert_eq!(pack.language_code(name), Some(*code), "{}", pack.id);
            }
        }
    }

    #[test]
    fn the_english_packs_offer_english() {
        for id in ["en-es-it-pt", "en-ru-uk", "en-fa", "en-km"] {
            let pack = find(id).unwrap();
            assert_eq!(pack.default_language(), "en", "{id}");
            assert_eq!(pack.language_code("English"), Some("en"));
            assert_eq!(pack.language_code("en-US"), Some("en"));
        }
        assert_eq!(
            find("en-es-it-pt").unwrap().language_code("pt-BR"),
            Some("pt")
        );
        assert_eq!(find("en-ru-uk").unwrap().language_code("uk"), Some("uk"));
        assert!(find("hi-mr-ur").unwrap().language_code("en").is_none());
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
    fn variants_resolve_to_their_own_code_or_the_first() {
        let zh = find("zh").unwrap();
        assert_eq!(zh.language_code("zh"), Some("zh-Hans"));
        assert_eq!(zh.language_code("zh-CN"), Some("zh-Hans"));
        assert_eq!(zh.language_code("zh_hant"), Some("zh-Hant"));
        let ar = find("ar").unwrap();
        assert_eq!(ar.language_code("ar"), Some("ar"));
        assert_eq!(ar.language_code("AR-eg"), Some("ar-EG"));
        let uz = find("uz").unwrap();
        assert_eq!(uz.language_code("uz"), Some("uz-Latn"));
        assert_eq!(uz.language_code("uz-Cyrl"), Some("uz-Cyrl"));
        let no = find("nl-sv-no-da-is-af").unwrap();
        assert_eq!(no.language_code("no"), Some("no-Bokmål"));
        assert_eq!(no.language_code("nb"), None);
    }

    #[test]
    fn language_helpers_describe_the_pack() {
        let pack = find("en-fa").unwrap();
        assert_eq!(pack.language_codes(), "en, fa");
        assert_eq!(pack.language_name("fa"), Some("Persian"));
        assert_eq!(pack.language_name("zz"), None);
    }

    #[test]
    fn url_is_pinned_to_the_revision() {
        let pack = find("hi-mr-ur").unwrap();
        assert_eq!(
            pack.url(&pack.files[0]),
            "https://huggingface.co/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models/hi-mr-ur.tzf.gz"
        );
        let en = find("en-es-it-pt").unwrap();
        assert!(en.url(&en.files[0]).ends_with("/models/en-es-it-pt.tzf.gz"));
    }

    #[test]
    fn the_hindi_pack_is_unchanged() {
        // The pack the app shipped with: its pins must never drift.
        let pack = find("hi-mr-ur").unwrap();
        assert_eq!(
            pack.files[0].sha256,
            "e3e961db0dfb0fc7508b70015280a1e7aae97d5a458840ca08b7d475e59a94ed"
        );
        assert_eq!(
            (pack.files[0].download_bytes, pack.files[0].unpacked_bytes),
            (31_845_582, 42_916_681)
        );
        assert_eq!(pack.language_codes(), "hi, mr, ur");
    }
}

use regex::Regex;
use serde_json::Value;

/// ECMAScript whitespace, used by the previous frontend formatter.
fn space(c: char) -> bool {
    matches!(c, '\u{9}'..='\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}
pub struct Formatter {
    sentence: bool,
    letters: Regex,
    word: Regex,
    vocabulary: Vec<(Regex, String)>,
}
impl Formatter {
    pub fn new(settings: &Value) -> Result<Self, String> {
        let mut vocabulary = vec![];
        if let Some(entries) = settings["customVocabulary"].as_array() {
            for entry in entries {
                let source = entry["source"].as_str().unwrap_or("").trim_matches(space);
                if !source.is_empty() {
                    vocabulary.push((
                        Regex::new(&format!("(?i:{})", regex::escape(source)))
                            .map_err(|e| e.to_string())?,
                        entry["replacement"].as_str().unwrap_or("").to_string(),
                    ));
                }
            }
        }
        Ok(Self {
            sentence: settings["outputFormatting"] == "sentence",
            letters: Regex::new(r"\p{L}").unwrap(),
            word: Regex::new(r"[\p{L}\p{N}]").unwrap(),
            vocabulary,
        })
    }
    pub fn format(&self, text: &str) -> String {
        let mut text = text.trim_matches(space).to_string();
        if self.sentence && !text.is_empty() {
            text = text
                .split(space)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if let Some(m) = self.letters.find(&text) {
                text.replace_range(m.start()..m.end(), &m.as_str().to_uppercase());
            }
            if !text.ends_with(['.', '!', '?', '…']) {
                text.push('.');
            }
        }
        for (pattern, replacement) in &self.vocabulary {
            let mut result = String::new();
            let mut copied = 0;
            let mut search = 0;
            while let Some(m) = pattern.find_at(&text, search) {
                let before = text[..m.start()].chars().next_back();
                let after = text[m.end()..].chars().next();
                let boundary =
                    |c: Option<char>| c.is_none_or(|c| !self.word.is_match(&c.to_string()));
                if boundary(before) && boundary(after) {
                    result.push_str(&text[copied..m.start()]);
                    result.push_str(replacement);
                    copied = m.end();
                    search = m.end();
                } else {
                    search = m.start() + text[m.start()..].chars().next().unwrap().len_utf8();
                }
            }
            result.push_str(&text[copied..]);
            text = result;
        }
        text
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parity_fixtures() {
        let cases: Value =
            serde_json::from_str(include_str!("../../../tests/fixtures/formatting.json")).unwrap();
        for case in cases.as_array().unwrap() {
            assert_eq!(
                Formatter::new(&case["settings"])
                    .unwrap()
                    .format(case["input"].as_str().unwrap()),
                case["expected"].as_str().unwrap()
            );
        }
    }
}

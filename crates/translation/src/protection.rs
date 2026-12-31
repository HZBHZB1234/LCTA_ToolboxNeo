//! Stable, per-field placeholder map. A damaged group is never silently zipped onto text.
use super::*;
// The game already supplies a link for the visible text inside this span.
// It must not get an additional automatic keyword delimiter.
pub(crate) static LINKED_STATUS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?:<sprite name="[\w.-]+">)?(?:<color=#[a-fA-F0-9]+>|<u>)*<link="([\w.-]+)">[^<>\n]+(?:</color>|</u>)*</link>(?:</color>|</u>)*"#
).unwrap()
});
static SLOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"⟦T([0-9]+)⟧").unwrap());
pub struct Protected<'a> {
    parts: Vec<&'a str>,
}
impl<'a> Protected<'a> {
    pub fn new(source: &'a str) -> Self {
        Self {
            parts: codes(source),
        }
    }
    pub fn legend(&self) -> Glossary {
        self.parts
            .iter()
            .enumerate()
            .map(|(i, t)| (format!("⟦T{i}⟧"), t.to_string()))
            .collect()
    }
    pub fn mask(&self, text: &str) -> String {
        let mut used = vec![false; self.parts.len()];
        CODES
            .replace_all(text, |c: &regex::Captures<'_>| {
                if let Some(i) = self
                    .parts
                    .iter()
                    .enumerate()
                    .position(|(i, s)| !used[i] && *s == &c[0])
                {
                    used[i] = true;
                    format!("⟦T{i}⟧")
                } else {
                    String::new()
                }
            })
            .into_owned()
    }
    pub fn restore(&self, text: &str) -> String {
        let mut used = vec![false; self.parts.len()];
        SLOT.replace_all(text, |c: &regex::Captures<'_>| {
            if let Ok(i) = c[1].parse::<usize>() {
                if let Some(v) = self.parts.get(i) {
                    if !used[i] {
                        used[i] = true;
                        return v.to_string();
                    }
                }
            }
            c[0].to_owned()
        })
        .into_owned()
    }
}
pub fn plain(text: &str) -> std::borrow::Cow<'_, str> {
    CODES.replace_all(text, " ")
}

/// A highlighted literal amount moves as a unit with the numeral in Chinese.
/// Other styling, nested tags and the sequence of engine IDs remain strict.
static EMPHASIS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"<style="highlight">[+-]?\d+(?:\.\d+)?%?</style>"#).unwrap());
pub(crate) fn signature(source: &str) -> (Vec<&str>, Vec<&str>) {
    let mut tags = vec![];
    let mut cursor = 0;
    let mut numbers = vec![];
    for m in EMPHASIS.find_iter(source) {
        tags.extend(codes(&source[cursor..m.start()]));
        numbers.push(m.as_str());
        cursor = m.end();
    }
    tags.extend(codes(&source[cursor..]));
    (tags, numbers)
}

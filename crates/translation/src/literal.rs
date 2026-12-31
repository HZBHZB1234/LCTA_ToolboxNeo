//! No-parse markup protects display text from keyword expansion. Its contents
//! remain translatable. The structural validator still sees all original codes.
use super::*;
use std::{borrow::Cow, ops::Range};

pub(crate) const INVALID: &str = "noparse 保护范围无效";
pub(crate) const OPEN: &str = "<noparse>";
pub(crate) const CLOSE: &str = "</noparse>";
static MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</?noparse\b").unwrap());
static PAIR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<noparse>(.*?)</noparse>").unwrap());

pub(crate) fn present(s: &str) -> bool {
    s.contains('<') && MARKER.is_match(s)
}
pub(crate) fn spans(s: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    PAIR.find_iter(s).map(|m| m.range())
}
pub(crate) fn contents(s: &str) -> impl Iterator<Item = &str> {
    PAIR.captures_iter(s).map(|c| c.get(1).unwrap().as_str())
}
pub(crate) fn masked(s: &str) -> Cow<'_, str> {
    if present(s) {
        PAIR.replace_all(s, " ")
    } else {
        Cow::Borrowed(s)
    }
}

pub(crate) fn can_wrap(u: &Unit, name: &str, dict: &Glossary) -> bool {
    buffs::eligible(u)
        && !name.is_empty()
        && name == name.trim()
        && !name.contains(['<', '>', '[', ']', '{', '}', '⟦', '⟧', '\r', '\n', '\\'])
        && name.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
        && dict.values().any(|s| s.trim() == name)
}

// A required pair must keep its position among the other protected tokens,
// including placeholders. A newly inserted pair may contain no tokens at all.
struct Span<'a> {
    start: usize,
    end: usize,
    anchor: usize,
    body: &'a str,
    in_link: bool,
}
fn parse(s: &str) -> Option<Vec<Span<'_>>> {
    let mut out = vec![];
    let mut cursor = 0;
    let mut anchor = 0;
    let mut link = false;
    if !present(s) {
        return Some(out);
    }
    for c in PAIR.captures_iter(s) {
        let m = c.get(0)?;
        let body = c.get(1)?.as_str();
        let gap = &s[cursor..m.start()];
        if present(gap) || present(body) || body.trim().is_empty() {
            return None;
        }
        for code in CODES.find_iter(gap) {
            anchor += 1;
            if code.as_str().to_ascii_lowercase().starts_with("<link=") {
                link = true;
            }
            if code.as_str().eq_ignore_ascii_case("</link>") {
                link = false;
            }
        }
        out.push(Span {
            start: m.start(),
            end: m.end(),
            anchor,
            body,
            in_link: link,
        });
        anchor += CODES.find_iter(body).count();
        cursor = m.end();
    }
    (!present(&s[cursor..])).then_some(out)
}

fn extras<'a>(u: &Unit, cn: &'a str, dict: &Glossary) -> Option<Vec<Span<'a>>> {
    let required = parse(u.source())?;
    let actual = parse(cn)?;
    let mut pending = BTreeMap::new();
    for span in required {
        *pending
            .entry((span.anchor, codes(span.body)))
            .or_insert(0usize) += 1;
    }
    let mut optional = Vec::new();
    for span in actual {
        // Pairs on either side of ordinary text may share the same anchor.
        // Reserve required positions first for text that cannot be an addition.
        if !span.in_link && can_wrap(u, span.body, dict) {
            optional.push(span);
        } else {
            let n = pending.get_mut(&(span.anchor, codes(span.body)))?;
            *n = n.checked_sub(1)?;
        }
    }
    optional.retain(|span| {
        if let Some(n) = pending.get_mut(&(span.anchor, Vec::new())) {
            if *n > 0 {
                *n -= 1;
                return false;
            }
        }
        true
    });
    pending.values().all(|&n| n == 0).then_some(optional)
}

pub(crate) fn added_names<'a>(u: &Unit, cn: &'a str, dict: &Glossary) -> Vec<&'a str> {
    if !present(cn) {
        return vec![];
    }
    extras(u, cn, dict)
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.body)
        .collect()
}

/// Remove only optional, verified delimiters for tag comparison. Never remove
/// their text, or an original pair. The returned view is never exported.
pub(crate) fn structural_view<'a>(u: &Unit, cn: &'a str, dict: &Glossary) -> Option<Cow<'a, str>> {
    if !present(cn) && !present(u.source()) {
        return Some(Cow::Borrowed(cn));
    }
    let optional = extras(u, cn, dict)?;
    if optional.is_empty() {
        return Some(Cow::Borrowed(cn));
    }
    let mut view = String::new();
    let mut cursor = 0;
    for span in optional {
        view.push_str(&cn[cursor..span.start]);
        view.push_str(span.body);
        cursor = span.end;
    }
    view.push_str(&cn[cursor..]);
    Some(Cow::Owned(view))
}

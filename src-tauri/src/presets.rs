//! Optional built-in typography changes, only applied to new staged copies.
use super::*;
use regex::Regex;
use std::sync::LazyLock;
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([+\-]?[0-9]+(?:\.[0-9]+)?%?)").unwrap());
fn style(s: &str, tight: bool, highlight: bool) -> String {
    if s.contains('<') || s.contains('{') {
        return s.to_owned();
    }
    let mut value = if tight {
        neo_translation::normalize("技能", s)
    } else {
        s.to_owned()
    };
    if highlight {
        let mut out = String::new();
        for segment in value.split_inclusive(']') {
            let (before, code) = if let Some((part, id)) = segment.split_once('[') {
                (part, Some(id))
            } else {
                (segment, None)
            };
            out.push_str(&NUMBER.replace_all(before, "<b>$1</b>"));
            if let Some(id) = code {
                out.push('[');
                out.push_str(id)
            }
        }
        value = out;
    }
    value
}
fn fields(v: &mut Value, c: &Config) -> usize {
    match v {
        Value::Object(m) => {
            let mut count = 0;
            for (k, v) in m {
                if matches!(k.as_str(), "desc" | "summary") {
                    if let Some(t) = v.as_str() {
                        let s = style(t, c.spacing, c.highlight);
                        if t != s {
                            *v = json!(s);
                            count += 1
                        }
                        continue;
                    }
                }
                count += fields(v, c)
            }
            count
        }
        Value::Array(a) => a.iter_mut().map(|v| fields(v, c)).sum(),
        _ => 0,
    }
}
pub fn apply(dir: &Path, c: &Config, j: &Job) -> Result<usize> {
    if !c.spacing && !c.highlight {
        return Ok(0);
    }
    let mut changed = 0;
    for e in packages::files(dir) {
        j.check()?;
        let n = e.file_name().to_string_lossy().to_lowercase();
        if !n.ends_with(".json")
            || !["skills", "passive", "battlekeywords"]
                .iter()
                .any(|p| n.starts_with(p))
        {
            continue;
        }
        let mut v = read(e.path())?;
        let count = fields(&mut v, c);
        if count > 0 {
            save(e.path(), &v)?;
            changed += count
        }
    }
    Ok(changed)
}
#[test]
fn protects_markup() {
    assert_eq!(
        style("[Turn2] （+4%）呼吸法 ", true, true),
        "[Turn2] (<b>+4%</b>)呼吸法 "
    );
    for t in ["<0> 1", "{0} 2", "<b>1</b>"] {
        assert_eq!(style(t, true, true), t)
    }
}

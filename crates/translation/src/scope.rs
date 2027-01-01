//! Selection rules shared by the CLI, workbench and gap scanner.
//! Unknown fields are text candidates by default. No executable expressions.
use super::*;
use std::collections::BTreeSet;

const BUILTIN: &str = include_str!("../translation-exclusions.json");
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    files: Vec<String>,
    fields: Vec<String>,
    paths: Vec<PathRule>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathRule {
    file: String,
    path: String,
}

#[derive(Clone, Debug)]
pub struct Rules {
    fields: BTreeSet<String>,
    files: Vec<Regex>,
    paths: Vec<(Regex, Regex)>,
    pub revision: String,
}
pub static DEFAULT: LazyLock<Rules> =
    LazyLock::new(|| Rules::parse(None).expect("embedded translation exclusions"));

fn glob(s: &str) -> Result<Regex, String> {
    let pattern = s.trim().replace('\\', "/");
    if pattern.is_empty() || pattern.split('/').any(|part| part == "..") {
        return Err(format!("无效排除规则 {s}"));
    }
    let mut regex = String::from("(?i)^");
    let mut it = pattern.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '*' if it.peek() == Some(&'*') => {
                it.next();
                if it.peek() == Some(&'/') {
                    it.next();
                    regex.push_str("(?:.*/)?");
                } else {
                    regex.push_str(".*");
                }
            }
            '*' => regex.push_str("[^/]*"),
            '?' => regex.push_str("[^/]"),
            c => regex.push_str(&regex::escape(&c.to_string())),
        }
    }
    regex.push('$');
    Regex::new(&regex).map_err(|e| e.to_string())
}

pub fn relative(file: &str) -> String {
    let normalized = file.replace('\\', "/");
    let (dir, base) = normalized.rsplit_once('/').unwrap_or(("", &normalized));
    let base = ["KR_", "JP_", "EN_", "CN_"]
        .iter()
        .find_map(|p| base.strip_prefix(p))
        .unwrap_or(base);
    if dir.is_empty() {
        base.to_owned()
    } else {
        format!("{dir}/{base}")
    }
}

pub struct FileRules<'a> {
    pub excluded: bool,
    fields: &'a BTreeSet<String>,
    paths: Vec<&'a Regex>,
    notice: bool,
}
impl Rules {
    pub fn parse(extra: Option<&str>) -> Result<Self, String> {
        let mut rules = Self {
            fields: BTreeSet::new(),
            files: vec![],
            paths: vec![],
            revision: format!(
                "{:x}",
                Sha256::digest(format!("{BUILTIN}\n{}", extra.unwrap_or_default()).as_bytes())
            ),
        };
        for source in [Some(BUILTIN), extra].into_iter().flatten() {
            let cfg: Config = serde_json::from_str(source.trim_start_matches('\u{feff}'))
                .map_err(|e| e.to_string())?;
            for name in cfg.fields {
                if name.trim().is_empty() || name.contains(['*', '?', '/', '\\']) {
                    return Err(format!("无效字段排除规则 {name}"));
                }
                rules.fields.insert(name.trim().to_ascii_lowercase());
            }
            for f in cfg.files {
                rules.files.push(glob(&f)?);
            }
            for p in cfg.paths {
                if !p.path.starts_with('/') {
                    return Err("字段路径须以 / 开头".into());
                }
                rules.paths.push((glob(&p.file)?, glob(&p.path)?));
            }
        }
        Ok(rules)
    }
    pub fn for_file(&self, file: &str) -> FileRules<'_> {
        let file = relative(file);
        FileRules {
            excluded: self.files.iter().any(|g| g.is_match(&file)),
            fields: &self.fields,
            paths: self
                .paths
                .iter()
                .filter(|(f, _)| f.is_match(&file))
                .map(|(_, p)| p)
                .collect(),
            notice: file
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .starts_with("noticeDetail_"),
        }
    }
}
impl FileRules<'_> {
    /// Use real JSON pointers here, not the ID-bearing labels used for alignment.
    pub fn exclusion(&self, doc: &Value, path: &str, text: &str) -> Option<&'static str> {
        if self.excluded {
            return Some("file");
        }
        let mut p = path;
        while let Some((parent, part)) = p.rsplit_once('/') {
            if self.fields.contains(&part.trim().to_ascii_lowercase()) {
                return Some("field");
            }
            if self.paths.iter().any(|g| g.is_match(p)) {
                return Some("path");
            }
            p = parent;
        }
        if self.notice
            && path.ends_with("/formatValue")
            && doc
                .pointer(path.trim_end_matches("/formatValue"))
                .is_none_or(|v| v["formatKey"] != "Text")
        {
            return Some("notice-format");
        }
        let t = text.trim();
        if t.is_empty() || t == "-" {
            return Some("empty");
        }
        if RESOURCE.is_match(t) {
            return Some("resource");
        }
        if ENUM.is_match(t) {
            return Some("enum");
        }
        None
    }
}
static ENUM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+$").unwrap());

static RESOURCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)^(?:(?:https?://|assets[/\\]|resources[/\\])\S+|[a-z0-9_.-]+(?:[/\\][a-z0-9_.-]+)+\.(?:png|jpg|prefab|asset|bundle|ogg|wav)|#[0-9a-f]{6}(?:[0-9a-f]{2})?)$"
).unwrap()
});

/// Numbers, punctuation and tags may have an upstream rendering, but never
/// need a model call on their own.
pub fn literal_only(s: &str) -> bool {
    !protection::plain(s).chars().any(char::is_alphabetic)
}

pub fn useful_reference(s: &str) -> bool {
    !s.trim().is_empty() && !untranslated(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn open_ended_text_in_objects_and_arrays_but_not_identifiers() {
        let raw = json!({"dataList":[{"id":"이름","model":"모델","usage":"사용","key":"키",
            "futureText":"미래","teller":"돈키호테","nickName":"이상","storyList":[{"level":0,"story":"관찰"}],
            "options":[{"result":["첫","둘"]}],"asset":"Assets/Prefab/a.prefab","debugNodeID ":"DN-12",
            "numbers": [2,false,null],"empty":" - "}]});
        let rows = align("KR_New.json", &raw, "kr", &[]);
        assert_eq!(rows.len(), 6);
        assert!(rows
            .iter()
            .any(|u| u.label == r#"/dataList/="이름"/storyList/=0/story"#));
        assert!(rows
            .iter()
            .any(|u| u.kr == "미래" && !classified_field("futureText")));
        assert!(rows
            .iter()
            .all(|u| raw.pointer(&u.path) == Some(&json!(u.kr))));
    }
    #[test]
    fn scoped_extension_matches_relative_paths_and_excludes_subtrees() {
        let rules=Rules::parse(Some(r#"{"files":["Skip/**","DoNotTranslate-?.json"],"fields":["customId"],"paths":[{"file":"RPGSystem/*.json","path":"/dataList/*/internal/**/token"}]}"#)).unwrap();
        let raw = json!({"dataList":[{"ID":"1","customId":["abc"],"internal":{"token":"code","items":[{"token":"skip"}]},"message":"표시"}]});
        assert_eq!(
            align_with(&rules, r"RPGSystem\KR_A.json", &raw, "kr", &[]).len(),
            1
        );
        assert_eq!(
            align_with(&rules, "Other/KR_A.json", &raw, "kr", &[]).len(),
            3
        );
        for f in [
            "Info/version.json",
            "Font/test.json",
            "donottranslate-1.json",
            "Skip/sub/JP_DB.json",
        ] {
            assert!(align_with(&rules, f, &raw, "kr", &[]).is_empty());
        }
        assert!(Rules::parse(Some(r#"{"fields":["*"]}"#)).is_err());
        assert!(Rules::parse(Some(r#"{"typo":[]}"#)).is_err());
    }
    #[test]
    fn enum_and_notice_scopes_do_not_exclude_display_fields_elsewhere() {
        let doc = json!({"dataList":[{"keywords":["Agility","Charge"],"codeName":"class","name":"기술","formatKey":"Image","formatValue":"logo"}]});
        let names = |f: &str| {
            align(f, &doc, "kr", &[])
                .into_iter()
                .map(|u| u.kr)
                .collect::<Vec<_>>()
        };
        assert!(!names("Skills_any.json").contains(&"Charge".to_string()));
        assert!(names("Other.json").contains(&"Charge".to_string()));
        assert!(!names("AbnormalityGuides.json").contains(&"class".to_string()));
        assert!(!names("noticeDetail_1_kr.json").contains(&"logo".to_string()));
        assert!(!names("noticeDetail_1_kr.json").contains(&"Image".to_string()));
        let extra = json!({"label":"Keep going","flag":"ON_ATTACK","asset":"https://example.org/a","ratio":"15%"});
        assert_eq!(align("New.json", &extra, "kr", &[]).len(), 2);
        for s in ["{0}", "[WhenUse]", "100%", "..."] {
            assert!(literal_only(s));
        }
        for s in ["Open", "打开", "한국어", "[Charge] Count"] {
            assert!(!literal_only(s));
        }
    }
}

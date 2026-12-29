//! `[reader]` in `Source.toml`. `manifest.rs` has already refused an unknown key and a value of
//! another kind.

use crate::Status;
use crate::json::Value;
use crate::mapping::{ListMapping, Mapping};
use crate::scan::Scan;
use std::collections::HashSet;

/// A table below `[reader]`, with the name to call it by.
#[derive(Clone)]
pub struct Section<'a> {
    pub name: String,
    own: &'a Value,
}

impl<'a> Section<'a> {
    pub fn text(&self, key: &str) -> Option<&'a str> {
        self.own.get(key).and_then(Value::text)
    }

    pub fn need(&self, key: &str) -> Result<&'a str, String> {
        self.text(key).ok_or(self.lacks(key))
    }

    fn lacks(&self, key: &str) -> String {
        format!("[{}] lacks '{key}'", self.name)
    }

    /// The texts in this list, which can't be empty when it's there.
    pub fn texts(&self, key: &str) -> Result<Option<Vec<String>>, String> {
        let Some(list) = self.own.get(key).and_then(Value::array) else {
            return Ok(None);
        };
        let texts = list.iter().filter_map(Value::text).map(str::to_string);
        let texts: Vec<String> = texts.collect();
        match texts.is_empty() || texts.iter().any(|text| text.trim().is_empty()) {
            true => Err(format!(
                "'{}.{key}' is empty, or has an empty text in it",
                self.name
            )),
            false => Ok(Some(texts)),
        }
    }

    pub fn need_texts(&self, key: &str) -> Result<Vec<String>, String> {
        self.texts(key)?.ok_or(self.lacks(key))
    }

    /// One name of an element or attribute.
    pub fn need_name(&self, key: &str) -> Result<String, String> {
        named(&self.name, key, self.need(key)?)
    }

    /// Names of elements, none when it's left out.
    pub fn names(&self, key: &str) -> Result<Vec<String>, String> {
        let names = self.texts(key)?.unwrap_or_default();
        let names = names.iter().map(|name| named(&self.name, key, name));
        names.collect()
    }

    pub fn section(&self, key: &str) -> Option<Section<'a>> {
        let own = self.own.get(key)?;
        let name = format!("{}.{key}", self.name);
        own.object().map(|_| Section { name, own })
    }

    pub fn need_section(&self, key: &str) -> Result<Section<'a>, String> {
        self.section(key).ok_or(self.lacks(key))
    }

    /// The tables in this list.
    pub fn sections(&self, key: &str) -> Vec<Section<'a>> {
        let list = self.own.get(key).and_then(Value::array);
        let name = format!("{}.{key}", self.name);
        let list = list.unwrap_or_default().iter();
        list.map(|own| Section {
            name: name.clone(),
            own,
        })
        .collect()
    }

    /// The attribute in `status` and what each of its values means. `None` when it's left out.
    pub fn marks(&self) -> Result<Option<Marks>, String> {
        let Some(own) = self.section("status") else {
            return Ok(None);
        };
        let stated = own.need("attribute")?;
        let attribute = stated.strip_prefix('@').filter(|name| is_name(name));
        let attribute = attribute.ok_or(format!(
            "'{}.attribute' is an attribute, such as \"@status\"",
            own.name
        ))?;
        let mut values: Vec<(String, Status)> = Vec::new();
        let mut seen = HashSet::new();
        for status in [Status::Current, Status::NotYetInForce, Status::Repealed] {
            for value in own.texts(status.name())?.unwrap_or_default() {
                if !seen.insert(value.clone()) {
                    return Err(format!("[{}] gives one of its words twice", own.name));
                }
                values.push((value, status));
            }
        }
        if values.is_empty() {
            return Err(format!(
                "[{}] needs the publisher's words in 'current', 'not_yet_in_force' or 'repealed'",
                own.name
            ));
        }
        let attribute = attribute.into();
        Ok(Some(Marks { attribute, values }))
    }
}

fn named(section: &str, key: &str, name: &str) -> Result<String, String> {
    match is_name(name) {
        true => Ok(name.into()),
        false => Err(format!(
            "'{section}.{key}': '{name}' isn't the name of an element"
        )),
    }
}

/// An attribute with the publisher's marks, and the words it uses for each status.
#[derive(Debug)]
pub struct Marks {
    pub attribute: String,
    values: Vec<(String, Status)>,
}

impl Marks {
    /// `None` for a word that `Source.toml` doesn't have.
    pub fn status(&self, value: &[u8]) -> Option<Status> {
        let known = self.values.iter().find(|(own, _)| own.as_bytes() == value);
        known.map(|(_, status)| *status)
    }
}

/// Whether an element or attribute in a file the core can read could have this name.
pub fn is_name(name: &str) -> bool {
    let whole = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
    };
    match name.split_once(':') {
        Some((space, name)) => whole(space) && whole(name),
        None => whole(name),
    }
}

#[derive(Clone, Debug)]
pub struct ArticleSpan {
    pub content: Vec<String>,
    pub metadata: String,
}

/// Everything `[reader]` says.
#[derive(Default)]
pub struct Settings {
    pub edition: Option<Mapping>,
    pub list: Option<ListMapping>,
    pub second: Option<Scan>,
    /// The programs that read instead: for an edition, for the publisher's list, a second time, and
    /// for the publisher's list of digests. The last one checks the files and reads none.
    pub programs: [Option<Vec<String>>; 5],
    pub records: Option<Vec<String>>,
    /// What an article number looks like in this register. Nothing else can be stated absent.
    pub numbers: Vec<String>,
    /// Whether a unit may be a run of elements beside each other.
    pub runs: bool,
}

impl Settings {
    pub fn new(reader: &Value) -> Result<Self, String> {
        let reader = Section {
            name: "reader".into(),
            own: reader,
        };
        let own = reader.section("programs");
        let program = |key| match &own {
            Some(own) => own.texts(key),
            None => Ok(None),
        };
        let programs = [
            program("edition")?,
            program("list")?,
            program("parts")?,
            program("digests")?,
            program("inputs")?,
        ];
        let runs = match reader.text("unit") {
            None => false,
            Some("sibling_elements") => true,
            Some(_) => {
                return Err("'reader.unit' can only be sibling_elements. Leave it out when each unit is one element".into());
            }
        };
        let second = reader.section("second");
        let check_coverage = second
            .as_ref()
            .and_then(|s| s.own.get("check_coverage"))
            .and_then(Value::bool)
            == Some(true);
        if check_coverage
            && (reader.section("edition").is_none()
                || programs[0].is_some()
                || programs[2].is_some()
                || runs)
        {
            return Err("'reader.second.check_coverage' needs a described edition and second reading, with one element per unit".into());
        }
        let span = if let Some(rule) = reader.section("article_span") {
            let content = rule.names("content")?;
            let metadata = rule.need_name("metadata")?;
            if content.is_empty() || content.contains(&metadata) {
                return Err("reader.article_span needs content distinct from its metadata".into());
            }
            if !runs
                || reader.section("edition").is_none()
                || second.is_none()
                || programs[0].is_some()
                || programs[2].is_some()
            {
                return Err("reader.article_span needs unit = \"sibling_elements\" and two described readings".into());
            }
            Some(ArticleSpan { content, metadata })
        } else {
            None
        };
        let edition = reader
            .section("edition")
            .map(|own| Mapping::new(&own, check_coverage, span.clone()));
        let list = reader.section("list").map(|own| ListMapping::new(&own));
        let second = second.map(|own| Scan::new(&own, span));
        Ok(Settings {
            edition: edition.transpose()?,
            list: list.transpose()?,
            second: second.transpose()?,
            programs,
            records: program("records")?,
            numbers: reader.texts("article_looks_like")?.unwrap_or_default(),
            runs,
        })
    }
}

/// Whether `label` looks like `shape`, where `9` stands for digits, `a` for letters or none, and
/// anything else for itself.
pub fn looks_like(label: &str, shape: &str) -> bool {
    let mut rest = label;
    for c in shape.chars() {
        let left = match c {
            '9' => rest.trim_start_matches(|c: char| c.is_ascii_digit()),
            'a' => rest.trim_start_matches(|c: char| c.is_ascii_lowercase()),
            c => rest.strip_prefix(c).unwrap_or(rest),
        };
        if left.len() == rest.len() && c != 'a' {
            return false;
        }
        rest = left;
    }
    rest.is_empty()
}

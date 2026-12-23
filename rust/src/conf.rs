//! `reader.conf`: one `key = value` per line.

use crate::mapping::{ListMapping, Mapping};
use crate::scan::Scan;
use std::collections::BTreeMap;

pub struct Conf {
    lines: BTreeMap<String, String>,
}

impl Conf {
    fn new(text: &str) -> Result<Self, String> {
        let mut lines = BTreeMap::new();
        for (number, line) in (1..).zip(text.lines()) {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .map(|(key, value)| (key.trim(), value.trim()))
                .filter(|(key, value)| !key.is_empty() && !value.is_empty())
                .ok_or(format!("line {number} isn't 'key = value'"))?;
            if value.contains('#') && !key.ends_with(".program") {
                return Err(format!("'{key}': put a comment on a line of its own"));
            }
            if let Some(wrong) = names(key, value).into_iter().find(|name| !is_name(name)) {
                return Err(format!(
                    "'{key}': '{wrong}' isn't a name. Put a space between names, a comma only between the elements \
                     in 'other', and '|' only between the places of a number"
                ));
            }
            if lines.insert(key.into(), value.into()).is_some() {
                return Err(format!("line {number} gives '{key}' again"));
            }
        }
        Ok(Conf { lines })
    }

    pub fn take(&mut self, key: &str) -> Option<String> {
        self.lines.remove(key)
    }

    pub fn need(&mut self, key: &str) -> Result<String, String> {
        self.take(key).ok_or(format!("'{key}' is missing"))
    }

    pub fn words(&mut self, key: &str) -> Vec<String> {
        let line = self.take(key).unwrap_or_default();
        line.split_whitespace().map(str::to_string).collect()
    }
}

/// Everything in a line that has to be the name of an element or attribute.
fn names<'a>(key: &str, value: &'a str) -> Vec<&'a str> {
    let place = |place: &'a str| -> Vec<&'a str> {
        let (above, last) = place.rsplit_once('/').unzip();
        let last = last.unwrap_or(place);
        let above = above.into_iter().flat_map(|above| above.split('/'));
        above
            .chain([last.strip_prefix('@').unwrap_or(last)])
            .collect()
    };
    match key {
        "format" | "edition.program" | "list.program" | "parts.program" => Vec::new(),
        // An article number can be written as 5,1.
        "article.looks_like" if value.contains(", ") || value.contains(" ,") => vec![","],
        "article.looks_like" => Vec::new(),
        // The value after the attribute may hold a comma of its own.
        "repealed" => match value.split_once(' ') {
            Some((_, value)) if value.trim_start().starts_with(',') => vec![","],
            Some((attribute, _)) => place(attribute),
            None => place(value),
        },
        "other" | "list.other" => value.split(',').flat_map(str::split_whitespace).collect(),
        "work" | "edition" | "path" | "list.work" | "list.edition" | "list.from" | "list.until"
        | "list.file" | "list.sha512" => place(value),
        _ if key.ends_with(".number") => value.split('|').map(str::trim).flat_map(place).collect(),
        _ => value.split_whitespace().collect(),
    }
}

/// Whether an element or attribute in a file the core can read could have this name.
fn is_name(name: &str) -> bool {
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

/// Everything `reader.conf` says.
pub struct Settings {
    pub edition: Option<Mapping>,
    pub list: Option<ListMapping>,
    pub second: Option<Scan>,
    /// The programs that read instead: for an edition, for the publisher's list and a second time.
    pub programs: [Option<Vec<String>>; 3],
    /// What an article number looks like in this register. Nothing else can be stated absent.
    pub numbers: Vec<String>,
}

impl Settings {
    pub fn new(text: &str) -> Result<Self, String> {
        let mut conf = Conf::new(text)?;
        let programs = ["edition.program", "list.program", "parts.program"];
        let programs = programs.map(|key| Some(conf.words(key)).filter(|words| !words.is_empty()));
        let alternatives = |line: String| -> Vec<String> {
            line.split('|').map(|one| one.trim().to_string()).collect()
        };
        let numbers = conf.take("article.looks_like").map(alternatives);
        let second = match conf.take("second.article") {
            None => None,
            Some(article) => Some(Scan {
                article,
                article_number: alternatives(conf.need("second.article.number")?),
                paragraph: match conf.take("second.paragraph") {
                    None => None,
                    Some(name) => Some((name, alternatives(conf.need("second.paragraph.number")?))),
                },
                no_law: conf.words("second.no_law"),
                skip: conf.words("second.skip"),
            }),
        };
        let settings = Settings {
            edition: Mapping::new(&mut conf)?,
            list: ListMapping::new(&mut conf)?,
            second,
            programs,
            numbers: numbers.unwrap_or_default(),
        };
        match conf.lines.keys().next() {
            Some(key) => Err(format!(
                "'{key}' isn't a key, or misses the key it belongs to"
            )),
            None => Ok(settings),
        }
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

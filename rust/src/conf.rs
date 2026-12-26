//! `reader.conf`: one `key = value` per line.

use crate::Status;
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
            if key == "repealed" {
                return Err(
                    "'repealed' isn't a key any more. Describe the marks with 'status' and 'second.status', and \
                     change cases.json and outline.json too. The README says how, under \"Move from 'repealed' to 'status'\""
                        .into(),
                );
            }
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

    /// The attribute in `key` and what each of its values means. `None` when there's no such line.
    pub fn marks(&mut self, key: &str) -> Result<Option<Marks>, String> {
        let Some(line) = self.take(key) else {
            return Ok(None);
        };
        let attribute = line.strip_prefix('@').filter(|name| !name.contains('/'));
        let attribute = attribute.ok_or(format!("'{key}' is an attribute, such as '@status'"))?;
        let mut values: Vec<(String, Status)> = Vec::new();
        for status in [Status::Current, Status::NotYetInForce, Status::Repealed] {
            let own = format!("{key}.{}", status.name());
            for value in self.take(&own).iter().flat_map(|line| line.split('|')) {
                let value = value.trim();
                if value.is_empty() || values.iter().any(|(other, _)| other == value) {
                    return Err(format!(
                        "'{own}' has an empty value, or one that's already given"
                    ));
                }
                values.push((value.into(), status));
            }
        }
        if values.is_empty() {
            return Err(format!(
                "'{key}' needs its values: '{key}.current', '{key}.not_yet_in_force' or '{key}.repealed'"
            ));
        }
        let attribute = attribute.into();
        Ok(Some(Marks { attribute, values }))
    }
}

/// An attribute with the publisher's marks, and the words it uses for each status.
#[derive(Debug)]
pub struct Marks {
    pub attribute: String,
    values: Vec<(String, Status)>,
}

impl Marks {
    /// `None` for a word that `reader.conf` doesn't have.
    pub fn status(&self, value: &[u8]) -> Option<Status> {
        let known = self.values.iter().find(|(own, _)| own.as_bytes() == value);
        known.map(|(_, status)| *status)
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
        "format" | "edition.program" | "list.program" | "parts.program" | "digests.program"
        | "inputs.program" => Vec::new(),
        // An article number can be written as 5,1.
        "article.looks_like" if value.contains(", ") || value.contains(" ,") => vec![","],
        "article.looks_like" => Vec::new(),
        // What a publisher writes in its marks can be anything.
        _ if key.contains("status.") || key.starts_with("list.withdrawn.") => Vec::new(),
        "other" | "list.other" => value.split(',').flat_map(str::split_whitespace).collect(),
        "work" | "edition" | "path" | "list.work" | "list.edition" | "list.from" | "list.until"
        | "list.file" | "list.address" | "list.sha512" | "list.withdrawn" | "status"
        | "second.status" => place(value),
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
    /// The programs that read instead: for an edition, for the publisher's list, a second time, and
    /// for the publisher's list of digests. The last one checks the files and reads none.
    pub programs: [Option<Vec<String>>; 5],
    /// What an article number looks like in this register. Nothing else can be stated absent.
    pub numbers: Vec<String>,
    /// Whether a unit may be a run of elements beside each other.
    pub runs: bool,
}

impl Settings {
    pub fn new(text: &str) -> Result<Self, String> {
        let mut conf = Conf::new(text)?;
        let programs = [
            "edition.program",
            "list.program",
            "parts.program",
            "digests.program",
            "inputs.program",
        ];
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
                marks: conf.marks("second.status")?,
                no_law: conf.words("second.no_law"),
                skip: conf.words("second.skip"),
            }),
        };
        let runs = match conf.take("unit").as_deref() {
            None => false,
            Some("sibling_elements") => true,
            Some(_) => {
                return Err("'unit' can only be sibling_elements. Leave it out when each unit is one element".into());
            }
        };
        let settings = Settings {
            edition: Mapping::new(&mut conf)?,
            list: ListMapping::new(&mut conf)?,
            second,
            programs,
            numbers: numbers.unwrap_or_default(),
            runs,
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

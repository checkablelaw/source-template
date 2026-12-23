//! The rules: what the records may say, what a lookup answers and what goes into a package.

use crate::absence::{Evidence, compare, ordered, silent_words, unproven};
use crate::answer::{unit_json, unreadable_json};
use crate::date::{Instant, amsterdam_day, end_of_day, instant, is_day, next_day};
use crate::digest::{sha256, sha512};
use crate::json::{Value, object};
use crate::scan::{Part, elements};
use crate::{Listed, Readers, Reading, Unit, Unreadable};
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// A problem with the Source: its code, and the place.
pub type Finding = (&'static str, String);

const OUR_RECORDS: [&str; 2] = ["inputs/PROVENANCE.md", "inputs/RETRIEVAL.tsv"];
const LAST_DAY: &str = "9999-12-31";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Period {
    from: String,
    until: Option<String>,
}

impl Period {
    fn end(&self) -> &str {
        self.until.as_deref().unwrap_or(LAST_DAY)
    }

    fn holds(&self, day: &str) -> bool {
        self.from.as_str() <= day && day <= self.end()
    }

    fn overlaps(&self, others: &[&Period]) -> bool {
        let all = || others.iter().copied().chain([self]);
        all().map(|period| &*period.from).max() <= all().map(Period::end).min()
    }

    /// What is wrong with it. Days are compared as text, which only works for whole ISO dates.
    fn problem(&self) -> Option<String> {
        for day in [Some(&self.from), self.until.as_ref()]
            .into_iter()
            .flatten()
        {
            if !is_day(day) {
                let day = one_line(day);
                return Some(format!("'{day}' isn't a day written as YYYY-MM-DD"));
            }
        }
        let backwards = !self.overlaps(&[]);
        backwards.then(|| format!("{} to {} ends before it starts", self.from, self.end()))
    }
}

struct Work {
    id: String,
    list: String,
    generated_at: Instant,
    coverage: Period,
    live_from: Option<Instant>,
    /// What the publisher says an edition without an end means, with the source and the day it was
    /// checked.
    open_end: Option<String>,
    editions: Vec<Edition>,
}

impl Work {
    fn made_on(&self) -> String {
        amsterdam_day(self.generated_at)
    }

    /// Whether the only day it covers is the first day of one of its editions.
    fn covers_one_first_day(&self) -> bool {
        let day = &self.coverage.from;
        let starts = |edition: &Edition| !edition.withdrawn && edition.in_force.from == *day;
        self.coverage.end() == day && self.editions.iter().any(starts)
    }

    /// Whether the publisher lists an edition that began earlier, and nothing says if it was still
    /// in force on the one day this covers.
    fn leaves_open(&self, row: &Listed) -> bool {
        let earlier = row.until.is_none() && row.from < self.coverage.from;
        earlier && self.open_end.is_none() && self.covers_one_first_day()
    }

    fn lists(&self, row: &Listed) -> bool {
        self.editions.iter().any(|own| own.label == row.edition)
    }

    /// The first day it covers on which no edition is in force. The Engine stops on such a day.
    fn day_without_edition(&self) -> Option<String> {
        let mut day = self.coverage.from.clone();
        loop {
            let on = self.editions.iter().filter(|e| e.in_force.holds(&day));
            let Some(end) = on.map(|edition| edition.in_force.end()).max() else {
                return Some(day);
            };
            if end >= self.coverage.end() {
                return None;
            }
            day = next_day(end)?;
        }
    }

    /// Whether it covers days after the first of an edition without an end.
    fn passes_first_day(&self, edition: &Edition) -> bool {
        let open = edition.in_force.until.is_none();
        open && self.coverage.end() > edition.in_force.from.as_str()
    }

    /// Why nothing proves that an edition without an end was in force on every day this covers.
    fn open_end_problem(&self, edition: &Edition, listed: &[&Listed]) -> Option<Finding> {
        if !self.passes_first_day(edition) {
            return None;
        }
        let from = &edition.in_force.from;
        let name = one_line(&format!("{} {}", self.id, edition.label));
        let made_on = self.made_on();
        if self.open_end.is_none() {
            let why = "the publisher states no end, so only its first day is proven";
            return Some(("end_not_stated", format!("{name}\t{from}: {why}")));
        }
        if self.coverage.end() > made_on.as_str() {
            let why = "the publisher made its list on that day, so nothing later is proven";
            return Some(("end_not_stated", format!("{name}\t{made_on}: {why}")));
        }
        let replaces = |row: &&&Listed| {
            let own = self.editions.iter().find(|own| own.label == row.edition);
            let apart = own.is_some_and(|own| !own.shown.overlaps(&[&edition.shown]));
            row.work == self.id && row.from > *from && row.from <= made_on && !apart
        };
        let later = listed.iter().find(replaces)?;
        let why = format!("{} began on {}", one_line(&later.edition), later.from);
        Some(("open_end_contradicted", format!("{name}\t{why}")))
    }
}

struct Edition {
    label: String,
    in_force: Period,
    shown: Period,
    registered_at: Instant,
    /// Only when it's held.
    file: Option<File>,
    withdrawn: bool,
    /// The publisher took it out of the list.
    removed: bool,
}

struct File {
    path: String,
    publisher_sha512: Option<String>,
}

/// A place where an absent article could still be.
#[derive(Clone, PartialEq, Eq)]
pub enum Spot {
    /// In the edition's own file.
    Bytes(usize, usize),
    /// The whole of a file that belongs to no edition.
    File(String),
}

pub fn named_spots(spots: &[&Spot]) -> String {
    let (mut named, mut files) = (Vec::new(), Vec::new());
    for spot in spots {
        match spot {
            Spot::Bytes(start, end) if named.is_empty() => {
                named.push(format!("bytes {start} to {end}"));
            }
            Spot::Bytes(start, end) => named.push(format!("{start} to {end}")),
            Spot::File(path) => files.push(format!("the whole file {}", one_line(path))),
        }
    }
    named.extend(files);
    named.join(", ")
}

pub struct Mention {
    pub at: Spot,
    pub sha256: String,
    pub reason: String,
}

/// An article or paragraph that the author states isn't in an edition.
pub struct Absent {
    pub article: String,
    pub paragraph: Option<String>,
    pub mentions: Vec<Mention>,
}

impl Absent {
    pub fn new(article: &str, paragraph: Option<&str>) -> Self {
        Absent {
            article: article.into(),
            paragraph: paragraph.map(str::to_string),
            mentions: Vec::new(),
        }
    }
}

fn breaks_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// A value as the messages show it. It comes from a file or a reader, so a line break in it could
/// pass for a message of the core.
pub fn one_line(value: &str) -> String {
    let mut shown = String::new();
    for c in value.chars() {
        match breaks_line(c) || c == '\\' {
            true => shown.extend(c.escape_default()),
            false => shown.push(c),
        }
    }
    shown
}

/// The same for JSON, which already escapes a backslash and the oldest line breaks.
pub fn json_line(value: &Value) -> String {
    let mut shown = String::new();
    for c in value.line().chars() {
        match breaks_line(c) {
            true => shown.push_str(&format!("\\u{:04x}", c as u32)),
            false => shown.push(c),
        }
    }
    shown
}

pub fn labels_json(absent: &Absent) -> Value {
    object([
        ("article", absent.article.as_str().into()),
        ("paragraph", absent.paragraph.clone().into()),
    ])
}

struct Outline {
    absent: Vec<Absent>,
    lines: Vec<Value>,
}

/// A held file and what was read in it. Each is read once, because a second time could differ from
/// the reading that was checked.
struct Held {
    data: Vec<u8>,
    reading: OnceCell<Result<Result<Reading, Unreadable>, String>>,
    parts: OnceCell<Result<Option<Vec<Part>>, String>>,
}

pub struct Source {
    root: PathBuf,
    readers: Readers,
    /// What an article number looks like in this register.
    shapes: Vec<String>,
    facts: Value,
    works: Vec<Work>,
    outlines: OnceCell<BTreeMap<(String, String), Outline>>,
    loose: OnceCell<Vec<(String, Vec<u8>)>>,
    files: RefCell<HashMap<String, Rc<Held>>>,
}

fn read_file(root: &Path, name: &str) -> Result<Vec<u8>, String> {
    std::fs::read(root.join(name)).map_err(|error| format!("{}: {error}", one_line(name)))
}

fn read_json(root: &Path, name: &str) -> Result<Value, String> {
    Value::parse(&read_file(root, name)?).map_err(|problem| format!("{name}: {problem}"))
}

/// A member that has to be there.
fn need<'a>(value: &'a Value, key: &str, place: &str) -> Result<&'a Value, String> {
    value.get(key).ok_or(format!("{place} lacks '{key}'"))
}

fn need_text(value: &Value, key: &str, place: &str) -> Result<String, String> {
    let text = need(value, key, place)?
        .text()
        .filter(|text| !text.is_empty());
    let text = text.ok_or(format!("{place}: '{key}' isn't a text"))?;
    Ok(text.into())
}

fn need_list<'a>(value: &'a Value, key: &str, place: &str) -> Result<&'a [Value], String> {
    let list = need(value, key, place)?.array();
    list.ok_or(format!("{place}: '{key}' isn't a list"))
}

fn period(value: &Value, key: &str, place: &str) -> Result<Period, String> {
    let stated = need(value, key, place)?;
    let known = |(name, _): &(String, Value)| name == "from" || name == "until";
    let whole = stated
        .object()
        .is_some_and(|members| members.iter().all(known));
    if !whole || stated.get("from").is_none() {
        return Err(format!(
            "{place}: a period has 'from' and may have 'until', not {}",
            json_line(stated)
        ));
    }
    let day = |name| match stated.get(name) {
        None => Ok(None),
        Some(day) => day.text().map(|day| Some(day.to_string())).ok_or(format!(
            "{place}: {} isn't a day written as YYYY-MM-DD",
            json_line(day)
        )),
    };
    let period = Period {
        from: day("from")?.unwrap_or_default(),
        until: day("until")?,
    };
    match period.problem() {
        Some(problem) => Err(format!("{place}: {problem}")),
        None => Ok(period),
    }
}

fn time(value: &Value, key: &str, place: &str) -> Result<Instant, String> {
    let stated = need(value, key, place)?;
    stated.text().and_then(instant).ok_or(format!(
        "{place}: {} isn't a time written as YYYY-MM-DDTHH:MM:SS+HH:MM",
        json_line(stated)
    ))
}

/// A name that becomes part of a path in the package.
fn need_name(value: &Value, key: &str, place: &str) -> Result<String, String> {
    let name = need_text(value, key, place)?;
    match name.contains(['/', '\\', '\0', '\n', '\t']) || name.starts_with('.') {
        true => Err(format!("{place}: '{key}' can't be part of a file name")),
        false => Ok(name),
    }
}

fn load_edition(stated: &Value, work: &str) -> Result<Edition, String> {
    let place = format!("facts.json, {}", one_line(work));
    let label = need_name(stated, "edition", &place)?;
    let name = one_line(&label);
    let held = need(stated, "held", &place)?.bool();
    let held = held.ok_or(format!("{place}: 'held' of {name} isn't true or false"))?;
    let withdrawn = stated.get("withdrawn");
    let removed = match withdrawn {
        None => false,
        Some(withdrawn) => {
            let seen = withdrawn.get("last_seen_generated_at");
            if held || seen.is_none() {
                return Err(format!(
                    "{place}: {name} is withdrawn, so it needs \"held\": false and a last_seen_generated_at in \
                     'withdrawn', which may be null"
                ));
            }
            if seen != Some(&Value::Null) {
                time(withdrawn, "last_seen_generated_at", &place)?;
            }
            withdrawn.get("how").and_then(Value::text) == Some("removed_from_manifest")
        }
    };
    let file = match held {
        false => None,
        true => {
            let file = need(stated, "file", &place)?;
            let path = need_text(file, "path", &place)?;
            let shown = one_line(&path);
            let digest = need(file, "publisher_sha512", &shown)?;
            let lower = |text: &&str| text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            let whole = digest.text().filter(|text| text.len() == 128).filter(lower);
            if whole.is_none() && *digest != Value::Null {
                return Err(format!(
                    "{shown}: publisher_sha512 must be null or 128 lowercase hex digits"
                ));
            }
            let publisher_sha512 = whole.map(str::to_string);
            Some(File {
                path,
                publisher_sha512,
            })
        }
    };
    Ok(Edition {
        label,
        in_force: period(stated, "in_force", &place)?,
        shown: period(stated, "shown", &place)?,
        registered_at: time(stated, "registered_at", &place)?,
        file,
        withdrawn: withdrawn.is_some(),
        removed,
    })
}

fn load_open_end(stated: &Value) -> Option<String> {
    let text = |key| {
        let text = stated.get(key)?.text()?;
        (!text.trim().is_empty()).then_some(text)
    };
    let (statement, source) = (text("statement")?, text("source")?);
    let day = text("checked_on").filter(|day| is_day(day))?;
    (stated.object()?.len() == 3).then(|| format!("{statement} ({source}, checked on {day})"))
}

fn load_work(stated: &Value) -> Result<Work, String> {
    let id = need_name(stated, "work", "facts.json")?;
    let place = format!("facts.json, {}", one_line(&id));
    let manifest = need(stated, "publisher_manifest", &place)?;
    let mut editions: Vec<Edition> = Vec::new();
    for edition in need_list(stated, "editions", &place)? {
        let edition = load_edition(edition, &id)?;
        if editions.iter().any(|other| other.label == edition.label) {
            return Err(format!(
                "facts.json lists {} more than once",
                one_line(&format!("{id} {}", edition.label))
            ));
        }
        editions.push(edition);
    }
    let start = stated.get("register_live_from");
    let basis = stated.get("register_live_from_basis");
    let known = basis.and_then(Value::text);
    let known = known.is_some_and(|b| b == "publisher_stated" || b == "inferred_from_register");
    if (start.is_some() || basis.is_some()) && !(start.is_some() && known) {
        return Err(format!(
            "{place}: register_live_from and register_live_from_basis go together, and the basis is \
             'publisher_stated' or 'inferred_from_register'"
        ));
    }
    Ok(Work {
        list: need_text(manifest, "path", &place)?,
        generated_at: time(manifest, "generated_at", &place)?,
        coverage: period(stated, "coverage", &place)?,
        live_from: match start {
            Some(_) => Some(time(stated, "register_live_from", &place)?),
            None => None,
        },
        open_end: match stated.get("open_end") {
            None => None,
            Some(open_end) => Some(load_open_end(open_end).ok_or(format!(
                "{place}: 'open_end' isn't {{\"statement\": \"...\", \"source\": \"...\", \"checked_on\": \
                 \"YYYY-MM-DD\"}}"
            ))?),
        },
        editions,
        id,
    })
}

fn load_mention(stated: &Value) -> Option<Mention> {
    let text = |key| {
        let text = stated.get(key)?.text()?;
        (!text.trim().is_empty()).then(|| text.to_string())
    };
    let at = match stated.get("at") {
        None => Spot::File(text("file")?),
        Some(at) => {
            let [start, end] = at.array()? else {
                return None;
            };
            let (start, end) = (start.offset()?, end.offset()?);
            (start < end).then_some(Spot::Bytes(start, end))?
        }
    };
    let (sha256, reason) = (text("sha256")?, text("reason")?);
    (stated.object()?.len() == 3).then_some(Mention { at, sha256, reason })
}

fn load_absent(stated: &Value) -> Option<Absent> {
    let mentions = match stated.get("mentions") {
        None => Some(Vec::new()),
        Some(mentions) => mentions.array()?.iter().map(load_mention).collect(),
    };
    let known = 2 + usize::from(stated.get("mentions").is_some());
    let paragraph = match stated.get("paragraph")? {
        Value::Null => None,
        paragraph => Some(
            paragraph
                .text()
                .filter(|text| !text.is_empty())?
                .to_string(),
        ),
    };
    let article = stated
        .get("article")?
        .text()
        .filter(|text| !text.is_empty())?;
    (stated.object()?.len() == known).then_some(Absent {
        article: article.into(),
        paragraph,
        mentions: mentions?,
    })
}

fn load_outline(stated: &Value, place: &str) -> Result<Outline, String> {
    let (absent, lines) = (stated.get("absent"), stated.get("lines"));
    let (Some(absent), Some(lines), Some(2)) = (absent, lines, stated.object().map(<[_]>::len))
    else {
        return Err(format!(
            "{place}: an outline has 'absent' and 'lines', and nothing else"
        ));
    };
    let (Some(absent), Some(lines)) = (absent.array(), lines.array()) else {
        return Err(format!("{place}: 'absent' and 'lines' are lists"));
    };
    let mut every = Vec::new();
    for (number, stated) in (1..).zip(absent) {
        every.push(load_absent(stated).ok_or(format!(
            "{place}: entry {number} in 'absent' isn't {{\"article\": \"7\", \"paragraph\": null}} or \
             {{\"article\": \"7\", \"paragraph\": \"1\"}}, with or without 'mentions': \
             [{{\"at\": [120, 164], \"sha256\": \"...\", \"reason\": \"...\"}}], \
             or \"file\": \"inputs/...\" instead of \"at\""
        ))?);
    }
    Ok(Outline {
        absent: every,
        lines: lines.to_vec(),
    })
}

/// The parts of a path. Whether the publisher's list means this path is whether they end the same:
/// the file's name, with as many folders as the list gives.
fn names(listed: &Option<String>, path: &str) -> bool {
    let parts = |path: &str| -> Vec<String> {
        let root = path.starts_with('/').then(|| "/".to_string());
        let steps = path
            .split('/')
            .filter(|step| !step.is_empty() && *step != ".");
        root.into_iter().chain(steps.map(str::to_string)).collect()
    };
    let listed = parts(listed.as_deref().unwrap_or_default());
    !listed.is_empty() && parts(path).ends_with(&listed)
}

/// Every file below `folder` as a path from the root, links included.
fn files_below(root: &Path, folder: &str, found: &mut BTreeSet<String>) -> Result<(), String> {
    let shown = one_line(folder);
    let wrong = |error: std::io::Error| format!("{shown}: {error}");
    for entry in std::fs::read_dir(root.join(folder)).map_err(wrong)? {
        let entry = entry.map_err(wrong)?;
        let name = entry.file_name().into_string();
        let name = name.map_err(|_| format!("{shown} holds a name that isn't UTF-8"))?;
        let path = format!("{folder}/{name}");
        match entry.file_type().map_err(wrong)?.is_dir() {
            true => files_below(root, &path, found)?,
            false => {
                found.insert(path);
            }
        }
    }
    Ok(())
}

struct Row {
    bytes: String,
    sha256: String,
}

impl Source {
    pub fn load(root: &Path, readers: Readers, shapes: Vec<String>) -> Result<Self, String> {
        let facts = read_json(root, "facts.json")?;
        let mut works: Vec<Work> = Vec::new();
        for work in need_list(&facts, "works", "facts.json")? {
            let work = load_work(work)?;
            if works.iter().any(|other| other.id == work.id) {
                return Err(format!(
                    "facts.json lists {} more than once; put all its editions in one entry",
                    one_line(&work.id)
                ));
            }
            works.push(work);
        }
        Ok(Source {
            root: root.into(),
            readers,
            shapes,
            facts,
            works,
            outlines: OnceCell::new(),
            loose: OnceCell::new(),
            files: RefCell::default(),
        })
    }

    fn held(&self) -> impl Iterator<Item = (&Work, &Edition, &File)> {
        self.works.iter().flat_map(|work| {
            let editions = work.editions.iter();
            editions.filter_map(move |edition| Some((work, edition, edition.file.as_ref()?)))
        })
    }

    fn file(&self, path: &str) -> Result<Rc<Held>, String> {
        if let Some(file) = self.files.borrow().get(path) {
            return Ok(file.clone());
        }
        let file = Rc::new(Held {
            data: read_file(&self.root, path)?,
            reading: OnceCell::new(),
            parts: OnceCell::new(),
        });
        self.files.borrow_mut().insert(path.into(), file.clone());
        Ok(file)
    }

    /// What the reader returns, refused when a value would mean something else to the Engine than
    /// it does here.
    fn reading<'a>(&self, file: &'a Held) -> Result<Result<&'a Reading, &'a Unreadable>, String> {
        let reading = file.reading.get_or_init(|| {
            let reading = (self.readers.edition)(&file.data).map_err(|error| one_line(&error));
            let reading = match reading? {
                Err(refusal) => return Ok(Err(refusal)),
                Ok(reading) => reading,
            };
            let empty = |name: &Option<String>| name.as_deref() == Some("");
            if empty(&reading.work) || empty(&reading.edition) {
                return Err("the reader returned an empty name for a law or edition; return none when the file \
                            states none"
                    .into());
            }
            for unit in &reading.units {
                let named = !unit.article.is_empty() && !unit.path.is_empty() && !empty(&unit.paragraph);
                if !named || unit.start >= unit.end || unit.end > file.data.len() {
                    return Err(format!(
                        "the reader returned a unit that can't be used: {} {} {}",
                        one_line(&unit.path),
                        unit.start,
                        unit.end
                    ));
                }
            }
            Ok(Ok(reading))
        });
        reading.as_ref().map(Result::as_ref).map_err(String::clone)
    }

    /// The parts that the second reading finds, or `None` without one.
    fn parts<'a>(&self, file: &'a Held) -> Result<Option<&'a [Part]>, String> {
        let parts = file.parts.get_or_init(|| {
            let parts = (self.readers.parts)(&file.data).map_err(|error| one_line(&error))?;
            parts
                .map(|parts| ordered(parts, file.data.len()))
                .transpose()
        });
        parts.as_ref().map(Option::as_deref).map_err(String::clone)
    }

    fn list(&self, path: &str) -> Result<Result<Vec<Listed>, Unreadable>, String> {
        (self.readers.list)(&self.file(path)?.data).map_err(|error| one_line(&error))
    }

    fn outlines(&self) -> Result<&BTreeMap<(String, String), Outline>, String> {
        if let Some(outlines) = self.outlines.get() {
            return Ok(outlines);
        }
        let stated = read_json(&self.root, "outline.json")?;
        let shape = "outline.json holds an object per law, with an outline per edition";
        let mut outlines = BTreeMap::new();
        for (work, editions) in stated.object().ok_or(shape)? {
            for (label, outline) in editions.object().ok_or(shape)? {
                let name = one_line(&format!("{work} {label}"));
                let outline = load_outline(outline, &format!("outline.json, {name}"))?;
                outlines.insert((work.clone(), label.clone()), outline);
            }
        }
        Ok(self.outlines.get_or_init(|| outlines))
    }

    /// The recorded files that belong to no edition and aren't a publisher's list.
    fn loose(&self) -> Result<&[(String, Vec<u8>)], String> {
        if let Some(loose) = self.loose.get() {
            return Ok(loose);
        }
        let mut loose = Vec::new();
        for path in self.retrieval()?.into_keys() {
            let list = self.works.iter().any(|work| work.list == path);
            if !list && !self.held().any(|(_, _, file)| file.path == path) {
                let data = self.file(&path)?.data.clone();
                loose.push((path, data));
            }
        }
        Ok(self.loose.get_or_init(|| loose))
    }

    fn outline(&self, work: &Work, edition: &Edition) -> Result<Option<&Outline>, String> {
        let name = (work.id.clone(), edition.label.clone());
        Ok(self.outlines()?.get(&name))
    }

    fn retrieval(&self) -> Result<BTreeMap<String, Row>, String> {
        let name = "inputs/RETRIEVAL.tsv";
        let text = String::from_utf8(read_file(&self.root, name)?);
        let text = text.map_err(|_| format!("{name}: isn't UTF-8"))?;
        let mut lines = text.lines();
        let columns: Vec<&str> = lines.next().unwrap_or_default().split('\t').collect();
        let column = |wanted: &str| {
            let at = columns.iter().position(|column| *column == wanted);
            at.ok_or(format!("{name}: the first line has no column '{wanted}'"))
        };
        let (path, bytes, sha256) = (column("path")?, column("bytes")?, column("sha256")?);
        let mut rows = BTreeMap::new();
        for (number, line) in (2..).zip(lines).filter(|(_, line)| !line.is_empty()) {
            let cells: Vec<&str> = line.split('\t').collect();
            if cells.len() != columns.len() {
                return Err(format!(
                    "{name}: line {number} has another number of columns"
                ));
            }
            let row = Row {
                bytes: cells[bytes].into(),
                sha256: cells[sha256].into(),
            };
            if rows.insert(cells[path].into(), row).is_some() {
                return Err(format!("{name}: line {number} records a file again"));
            }
        }
        Ok(rows)
    }

    /// Every problem with the files in `inputs/`.
    pub fn check_inputs(&self) -> Result<Vec<Finding>, String> {
        let mut findings: Vec<Finding> = Vec::new();
        let recorded = self.retrieval()?;
        let mut present = BTreeSet::new();
        files_below(&self.root, "inputs", &mut present)?;
        for path in &present {
            if !recorded.contains_key(path) && !OUR_RECORDS.contains(&path.as_str()) {
                findings.push(("unlisted_file", one_line(path)));
            }
        }
        for path in recorded.keys().filter(|path| !present.contains(*path)) {
            findings.push(("missing_file", one_line(path)));
        }
        for (path, row) in recorded.iter().filter(|(path, _)| present.contains(*path)) {
            let data = &self.file(path)?.data;
            if data.len().to_string() != row.bytes || sha256(data) != row.sha256 {
                findings.push(("own_digest_mismatch", one_line(path)));
            }
        }
        let lists: BTreeSet<&str> = self.works.iter().map(|work| work.list.as_str()).collect();
        let mut used: BTreeSet<&str> = self.held().map(|(_, _, file)| file.path.as_str()).collect();
        used.extend(&lists);
        for path in used.iter().filter(|path| !recorded.contains_key(**path)) {
            findings.push(("not_in_retrieval_record", one_line(path)));
        }
        for (_, _, file) in self
            .held()
            .filter(|(_, _, file)| present.contains(&file.path))
        {
            let stated = file.publisher_sha512.as_ref();
            if stated.is_some_and(|s| self.file(&file.path).is_ok_and(|f| sha512(&f.data) != *s)) {
                findings.push(("publisher_digest_mismatch", one_line(&file.path)));
            }
        }
        // A reader can stop on a damaged file, and then nothing would name that file. So read
        // nothing until all are intact.
        if !findings.is_empty() {
            return Ok(findings);
        }
        let mut rows: BTreeMap<&str, Vec<Listed>> = BTreeMap::new();
        for &path in &lists {
            match self.list(path)? {
                Ok(list) => {
                    rows.insert(path, list);
                }
                Err(error) => {
                    let (path, error) = (one_line(path), one_line(&error.to_string()));
                    findings.push(("publisher_list_unreadable", format!("{path}\t{error}")))
                }
            }
        }
        for (work, label) in self.outlines()?.keys() {
            if !self
                .held()
                .any(|(w, edition, _)| w.id == *work && edition.label == *label)
            {
                let name = one_line(&format!("{work} {label}"));
                findings.push(("outline_without_held_edition", name));
            }
        }
        if rows.len() != lists.len() {
            return Ok(findings);
        }
        let everything: Vec<&Listed> = rows.values().flatten().collect();
        let in_force = |row: &Listed| Period {
            from: row.from.clone(),
            until: row.until.clone(),
        };
        let mut invalid: Vec<Finding> = Vec::new();
        for row in everything
            .iter()
            .filter(|row| self.works.iter().any(|w| w.id == row.work))
        {
            if let Some(problem) = in_force(row).problem() {
                let name = one_line(&format!("{} {}", row.work, row.edition));
                invalid.push(("publisher_period_invalid", format!("{name}\t{problem}")));
            }
        }
        if !invalid.is_empty() {
            findings.extend(invalid);
            return Ok(findings);
        }
        for work in &self.works {
            let listed: Vec<&Listed> = rows[work.list.as_str()].iter().collect();
            for edition in &work.editions {
                findings.extend(check_edition(
                    work,
                    edition,
                    &listed,
                    &everything,
                    &recorded,
                ));
            }
            for row in listed.iter().filter(|row| row.work == work.id) {
                let covered = in_force(row).overlaps(&[&work.coverage]);
                if !work.lists(row) && covered && !work.leaves_open(row) {
                    let name = one_line(&format!("{} {}", row.work, row.edition));
                    findings.push(("publisher_edition_left_out", name));
                }
            }
            if let Some(day) = work.day_without_edition() {
                let detail = format!("{}\t{day}", one_line(&work.id));
                findings.push(("day_without_edition", detail));
            }
            let open = |edition| work.open_end_problem(edition, &listed);
            findings.extend(work.editions.iter().filter_map(open));
            let made_on = work.made_on();
            let askable = Period {
                from: "1996-01-01".to_string().min(made_on.clone()),
                until: Some(made_on),
            };
            let shown = work.editions.iter().filter(|edition| !edition.withdrawn);
            let shown: Vec<&Edition> = shown.collect();
            for (at, a) in shown.iter().enumerate() {
                for b in &shown[at + 1..] {
                    if a.in_force.overlaps(&[&b.in_force, &work.coverage])
                        && a.shown.overlaps(&[&b.shown, &askable])
                    {
                        let names = one_line(&format!("{} {} {}", work.id, a.label, b.label));
                        findings.push(("editions_shown_on_the_same_days", names));
                    }
                }
            }
        }
        // The same goes for a difference with the publisher's list, which can be why a reading
        // stops.
        if !findings.is_empty() {
            return Ok(findings);
        }
        for (work, edition, file) in self.held() {
            findings.extend(self.check_reading(work, edition, &file.path)?);
        }
        let described = self.readers.described.borrow();
        for name in described.unmet.iter().flatten() {
            let detail = format!(
                "reader.conf\t'{name}' in second.no_law is no element in any file. Take it out, because a loose \
                 word can also be the name of a part with law"
            );
            findings.push(("no_law_name_in_no_file", detail));
        }
        // One plain word can be right in a law without repealed articles. More than that can be a
        // remark, and then every repealed article would pass for valid.
        let plain = |value: &str| {
            value
                .chars()
                .all(|c| c.is_alphanumeric() || "-_".contains(c))
        };
        let value = described.repealed.as_ref().filter(|value| !plain(value));
        let editions = self.repealed()?;
        let nothing = editions.iter().all(|(_, repealed, _)| repealed.is_empty());
        if let Some(value) = value
            && nothing
            && !editions.is_empty()
        {
            let detail = format!(
                "reader.conf\tno article or paragraph has '{}', which 'repealed' takes as the whole value. \
                 Correct it, or leave 'repealed' out until a file has it",
                one_line(value)
            );
            findings.push(("repealed_value_in_no_file", detail));
        }
        Ok(findings)
    }

    /// Each edition whose file gives a repeal status, with the articles and paragraphs that are
    /// repealed and how many there are in all.
    fn repealed(&self) -> Result<Vec<(String, Vec<String>, usize)>, String> {
        let mut editions = Vec::new();
        for (work, edition, file) in self.held() {
            if let Ok(reading) = self.reading(&*self.file(&file.path)?)?
                && reading.units.iter().any(|unit| unit.repealed.is_some())
            {
                let repealed = reading.units.iter().filter(|u| u.repealed == Some(true));
                let repealed = repealed.map(|unit| match &unit.paragraph {
                    Some(paragraph) => format!("{}({paragraph})", unit.article),
                    None => unit.article.clone(),
                });
                let name = format!("{} {}", work.id, edition.label);
                editions.push((name, repealed.collect(), reading.units.len()));
            }
        }
        Ok(editions)
    }

    /// Asks to check each edition for repealed law that its reader takes for valid. One edition says
    /// nothing about the next, because a publisher can change its marks.
    pub fn repeals(&self) -> Result<Vec<String>, String> {
        let editions = self.repealed()?.into_iter();
        let lines = editions.map(|(name, repealed, all)| match repealed.len() {
            0 => format!(
                "nothing is marked as repealed\t{}\tcheck in the file that this is right, because a misspelt \
                 attribute or value gives the same",
                one_line(&name)
            ),
            count => format!(
                "marked as repealed\t{}\t{count} of {all} articles and paragraphs: {}. Check in the file that no \
                 other is repealed, because one with another mark counts as in force",
                one_line(&name),
                one_line(&repealed.join(", "))
            ),
        });
        Ok(lines.collect())
    }

    /// Compares the edition a file names with `facts.json`, and what the reader made of the file
    /// with `outline.json`.
    fn check_reading(
        &self,
        work: &Work,
        edition: &Edition,
        path: &str,
    ) -> Result<Vec<Finding>, String> {
        let file = self.file(path)?;
        let whole = whole_places(path, &file.data);
        let path = one_line(path);
        let stated = self.outline(work, edition)?;
        let Ok(reading) = self.reading(&file)? else {
            let finding = ("outline_for_unreadable_file", path);
            return Ok(stated.map(|_| finding).into_iter().collect());
        };
        let mut findings: Vec<Finding> = Vec::new();
        let differs = |name: &Option<String>, ours: &str| name.as_ref().is_some_and(|n| n != ours);
        if differs(&reading.work, &work.id) || differs(&reading.edition, &edition.label) {
            let name = |name: &Option<String>| one_line(name.as_deref().unwrap_or("not stated"));
            let detail = format!("{path}\t{} {}", name(&reading.work), name(&reading.edition));
            findings.push(("file_names_another_edition", detail));
        }
        // The Engine takes an open status from every register but the BWB, which marks each repeal.
        let register = self.facts.get("register").and_then(Value::text);
        let marks_each = register == Some("BWB") || work.id.starts_with("BWBR");
        let open = reading
            .units
            .iter()
            .filter(|unit| unit.repealed.is_none())
            .count();
        if marks_each && open > 0 {
            findings.push(("repealed_unknown_in_bwb", format!("{path}\t{open} unit(s)")));
        }
        let mut paths = HashSet::new();
        for unit in reading
            .units
            .iter()
            .filter(|unit| !paths.insert(&unit.path))
        {
            let detail = format!("{path}\t{}", one_line(&unit.path));
            findings.push(("path_used_twice", detail));
        }
        for problem in impossible_bounds(&file.data, &reading.units) {
            findings.push(("unit_bounds_impossible", format!("{path}\t{problem}")));
        }
        if let Some(whole) = whole {
            for unit in reading.units.iter().filter(|unit| !whole.holds(unit)) {
                let own = one_line(&unit.path);
                let detail = format!("{path}\t{own} {} {}", unit.start, unit.end);
                findings.push(("unit_is_not_one_element", detail));
            }
        }
        let absent = stated.map_or(&[][..], |stated| &stated.absent);
        if let Some(parts) = self.parts(&file)? {
            for (code, detail) in compare(&file.data, &reading.units, parts, absent) {
                findings.push((code, format!("{path}\t{detail}")));
            }
        }
        let Some(stated) = stated else {
            return Ok(findings);
        };
        let found = outline(&file.data, &reading.units);
        if stated.lines != found {
            let mut rows = vec![path.clone()];
            for (whose, these, others) in [
                ("reader", &found, &stated.lines),
                ("outline", &stated.lines, &found),
            ] {
                let others: HashSet<String> = others.iter().map(Value::line).collect();
                for (number, row) in (1..).zip(these) {
                    if !others.contains(&row.line()) {
                        // A CI log can be public, so anything but a unit's labels and place is
                        // only counted.
                        let place = if is_unit_row(row) {
                            json_line(row)
                        } else {
                            "text".into()
                        };
                        rows.push(format!("only in {whose}, row {number}: {place}"));
                    }
                }
            }
            if rows.len() == 1 {
                rows.push("the same rows, in another order or number".into());
            }
            findings.push(("outline_differs", rows.join("\t")));
        }
        for absent in absent {
            let same = |unit: &Unit| {
                let paragraph = absent.paragraph.is_none() || absent.paragraph == unit.paragraph;
                absent.article == unit.article && paragraph
            };
            if reading.units.iter().any(same) {
                let detail = format!("{path}\t{}", json_line(&labels_json(absent)));
                findings.push(("absent_unit_is_in_file", detail));
            }
        }
        Ok(findings)
    }

    pub fn require_clean_inputs(&self) -> Result<(), String> {
        refuse(self.check_inputs()?)
    }

    fn unproven(
        &self,
        file: &Held,
        stated: &Outline,
        this: usize,
    ) -> Result<Option<String>, String> {
        let Ok(reading) = self.reading(file)? else {
            return Ok(Some("the reader can't read this file".into()));
        };
        let evidence = Evidence {
            data: &file.data,
            units: &reading.units,
            parts: self.parts(file)?,
            shapes: &self.shapes,
            loose: self.loose()?,
        };
        Ok(unproven(&evidence, &stated.absent, this))
    }

    /// The edition the Engine picks, or its outcome when it picks none. The rows of its decision
    /// table, in order.
    fn choose_edition<'a>(
        work: &'a Work,
        as_of: &str,
        as_known_on: Option<&str>,
    ) -> Result<Result<&'a Edition, &'static str>, String> {
        let cut_off = match as_known_on {
            None => work.generated_at,
            Some(day) => end_of_day(day).ok_or(format!(
                "{day} is before 1996-01-01, the first day the Engine can ask about"
            ))?,
        };
        if !work.coverage.holds(as_of) {
            return Ok(Err("outside_coverage"));
        }
        if cut_off > work.generated_at {
            return Ok(Err("outside_knowledge"));
        }
        let shown_on = amsterdam_day(cut_off);
        let editions = || work.editions.iter().filter(|e| e.in_force.holds(as_of));
        if editions().next().is_none() {
            return Err(format!(
                "facts.json lists no edition of {} in force on {as_of}, a day it covers",
                one_line(&work.id)
            ));
        }
        let shown: Vec<&Edition> = editions().filter(|e| e.shown.holds(&shown_on)).collect();
        let edition = match shown[..] {
            [] => return Ok(Err("not_shown")),
            [edition] => edition,
            _ => {
                let names: Vec<&str> = shown.iter().map(|e| e.label.as_str()).collect();
                return Err(format!(
                    "{} editions of {} in force on {as_of} were shown on {shown_on}: {}",
                    names.len(),
                    one_line(&work.id),
                    one_line(&names.join(", "))
                ));
            }
        };
        let live = work.live_from.is_some_and(|live_from| live_from <= cut_off);
        match live && cut_off < edition.registered_at {
            true => Ok(Err("not_confirmed")),
            false => Ok(Ok(edition)),
        }
    }

    /// What the reader finds in the edition in force on one day, as the publisher showed it on
    /// another.
    pub fn lookup(
        &self,
        work: &str,
        article: &str,
        paragraph: Option<&str>,
        as_of: &str,
        as_known_on: Option<&str>,
    ) -> Result<Value, String> {
        let outcome = |outcome: &str| object([("outcome", outcome.into())]);
        let Some(work) = self.works.iter().find(|own| own.id == work) else {
            return Ok(outcome("work_not_in_package"));
        };
        let edition = match Self::choose_edition(work, as_of, as_known_on)? {
            Err(refusal) => return Ok(outcome(refusal)),
            Ok(edition) => edition,
        };
        let in_edition = |name: &str| {
            let mut answer = outcome(name);
            answer.set("edition", edition.label.as_str().into());
            answer
        };
        let Some(held) = &edition.file else {
            return Ok(in_edition("edition_not_held"));
        };
        let file = self.file(&held.path)?;
        let reading = match self.reading(&file)? {
            Ok(reading) => reading,
            Err(error) => {
                let mut answer = in_edition("unsupported_format");
                answer.set("unreadable", unreadable_json(error));
                return Ok(answer);
            }
        };
        let units = |paragraph: Option<&str>| -> Vec<&Unit> {
            let same =
                |unit: &&Unit| unit.article == article && unit.paragraph.as_deref() == paragraph;
            reading.units.iter().filter(same).collect()
        };
        let found = units(paragraph);
        let [unit] = found[..] else {
            if !found.is_empty() {
                let mut answer = in_edition("ambiguous_in_edition");
                let paths: Vec<String> = found.iter().map(|unit| unit.path.clone()).collect();
                answer.set("candidates", paths.into());
                return Ok(answer);
            }
            let Some(stated) = self.outline(work, edition)? else {
                let mut answer = in_edition("not_indexed");
                let lines = Value::Array(outline(&file.data, &reading.units));
                let empty = Value::Array(Vec::new());
                answer.set("outline", object([("absent", empty), ("lines", lines)]));
                return Ok(answer);
            };
            for (this, absent) in stated.absent.iter().enumerate() {
                if absent.article == article
                    && absent.paragraph.as_deref() == paragraph
                    && self.unproven(&file, stated, this)?.is_none()
                {
                    return Ok(in_edition("absent_in_edition"));
                }
            }
            return Ok(in_edition("not_indexed"));
        };
        if units(None).len() > 1 {
            let mut answer = in_edition("ambiguous_in_edition");
            answer.set("candidates", vec![unit.path.clone()].into());
            return Ok(answer);
        }
        let mut answer = in_edition("found");
        let text = String::from_utf8_lossy(&file.data[unit.start..unit.end]);
        answer.set("path", unit.path.as_str().into());
        answer.set("start", unit.start.into());
        answer.set("end", unit.end.into());
        answer.set("repealed", unit.repealed.into());
        // `check_reading` refused the file if one of these disagreed with the reader.
        let mut confirmed = Vec::new();
        if whole_places(&held.path, &file.data).is_some() {
            confirmed.push("bounds of one element or line".to_string());
        }
        if self.parts(&file)?.is_some() {
            confirmed.push(format!("second reading by {}", self.readers.second));
        }
        answer.set("confirmed_by", confirmed.into());
        answer.set("text", text.as_ref().into());
        Ok(answer)
    }

    /// Every answer that differs from `cases.json`, and every case that differs from the frozen
    /// file itself.
    pub fn check_cases(&self) -> Result<Vec<Finding>, String> {
        let cases = read_json(&self.root, "cases.json")?;
        let (mut findings, mut proven) = (Vec::new(), HashSet::new());
        for case in cases.array().ok_or("cases.json isn't a list")? {
            let title = one_line(&need_text(case, "title", "cases.json")?);
            let place = format!("cases.json, {title}");
            for field in ["as_of", "as_known_on"] {
                let day = case.get(field);
                if let Some(day) = day.filter(|day| !day.text().is_some_and(is_day)) {
                    let day = json_line(day);
                    return Err(format!(
                        "{place}: {field} {day} isn't a day written as YYYY-MM-DD"
                    ));
                }
            }
            let text = |key| need_text(case, key, &place);
            let (work, article, as_of) = (text("work")?, text("article")?, text("as_of")?);
            let mut fields = vec!["outcome", "edition"];
            if text("outcome")? == "found" {
                fields.extend(["text", "start", "end", "repealed"]);
                let label = text("edition")?;
                let mut held = self.held();
                let file = held.find(|(w, edition, _)| w.id == work && edition.label == label);
                let name = one_line(&format!("{work} {label}"));
                let (_, _, file) = file.ok_or(format!("{place}: {name} isn't held"))?;
                let offset = |key| {
                    let offset = need(case, key, &place)?.offset();
                    offset.ok_or(format!("{place}: '{key}' isn't a byte offset"))
                };
                let (start, end) = (offset("start")?, offset("end")?);
                // Left out, it would pass for unknown.
                need(case, "repealed", &place)?;
                let bytes = &self.file(&file.path)?.data;
                if bytes.get(start..end) != Some(text("text")?.as_bytes()) {
                    findings.push(("case_differs_from_file", title.clone()));
                }
                proven.insert((work.clone(), label));
            }
            let optional = |key| case.get(key).and_then(Value::text);
            let answer = self.lookup(
                &work,
                &article,
                optional("paragraph"),
                &as_of,
                optional("as_known_on"),
            )?;
            for field in fields {
                let null = Value::Null;
                let own = answer.get(field).unwrap_or(&null);
                let wanted = case.get(field).unwrap_or(&null);
                if own != wanted {
                    let shown = |value: &Value| match value {
                        Value::String(text) => format!("'{}'", one_line(text)),
                        value => json_line(value),
                    };
                    let detail = match field {
                        "text" => "differs".into(),
                        _ => format!("{}, not {}", shown(own), shown(wanted)),
                    };
                    let detail = format!("{title}\t{field}: {detail}");
                    findings.push(("answer_differs_from_case", detail));
                }
            }
        }
        for (work, edition, file) in self.held() {
            let readable = self.reading(&*self.file(&file.path)?)?.is_ok();
            if readable && !proven.contains(&(work.id.clone(), edition.label.clone())) {
                let name = one_line(&format!("{} {}", work.id, edition.label));
                findings.push(("edition_without_found_case", name));
            }
        }
        Ok(findings)
    }

    /// Writes the package the Engine installs: the inputs, an index per edition it can read, and
    /// `source.json`.
    pub fn build_package(&self, out: &Path) -> Result<(), String> {
        self.require_clean_inputs()?;
        let wrong = |error: std::io::Error| format!("{}: {error}", out.display());
        if out.exists() && !(out.is_dir() && out.read_dir().map_err(wrong)?.next().is_none()) {
            return Err(format!("{} is not an empty folder", out.display()));
        }
        for (_, _, file) in self.held() {
            let held = self.file(&file.path)?;
            if self.reading(&held)?.is_ok() && self.parts(&held)?.is_none() {
                return Err(format!(
                    "no_second_reading\t{}\tthe articles and paragraphs have to be found again by another route than \
                     the reader. Until then, nothing can tell whether a start or end is right.",
                    one_line(&file.path)
                ));
            }
        }
        refuse(self.check_cases()?)?;

        // Only bytes that were checked go in, so the files aren't read again.
        let mut package: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for path in self.retrieval()?.into_keys() {
            package.insert(path.clone(), self.file(&path)?.data.clone());
        }
        for path in OUR_RECORDS
            .iter()
            .filter(|path| self.root.join(path).exists())
        {
            package.insert(path.to_string(), read_file(&self.root, path)?);
        }
        let mut manifest = object([("contract", "checkablelaw.source-manifest/0.1".into())]);
        for (key, value) in self.facts.object().unwrap_or_default() {
            manifest.set(key, value.clone());
        }
        let mut works = need_list(&self.facts, "works", "facts.json")?.to_vec();
        for (stated, work) in works.iter_mut().zip(&self.works) {
            let mut editions = need_list(stated, "editions", "facts.json")?.to_vec();
            for (stated, edition) in editions.iter_mut().zip(&work.editions) {
                if let Some(file) = &edition.file {
                    self.pack_edition(work, edition, file, stated, &mut package)?;
                }
            }
            stated.set("editions", Value::Array(editions));
        }
        manifest.set("works", Value::Array(works));
        let files = package.iter().map(|(path, data)| {
            object([
                ("path", path.as_str().into()),
                ("size", data.len().into()),
                ("sha256", sha256(data).into()),
            ])
        });
        manifest.set("files", Value::Array(files.collect()));
        package.insert("source.json".into(), (manifest.page() + "\n").into_bytes());
        for (path, data) in package {
            let path = out.join(path);
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder).map_err(wrong)?;
            }
            std::fs::write(path, data).map_err(wrong)?;
        }
        Ok(())
    }

    fn pack_edition(
        &self,
        work: &Work,
        edition: &Edition,
        file: &File,
        stated: &mut Value,
        package: &mut BTreeMap<String, Vec<u8>>,
    ) -> Result<(), String> {
        let held = self.file(&file.path)?;
        let mut record = need(stated, "file", "facts.json")?.clone();
        record.set("size", held.data.len().into());
        stated.set("file", record);
        let reading = match self.reading(&held)? {
            Ok(reading) => reading,
            Err(error) => {
                stated.set("reading", "unsupported_format".into());
                stated.set("unreadable", unreadable_json(error));
                return Ok(());
            }
        };
        let path = format!("editions/{}/{}.index.json", work.id, edition.label);
        stated.set("reading", "indexed".into());
        stated.set("index", path.as_str().into());
        let mut absent = Vec::new();
        if let Some(outline) = self.outline(work, edition)? {
            for (this, stated) in outline.absent.iter().enumerate() {
                if self.unproven(&held, outline, this)?.is_none() {
                    absent.push(labels_json(stated));
                }
            }
        }
        let name = file.path.rsplit('/').next().unwrap_or_default();
        let index = object([
            ("format", "checkablelaw.source-index/0.1".into()),
            ("work", work.id.as_str().into()),
            ("expression", edition.label.as_str().into()),
            ("file", name.into()),
            // Never complete: nothing here can tell whether the reader missed an annex or a
            // paragraph.
            ("complete", false.into()),
            (
                "units",
                Value::Array(reading.units.iter().map(unit_json).collect()),
            ),
            ("absent", Value::Array(absent)),
            ("texts", Value::Array(Vec::new())),
            ("texts_complete", false.into()),
        ]);
        package.insert(path, (index.page() + "\n").into_bytes());
        Ok(())
    }

    /// What `check-inputs` prints about each file.
    pub fn describe(&self) -> Result<Vec<String>, String> {
        let mut lines = Vec::new();
        for (_, _, file) in self.held() {
            let vouched = match file.publisher_sha512 {
                Some(_) => "own and publisher digest",
                None => "own digest only",
            };
            let held = self.file(&file.path)?;
            let named = match self.reading(&held)? {
                Err(_) => "not read".into(),
                Ok(reading) => {
                    let named = match reading.edition {
                        Some(_) => "names its edition",
                        None => "names no edition",
                    };
                    let labels: HashSet<_> = reading
                        .units
                        .iter()
                        .map(|unit| (&unit.article, &unit.paragraph))
                        .collect();
                    let read = match self.parts(&held)? {
                        None => "read once, so no package".into(),
                        Some(parts) => {
                            let second = one_line(&self.readers.second);
                            let twice = format!("read twice, again by {second}");
                            let skipped = parts.iter().filter(|part| {
                                let article = part.article.as_ref();
                                article.is_some_and(|a| !labels.contains(&(a, &part.paragraph)))
                            });
                            match skipped.count() {
                                0 => twice,
                                count => format!("{twice}, {count} only in the second reading"),
                            }
                        }
                    };
                    let open = reading.units.iter().filter(|unit| unit.repealed.is_none());
                    match open.count() {
                        0 => format!("{named}\t{read}"),
                        count => format!("{named}\t{read}\t{count} with unknown repeal status"),
                    }
                }
            };
            let path = one_line(&file.path);
            lines.push(format!("ok\t{path}\t{vouched}\t{named}"));
        }
        for (path, _) in self.loose()? {
            lines.push(format!(
                "in no edition\t{}\tany article could be in it, so each absence needs a mention of the whole file",
                one_line(path)
            ));
        }
        Ok(lines)
    }

    /// Names the stated absences that don't count, and those that rest on a reason only a person
    /// can judge.
    pub fn absences(&self) -> Result<Vec<String>, String> {
        let mut lines = Vec::new();
        for (work, edition, file) in self.held() {
            let Some(stated) = self.outline(work, edition)? else {
                continue;
            };
            let held = self.file(&file.path)?;
            for (this, absent) in stated.absent.iter().enumerate() {
                let labels = json_line(&labels_json(absent));
                let name = one_line(&format!("{} {}", work.id, edition.label));
                let name = format!("{name}\t{labels}");
                if let Some(why) = self.unproven(&held, stated, this)? {
                    lines.push(format!("absence not proven\t{name}\t{why}"));
                    continue;
                }
                let silent = silent_words(&held.data, self.parts(&held)?.unwrap_or_default());
                if !silent.is_empty() {
                    let places = silent.iter().map(|(s, e)| format!("{s} to {e}"));
                    let places: Vec<String> = places.collect();
                    lines.push(format!(
                        "absence rests on parts without law\t{name}\t{} part(s) with words: bytes {}",
                        silent.len(),
                        places.join(", ")
                    ));
                }
                if !absent.mentions.is_empty() {
                    let spots: Vec<&Spot> = absent.mentions.iter().map(|m| &m.at).collect();
                    lines.push(format!(
                        "absence rests on your reasons\t{name}\tentry {} in 'absent', {}",
                        this + 1,
                        named_spots(&spots)
                    ));
                }
            }
        }
        Ok(lines)
    }

    /// Names the days that rest on what the publisher says about an edition without an end, and the
    /// earlier editions that may still have been in force.
    pub fn days(&self) -> Result<Vec<String>, String> {
        let mut lines = Vec::new();
        for work in &self.works {
            for edition in work.editions.iter().filter(|e| work.passes_first_day(e)) {
                lines.push(format!(
                    "days rest on the publisher's word\t{}\tin force after {}: {}",
                    one_line(&format!("{} {}", work.id, edition.label)),
                    edition.in_force.from,
                    one_line(work.open_end.as_deref().unwrap_or_default())
                ));
            }
            let Ok(list) = self.list(&work.list)? else {
                continue;
            };
            for row in list
                .iter()
                .filter(|row| row.work == work.id && !work.lists(row) && work.leaves_open(row))
            {
                lines.push(format!(
                    "end not known\t{}\tlisted from {} without an end, so it may still have been in force on {}",
                    one_line(&format!("{} {}", work.id, row.edition)),
                    row.from,
                    work.coverage.from
                ));
            }
        }
        Ok(lines)
    }

    pub fn name(&self) -> Result<String, String> {
        let package = need(&self.facts, "package", "facts.json")?;
        let text = |key| need_text(package, key, "facts.json");
        let name = format!("{} {}", text("name")?, text("version")?);
        Ok(one_line(&name))
    }
}

fn refuse(findings: Vec<Finding>) -> Result<(), String> {
    let lines = findings
        .iter()
        .map(|(code, detail)| format!("{code}\t{detail}"));
    let lines: Vec<String> = lines.collect();
    if lines.is_empty() {
        Ok(())
    } else {
        Err(lines.join("\n"))
    }
}

/// Compares an edition's days, file name and digest with one row of the publisher's list, so rows
/// can't mix.
fn check_edition(
    work: &Work,
    edition: &Edition,
    listed: &[&Listed],
    everything: &[&Listed],
    recorded: &BTreeMap<String, Row>,
) -> Vec<Finding> {
    let name = one_line(&format!("{} {}", work.id, edition.label));
    let same = |row: &&&Listed| row.work == work.id && row.edition == edition.label;
    let rows: Vec<&&Listed> = listed.iter().filter(same).collect();
    if edition.removed {
        let finding = ("removed_edition_in_publisher_list", name);
        return rows.first().map(|_| finding).into_iter().collect();
    }
    let row = match rows[..] {
        [row] => row,
        [] => return vec![("edition_not_in_publisher_list", name)],
        _ => return vec![("edition_twice_in_publisher_list", name)],
    };
    let mut findings = Vec::new();
    if edition.in_force.from != row.from || edition.in_force.until != row.until {
        findings.push(("in_force_differs_from_publisher_list", name));
    }
    let Some(file) = &edition.file else {
        return findings;
    };
    let path = one_line(&file.path);
    if !names(&row.file, &file.path) {
        findings.push(("file_differs_from_publisher_list", path));
        return findings;
    }
    let files = recorded
        .keys()
        .filter(|path| names(&row.file, path))
        .count();
    let claims = everything
        .iter()
        .filter(|other| names(&other.file, &file.path));
    let claims: HashSet<_> = claims.map(|other| (&other.work, &other.edition)).collect();
    if row.sha512.is_none() && (files > 1 || claims.len() > 1) {
        findings.push(("file_ambiguous_in_publisher_list", path.clone()));
    }
    if file.publisher_sha512 != row.sha512 {
        let code = match file.publisher_sha512 {
            Some(_) => "publisher_digest_not_in_list",
            None => "publisher_digest_left_out",
        };
        findings.push((code, path));
    }
    findings
}

/// The places a unit can have, known without any reader.
enum Whole {
    Elements(HashSet<(usize, usize)>),
    /// The first and the last byte of each line that isn't empty.
    Lines(HashSet<usize>, HashSet<usize>),
}

impl Whole {
    fn holds(&self, unit: &Unit) -> bool {
        match self {
            Whole::Elements(places) => places.contains(&(unit.start, unit.end)),
            Whole::Lines(starts, ends) => starts.contains(&unit.start) && ends.contains(&unit.end),
        }
    }
}

/// In markup a unit is one element, and in a table whole lines: the package format says so. `None`
/// for any other format, where only a second reading can confirm a start or end.
fn whole_places(path: &str, data: &[u8]) -> Option<Whole> {
    if path.ends_with(".tsv") {
        let (mut starts, mut ends, mut at) = (HashSet::new(), HashSet::new(), 0);
        for line in data.split_inclusive(|b| *b == b'\n') {
            let text = line.strip_suffix(b"\n").unwrap_or(line);
            let text = text.strip_suffix(b"\r").unwrap_or(text);
            if !text.is_empty() {
                starts.insert(at);
                ends.insert(at + text.len());
            }
            at += line.len();
        }
        return Some(Whole::Lines(starts, ends));
    }
    let start = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let markup = start.trim_ascii_start().starts_with(b"<");
    markup
        .then(|| elements(data).map(Whole::Elements))
        .flatten()
}

/// A space or line break at either end, or a unit partly in another. Tabs may mark an empty column
/// of a table.
fn impossible_bounds(data: &[u8], units: &[Unit]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut around: Vec<&Unit> = Vec::new();
    let mut units: Vec<&Unit> = units.iter().collect();
    units.sort_by_key(|unit| (unit.start, usize::MAX - unit.end));
    for unit in units {
        let blank = |at: usize| matches!(data[at], b' ' | b'\r' | b'\n');
        if blank(unit.start) || blank(unit.end - 1) {
            problems.push(format!(
                "{} starts or ends with a space or line break",
                one_line(&unit.path)
            ));
        }
        while around.pop_if(|last| last.end <= unit.start).is_some() {}
        if let Some(last) = around.last().filter(|last| unit.end > last.end) {
            let (own, around) = (one_line(&unit.path), one_line(&last.path));
            problems.push(format!("{own} lies partly in {around}"));
        }
        around.push(unit);
    }
    problems
}

fn is_unit_row(row: &Value) -> bool {
    let Some([_, _, repealed, start, end]) = row.array() else {
        return false;
    };
    let status = matches!(repealed, Value::Bool(_) | Value::Null);
    status && start.offset().is_some() && end.offset().is_some()
}

/// The file's lines, with `[article, paragraph, repealed, start, end]` for each unit. Skipped parts
/// stay text.
fn outline(data: &[u8], units: &[Unit]) -> Vec<Value> {
    let mut sorted: Vec<&Unit> = units.iter().collect();
    sorted.sort_by_key(|unit| (unit.start, unit.paragraph.is_some()));
    let paragraphs: Vec<&&Unit> = sorted
        .iter()
        .filter(|unit| unit.paragraph.is_some())
        .collect();
    let (mut rows, mut at) = (Vec::new(), 0);
    for unit in &sorted {
        rows.extend(text_lines(&data[at..at.max(unit.start)]));
        rows.push(Value::Array(vec![
            unit.article.as_str().into(),
            unit.paragraph.clone().into(),
            unit.repealed.into(),
            unit.start.into(),
            unit.end.into(),
        ]));
        let inside = paragraphs.partition_point(|paragraph| paragraph.start < unit.start);
        let mut inside = paragraphs[inside..]
            .iter()
            .take_while(|p| p.start < unit.end);
        let divided = unit.paragraph.is_none() && inside.any(|p| p.end <= unit.end);
        at = at.max(if divided { unit.start } else { unit.end });
    }
    rows.extend(text_lines(&data[at..]));
    rows
}

fn text_lines(data: &[u8]) -> Vec<Value> {
    let ends = |c: char| matches!(c, '\n'..='\r' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}');
    let text = String::from_utf8_lossy(data);
    let lines = text
        .split(ends)
        .map(str::trim)
        .filter(|line| !line.is_empty());
    lines.map(Value::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(text: &str) -> Instant {
        instant(text).unwrap()
    }

    fn days(from: &str, until: Option<&str>) -> Period {
        Period {
            from: from.into(),
            until: until.map(str::to_string),
        }
    }

    /// A law whose editions are in force from 2030, each shown on its own days.
    fn law(
        generated_at: &str,
        shown: &[Period],
        live_from: Option<&str>,
        registered: &str,
    ) -> Work {
        let editions = (1..).zip(shown).map(|(number, shown)| Edition {
            label: number.to_string(),
            in_force: days("2030-01-01", None),
            shown: days(&shown.from, shown.until.as_deref()),
            registered_at: moment(registered),
            file: None,
            withdrawn: false,
            removed: false,
        });
        Work {
            id: "ANY".into(),
            list: "list.xml".into(),
            generated_at: moment(generated_at),
            coverage: days("2030-01-01", None),
            live_from: live_from.map(moment),
            open_end: None,
            editions: editions.collect(),
        }
    }

    fn choose(work: &Work, as_known_on: Option<&str>) -> String {
        match Source::choose_edition(work, "2030-06-01", as_known_on) {
            Ok(Ok(edition)) => edition.label.clone(),
            Ok(Err(outcome)) => outcome.into(),
            Err(problem) => problem,
        }
    }

    #[test]
    fn the_day_an_edition_was_shown_picks_it_and_two_are_never_chosen_between() {
        let old = "2020-01-01T00:00:00+00:00";
        let generated = "2031-06-01T12:00:00+00:00";
        let replaced = [
            days("2020-01-01", Some("2031-03-31")),
            days("2031-04-01", None),
        ];
        let work = law(generated, &replaced, None, old);
        assert_eq!(choose(&work, Some("2031-03-31")), "1");
        assert_eq!(choose(&work, Some("2031-04-01")), "2");
        assert_eq!(choose(&work, None), "2");
        assert_eq!(choose(&work, Some("2019-12-31")), "not_shown");
        assert_eq!(choose(&work, Some("2031-06-01")), "outside_knowledge");
        assert!(
            choose(&work, Some("1995-12-31")).contains("the first day the Engine can ask about")
        );

        // As in CELLAR, where no consolidation states an end.
        let open = law(
            generated,
            &[days("2020-01-01", None), days("2020-01-01", None)],
            None,
            old,
        );
        let refused = choose(&open, None);
        assert!(
            refused.starts_with("2 editions of ANY in force on 2030-06-01"),
            "{refused}"
        );
        assert!(refused.ends_with("1, 2"), "{refused}");
    }

    #[test]
    fn a_withdrawn_edition_does_not_excuse_leaving_out_an_earlier_one() {
        let old = "2020-01-01T00:00:00+00:00";
        let mut work = law(
            "2031-06-01T12:00:00+00:00",
            &[days("2020-01-01", None)],
            None,
            old,
        );
        work.coverage = days("2030-01-01", Some("2030-01-01"));
        let earlier = Listed {
            work: "ANY".into(),
            edition: "0".into(),
            from: "2025-01-01".into(),
            until: None,
            file: None,
            sha512: None,
        };
        assert!(work.leaves_open(&earlier));
        work.editions[0].withdrawn = true;
        assert!(!work.leaves_open(&earlier));
    }

    #[test]
    fn days_end_on_amsterdam_time_to_the_nanosecond() {
        let old = "2020-01-01T00:00:00+00:00";
        for (day, end) in [
            ("2031-01-15", "2031-01-15T22:59:59.99999999"),
            ("2031-03-30", "2031-03-30T21:59:59.99999999"),
            ("2031-10-26", "2031-10-26T22:59:59.99999999"),
        ] {
            let shown = [days("2020-01-01", None)];
            let at = |digit: &str| law(&format!("{end}{digit}+00:00"), &shown, None, old);
            assert_eq!(choose(&at("9"), Some(day)), "1", "{day}");
            assert_eq!(choose(&at("8"), Some(day)), "outside_knowledge", "{day}");
        }
    }

    #[test]
    fn registration_counts_from_the_moment_the_register_was_live() {
        let [before, cut_off, after] = ["1", "10000001", "1000001"]
            .map(|digits| format!("2031-06-15T10:00:00.{digits}+00:00"));
        for (live_from, registered, outcome) in [
            (&before, &before, "1"),
            (&before, &cut_off, "1"),
            (&before, &after, "not_confirmed"),
            (&cut_off, &after, "not_confirmed"),
            (&after, &after, "1"),
        ] {
            let work = law(
                &cut_off,
                &[days("2020-01-01", None)],
                Some(live_from),
                registered,
            );
            assert_eq!(choose(&work, None), outcome, "{live_from} {registered}");
        }
    }
}

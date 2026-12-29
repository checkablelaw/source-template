//! The rules: what the records may say, what a lookup answers and what goes into a package.

use crate::absence::{
    Evidence, after_raised, compare, incomplete, ordered, other_words, shows_absence, silent_words,
    unproven,
};
use crate::answer::{text_json, unit_json, unreadable_json};
use crate::date::{
    Instant, amsterdam_day, amsterdam_offset, end_of_day, instant, is_day, next_day,
};
use crate::diagnostics::Issue;
use crate::digest::{sha256, sha512};
use crate::inputs::{Bytes, Inputs, not_regular};
use crate::json::{Value, object};
use crate::more::{self, DAYS, states_more};
use crate::scan::{Part, elements};
use crate::zip;
use crate::{Digest, Listed, OtherText, Readers, Reading, Status, Unit, Unreadable};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Display;
use std::path::Path;
use std::rc::Rc;

/// A problem with the Source: its code, and the place.
pub type Finding = (&'static str, String);

pub const OUR_RECORDS: [&str; 2] = ["inputs/PROVENANCE.md", "inputs/retrieval.toml"];
/// The keys of a case about a law, besides `DAYS`.
const CASE: [&str; 12] = [
    "title",
    "work",
    "article",
    "paragraph",
    "as_of",
    "as_known_on",
    "outcome",
    "edition",
    "text",
    "start",
    "end",
    "status",
];
const LAST_DAY: &str = "9999-12-31";
/// Where the Engine's citations of the Dutch register `BWB` start. It fills in the rest with the
/// names of the law and the edition, and makes no address for any other register.
const CITED_BWB: &str = "https://repository.officiele-overheidspublicaties.nl/bwb";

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

pub struct Work {
    id: String,
    list: String,
    /// The list that states the digests, when it's another one than the list of editions.
    digests: Option<String>,
    /// How the address of a file follows from the law and the edition's first day, when the
    /// publisher's list states no address.
    address_pattern: Option<String>,
    /// When the publisher made its list, as it writes the time and as a moment.
    stamp: String,
    generated_at: Instant,
    /// The maker says that the days in `shown` were worked out for Amsterdam.
    shown_converted: bool,
    coverage: Period,
    live_from: Option<Instant>,
    /// What the publisher says an edition without an end means, with the source and the day it was
    /// checked.
    open_end: Option<String>,
    /// An end after the day of the list that the maker of the Source takes as real, and the words
    /// it rests on. Nothing here can check them.
    stated_end: Option<(String, String)>,
    editions: Vec<Edition>,
}

impl Work {
    /// The day the publisher made its list, on the clock it writes the time in. Another clock can
    /// already be a day further, and a list proves nothing about that day.
    fn made_on(&self) -> &str {
        &self.stamp[..10]
    }

    /// The same moment's day in Amsterdam, on which `lookup` and the Engine choose an edition.
    fn chosen_on(&self) -> String {
        amsterdam_day(self.generated_at)
    }

    /// Whether the publisher showed an edition when it made the list. `None` when that depends on
    /// the clock: the file gives days, so nothing tells which of the two answers is right.
    fn shown_then(&self, edition: &Edition) -> Option<bool> {
        // Without its days, the list itself shows it.
        let on = |day: &str| edition.shown.as_ref().is_none_or(|days| days.holds(day));
        let shown = on(self.made_on());
        (shown == on(&self.chosen_on())).then_some(shown)
    }

    /// An edition shown on one of the two days would be chosen, or left out, on the wrong one. Then
    /// a question about the newest edition can get the text of the one before.
    fn clock_problem(&self, edition: &Edition) -> Option<Finding> {
        let asked = edition.in_force.overlaps(&[&self.coverage]);
        if !asked || self.shown_then(edition).is_some() {
            return None;
        }
        let name = one_line(&format!("{} {}", self.id, edition.label));
        let why = format!(
            "the list was made on {} for the publisher and on {} in Amsterdam, where a lookup chooses, and this \
             edition was shown on only one of those days. Write the time with the publisher's own offset, or use a \
             later list",
            self.made_on(),
            self.chosen_on()
        );
        Some(("shown_depends_on_the_clock", format!("{name}\t{why}")))
    }

    /// Whether an edition was replaced or withdrawn on a clock that wasn't the one in Amsterdam when the
    /// list was made. Nothing in the files tells on which of the two clocks the days in `shown` run, and
    /// on the wrong one a question about what was known on a day gets the text that was replaced.
    fn shown_on_another_clock(&self) -> bool {
        let as_written = format!("{}+00:00", &self.stamp[..self.stamp.len() - 6]);
        let ahead = instant(&as_written).map(|(second, _)| second - self.generated_at.0);
        let elsewhere = ahead != Some(amsterdam_offset(self.generated_at.0));
        // An edition with a later last day was still shown when the list was made.
        let last = self.chosen_on().max(self.made_on().to_string());
        let replaced = |edition: &Edition| {
            let until = edition.shown.as_ref().and_then(|days| days.until.as_ref());
            let ended = until.is_some_and(|day| *day <= last);
            (ended || edition.withdrawn) && edition.in_force.overlaps(&[&self.coverage])
        };
        elsewhere && self.editions.iter().any(replaced)
    }

    /// The days a question can take as known.
    fn askable(&self) -> Period {
        let made_on = self.chosen_on();
        Period {
            from: "1996-01-01".to_string().min(made_on.clone()),
            until: Some(made_on),
        }
    }

    /// Whether a question can reach a day on which both were in force and shown.
    fn both_answer(&self, a: &Edition, b: &Edition) -> bool {
        let both = |(a, b): (&Period, &Period)| a.overlaps(&[b, &self.askable()]);
        a.in_force.overlaps(&[&b.in_force, &self.coverage])
            && a.shown.as_ref().zip(b.shown.as_ref()).is_none_or(both)
    }

    /// Whether another edition answers in place of this one without a word about it. The publisher's
    /// list names this one, so nothing shows that the other is still the law.
    fn hidden(&self, edition: &Edition) -> bool {
        let day = self.chosen_on();
        let beside = |other: &Edition| {
            other.file.is_some()
                && other.label != edition.label
                && other
                    .in_force
                    .overlaps(&[&edition.in_force, &self.coverage])
        };
        // An edition whose days aren't known can have been shown first, and is shown still.
        let first = |edition: &Edition| edition.shown.as_ref().map(|days| days.from.clone());
        let last = |edition: &Edition| match &edition.shown {
            Some(days) => days.end().to_string(),
            None => LAST_DAY.to_string(),
        };
        let shown = |other: &Edition| other.shown.as_ref().is_none_or(|days| days.holds(&day));
        let later = |other: &Edition| first(edition).is_some_and(|from| from > day) && shown(other);
        // Nothing orders two editions but these days. One that starts earlier can be published later.
        let older = |other: &Edition| {
            other.in_force.from < edition.in_force.from || first(other) < first(edition)
        };
        let outlived = |other: &Edition| last(edition) < last(other).min(day.clone());
        let gone = |other: &Edition| edition.withdrawn && older(other) && outlived(other);
        self.editions
            .iter()
            .any(|other| beside(other) && (later(other) || gone(other)))
    }

    /// Withdrawn editions beside which another one can answer.
    fn passed_over(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for edition in &self.editions {
            let name = one_line(&format!("{} {}", self.id, edition.label));
            let beside = |other: &&Edition| !other.withdrawn && self.both_answer(edition, other);
            if edition.withdrawn {
                lines.extend(self.editions.iter().filter(beside).map(|other| {
                    format!(
                        "withdrawn edition\t{name}\tit was shown beside {}, so the Engine can answer with that one and names \
                         this one as withdrawn. The publisher's list marks it, but only you say what that mark means and \
                         on which days the edition was shown",
                        one_line(&other.label)
                    )
                }));
            }
        }
        lines
    }

    /// Whether it covers the day of a list with a time in UTC, while that day hadn't begun
    /// everywhere. Such a time doesn't say what day it was for the publisher.
    fn rests_on_utc(&self) -> bool {
        let early = self.stamp.ends_with("00:00") && &self.stamp[11..13] < "12";
        early && self.coverage.end() >= self.made_on()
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
        if self.coverage.end() > made_on {
            let why = "the publisher made its list on that day, so nothing later is proven";
            return Some(("end_not_stated", format!("{name}\t{made_on}: {why}")));
        }
        let replaces = |row: &&&Listed| {
            let own = self.editions.iter().find(|own| own.label == row.edition);
            let shown = own.and_then(|own| own.shown.as_ref().zip(edition.shown.as_ref()));
            let apart = shown.is_some_and(|(own, other)| !own.overlaps(&[other]));
            row.work == self.id && row.from > *from && *row.from <= *made_on && !apart
        };
        let later = listed.iter().find(replaces)?;
        let why = format!("{} began on {}", one_line(&later.edition), later.from);
        Some(("open_end_contradicted", format!("{name}\t{why}")))
    }

    /// The end of an edition, when this covers days that only that end puts in force: after the
    /// list was made and after its first day. Publishers also write a far day for "no end known",
    /// each its own, so a date alone doesn't show which it is. The next edition does, when the
    /// publisher showed it by then. When it doesn't say since when, the list itself shows it.
    fn end_to_prove<'a>(&self, edition: &'a Edition) -> Option<&'a str> {
        let end = edition.in_force.until.as_deref()?;
        let last = end.min(self.coverage.end());
        let proven = last <= self.made_on() || last <= edition.in_force.from.as_str();
        // An edition the publisher no longer showed says nothing about the days after the list.
        let gone = edition.withdrawn || self.shown_then(edition) == Some(false);
        if proven || gone || !edition.in_force.overlaps(&[&self.coverage]) {
            return None;
        }
        let next = next_day(end);
        let follows = |own: &Edition| {
            let shown = self.shown_then(own) == Some(true);
            let known = shown && own.registered_at.is_none_or(|at| at <= self.generated_at);
            Some(&own.in_force.from) == next.as_ref() && known && !own.withdrawn
        };
        (!self.editions.iter().any(follows)).then_some(end)
    }

    fn word_about(&self, end: &str) -> Option<&str> {
        let stated = self.stated_end.as_ref().filter(|(day, _)| day == end);
        stated.map(|(_, word)| word.as_str())
    }

    fn stated_end_problem(&self, edition: &Edition) -> Option<Finding> {
        let end = self.end_to_prove(edition)?;
        if self.word_about(end).is_some() {
            return None;
        }
        let name = one_line(&format!("{} {}", self.id, edition.label));
        let made_on = self.made_on();
        let why = format!(
            "the publisher made its list on that day, and Source.toml has no next edition, shown by then on every \
             clock, that makes {end} a real end. End coverage on that day, use a later list, or see 'Days after the \
             list was made' in the README"
        );
        Some(("end_not_proven", format!("{name}\t{made_on}: {why}")))
    }
}

struct Edition {
    label: String,
    in_force: Period,
    /// When the publisher showed it, and when it registered it. `None` for both when it doesn't say.
    shown: Option<Period>,
    registered_at: Option<Instant>,
    /// Only when it's held.
    file: Option<File>,
    withdrawn: bool,
    /// When the publisher last showed a withdrawn edition as live.
    last_seen: Option<Instant>,
    seen: Vec<Seen>,
}

struct File {
    path: String,
    publisher_sha512: Option<String>,
    rebuilt_zip: Option<String>,
    // Merging the two lists would otherwise lose which one actually stated the digest.
    digest_source: Cell<DigestSource>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DigestSource {
    Editions,
    Separate,
    Both,
}

impl Work {
    fn digest_path(&self, file: &File) -> &str {
        match file.digest_source.get() {
            DigestSource::Editions => &self.list,
            DigestSource::Separate | DigestSource::Both => self.digests.as_deref().unwrap(),
        }
    }
}

/// A file that `Source.toml` says was seen for an edition, with its SHA-256.
struct Seen {
    path: String,
    sha256: String,
    size: Option<usize>,
    verified: bool,
    manifest: Option<String>,
    /// Fetched from the publisher, and not a copy from someone else.
    publisher: bool,
    url: String,
    catalogue_item: Option<Value>,
    derived_address: Option<Value>,
}

/// The address behind a download: as the publisher's list writes it, or derived from what it states.
enum Origin {
    Listed(String),
    Derived(Value),
}

impl Origin {
    fn member(self) -> (&'static str, Value) {
        match self {
            Origin::Listed(address) => ("catalogue_item", address.into()),
            Origin::Derived(address) => ("derived_address", address),
        }
    }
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

fn short_name(unit: &Unit) -> String {
    match &unit.paragraph {
        Some(paragraph) => format!("{}({paragraph})", unit.article),
        None => unit.article.clone(),
    }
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
    data: Bytes,
    reading: OnceCell<Result<Result<Reading, Unreadable>, String>>,
    parts: OnceCell<Result<Option<Vec<Part>>, String>>,
}

pub struct Source {
    inputs: Inputs,
    readers: Readers,
    /// What an article number looks like in this register.
    shapes: Vec<String>,
    facts: Value,
    works: Vec<Work>,
    outlines: OnceCell<BTreeMap<(String, String), Outline>>,
    loose: OnceCell<Vec<(String, Bytes)>>,
    files: RefCell<HashMap<String, Rc<Held>>>,
}

/// A member that has to be there. `place` is only written out for an error, because a name in it can be long.
pub fn need<'a>(
    value: &'a Value,
    key: &str,
    place: &(impl Display + ?Sized),
) -> Result<&'a Value, String> {
    let member = value.get(key);
    member.ok_or_else(|| format!("{place} lacks '{key}'"))
}

pub fn need_text(
    value: &Value,
    key: &str,
    place: &(impl Display + ?Sized),
) -> Result<String, String> {
    let text = need(value, key, place)?
        .text()
        .filter(|text| !text.is_empty());
    let text = text.ok_or_else(|| format!("{place}: '{key}' isn't a text"))?;
    Ok(text.into())
}

pub fn need_list<'a>(
    value: &'a Value,
    key: &str,
    place: &(impl Display + ?Sized),
) -> Result<&'a [Value], String> {
    let list = need(value, key, place)?.array();
    list.ok_or_else(|| format!("{place}: '{key}' isn't a list"))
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

/// In bytes. A disk takes no file with a name of more than 255, and an index adds `.index.json`.
const LONGEST_NAME: usize = 200;

/// A name that becomes part of a path in the package.
pub fn need_name(value: &Value, key: &str, place: &str) -> Result<String, String> {
    let name = need_text(value, key, place)?;
    let refused = |what: &str| {
        Err(format!(
            "{place}: '{key}' can't {what}, because it becomes part of a path in the package. Use a short name \
             of your own. When the publisher's list or file has the long one, only a reader in code can return yours"
        ))
    };
    match name
        .chars()
        .find(|c| ['/', '\\', '\0', '\n', '\t'].contains(c))
    {
        Some(found) => refused(&format!("have '{}' in it", found.escape_debug())),
        None if name.starts_with('.') => refused("start with '.'"),
        None if name.len() > LONGEST_NAME => refused("be longer than 200 bytes"),
        None => Ok(name),
    }
}

/// What `Source.toml` states once for the whole package. The Registry joins jurisdiction and name
/// into its own name, and the Engine refuses a package without the rest.
pub fn check_package(facts: &Value) -> Result<(), String> {
    let place = "Source.toml";
    let country = need_text(facts, "jurisdiction", place)?;
    if country.len() != 2 || !country.bytes().all(|b| b.is_ascii_lowercase()) {
        return Err(format!(
            "{place}: 'jurisdiction' is two lowercase letters, such as nl or eu"
        ));
    }
    let package = need(facts, "package", place)?;
    let name = need_text(package, "name", place)?;
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let word = |word: &str| !word.is_empty() && word.bytes().all(plain);
    if name.len() > 57 || !name.split('-').all(word) {
        return Err(format!(
            "{place}: package.name is lowercase letters, digits and single hyphens, such as example-law, and at \
             most 57 characters"
        ));
    }
    if name.starts_with("source-") || name.starts_with(&format!("{country}-")) {
        return Err(format!(
            "{place}: package.name has no 'source-' or '{country}-' in front. The Registry puts the jurisdiction there"
        ));
    }
    let version = need_text(package, "version", place)?;
    let (numbers, label) = match version.split_once('-') {
        Some((numbers, label)) => (numbers, Some(label)),
        None => (&*version, None),
    };
    let number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let part = |part: &str| {
        !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let whole = numbers.split('.').count() == 3 && numbers.split('.').all(number);
    if version.len() > 40 || !whole || !label.is_none_or(|label| label.split('.').all(part)) {
        return Err(format!(
            "{place}: package.version looks like 0.1.0 or 0.2.0-beta.1, and has at most 40 characters"
        ));
    }
    let register = need_text(facts, "register", place)?;
    if country == "nl" && register != "BWB" && register.eq_ignore_ascii_case("BWB") {
        return Err(format!(
            "{place}: write 'register' as BWB, in capitals. The Engine gives no citation under another spelling"
        ));
    }
    Ok(())
}

/// In bytes of UTF-8. The Engine sends the text in an HTTP header, where each byte can take three, and
/// Node refuses headers of more than 16 KB.
const LONGEST_ATTRIBUTION: usize = 1000;

/// The Engine refuses a package with any other value.
pub fn check_rights(facts: &Value) -> Result<(), String> {
    let stated = |key| facts.get("rights").and_then(|rights| rights.get(key));
    let required = stated("attribution").and_then(Value::text) == Some("required");
    for (key, known) in [
        ("retain", "permitted, forbidden or unknown"),
        ("redistribute", "permitted, forbidden or unknown"),
        ("attribution", "permitted, required, forbidden or unknown"),
    ] {
        let fits = matches!(
            stated(key).and_then(Value::text),
            Some("permitted" | "forbidden" | "unknown")
        );
        if !fits && !(key == "attribution" && required) {
            return Err(format!(
                "Source.toml: rights.{key} is {known}. Put another condition in rights.evidence"
            ));
        }
    }
    if stated("evidence").is_some_and(|evidence| evidence.array().is_none()) {
        return Err("Source.toml: rights.evidence is a list of items".into());
    }
    let named: Vec<&Value> = attributions(facts).collect();
    match named[..] {
        [] if !required => Ok(()),
        [item] if required && evidence_gap(item).is_none() => {
            let text = item.get("attribution").and_then(Value::text);
            let usable = |text: &str| {
                text.contains(char::is_alphanumeric)
                    && text.trim() == text
                    && text.len() <= LONGEST_ATTRIBUTION
                    && !text.contains(breaks_line)
            };
            match text.is_some_and(usable) {
                true => Ok(()),
                false => Err(
                    "Source.toml: rights.evidence has an 'attribution' that isn't one line with a letter or \
                     digit in it, without tabs or other control characters, without spaces around it and with at most \
                     1000 bytes in UTF-8"
                        .into(),
                ),
            }
        }
        _ if !required => Err(
            "Source.toml: rights.evidence has an 'attribution', the text to repeat, so rights.attribution has \
             to be required"
                .into(),
        ),
        _ => Err(
            "Source.toml: rights.attribution is required, so exactly one item in rights.evidence needs an \
             'attribution' with the text to repeat, beside its 'statement', 'source' and 'checked_on'"
                .into(),
        ),
    }
}

/// The items in `rights.evidence` that give the text to repeat.
fn attributions(facts: &Value) -> impl Iterator<Item = &Value> {
    let evidence = facts.get("rights").and_then(|r| r.get("evidence"));
    let items = evidence.and_then(Value::array).unwrap_or_default();
    items
        .iter()
        .filter(|item| item.get("attribution").is_some())
}

pub fn provenance(facts: &Value, inputs: &Inputs) -> Result<Vec<u8>, String> {
    let text = |item: &Value, key: &str| {
        one_line(item.get(key).and_then(Value::text).unwrap_or("unknown"))
    };
    let package = need(facts, "package", "Source.toml")?;
    let rights = need(facts, "rights", "Source.toml")?;
    let mut page = format!(
        "# Provenance: {} {}\n\nRegister: {}\n\n## Rights\n\n",
        text(package, "name"),
        text(package, "version"),
        text(facts, "register")
    );
    for key in ["retain", "redistribute", "attribution"] {
        page.push_str(&format!("- {key}: {}\n", text(rights, key)));
    }
    for item in rights
        .get("evidence")
        .and_then(Value::array)
        .unwrap_or_default()
    {
        page.push_str(&format!(
            "\n{}\n\nSource: {} (checked {})\n",
            text(item, "statement"),
            text(item, "source"),
            text(item, "checked_on")
        ));
        if let Some(credit) = item.get("attribution").and_then(Value::text) {
            page.push_str(&format!("\n## Required attribution\n\n{credit}\n"));
        }
    }
    page.push_str("\n## Files\n");
    for work in facts
        .get("works")
        .and_then(Value::array)
        .unwrap_or_default()
    {
        if let Some(list) = work.get("publisher_manifest") {
            page.push_str(&format!(
                "\nPublisher manifest for {}: {}\n",
                text(work, "work"),
                text(list, "path")
            ));
        }
        for edition in work
            .get("editions")
            .and_then(Value::array)
            .unwrap_or_default()
        {
            if let Some(file) = edition.get("file") {
                page.push_str(&format!(
                    "\nEdition {} of {}: {}\n",
                    text(edition, "edition"),
                    text(work, "work"),
                    text(file, "path")
                ));
            }
        }
    }
    for (path, row) in inputs.recorded()? {
        if OUR_RECORDS.contains(&path.as_str()) {
            return Err(format!("{} cannot list {path}", OUR_RECORDS[1]));
        }
        page.push_str(&format!(
            "\n### {}\n\n- URL: {}\n- Retrieved: {}\n- Bytes: {}\n- SHA-256: {}\n",
            one_line(path),
            one_line(row.url.as_deref().unwrap_or("unknown")),
            one_line(row.retrieved_at.as_deref().unwrap_or("unknown")),
            row.bytes,
            one_line(&row.sha256)
        ));
    }
    if let Some(note) = inputs.get(OUR_RECORDS[0]) {
        page.push('\n');
        page.push_str(std::str::from_utf8(note).map_err(|_| "inputs/PROVENANCE.md isn't UTF-8")?);
    }
    Ok(page.into_bytes())
}

/// `inputs/PROVENANCE.md` goes along with every copy of the files, so it has the text to repeat too.
pub fn check_provenance(facts: &Value, inputs: &Inputs) -> Result<(), String> {
    let text = attributions(facts).find_map(|item| item.get("attribution")?.text());
    let Some(text) = text else { return Ok(()) };
    let page = inputs.get(OUR_RECORDS[0]).unwrap_or_default();
    match page.windows(text.len()).any(|own| own == text.as_bytes()) {
        true => Ok(()),
        false => Err(format!(
            "Source.toml: rights.evidence has an 'attribution' that {} doesn't repeat letter by letter on one line",
            OUR_RECORDS[0]
        )),
    }
}

/// The first member that this item in `rights.evidence` lacks.
fn evidence_gap(item: &Value) -> Option<&'static str> {
    let text = |key| item.get(key).and_then(Value::text).unwrap_or_default();
    ["statement", "source", "checked_on"]
        .into_iter()
        .find(|key| match *key {
            "checked_on" => !is_day(text(key)),
            _ => text(key).trim().is_empty(),
        })
}

/// Whether each item in `rights.evidence` has what a person needs to weigh it.
pub fn evidence_state(facts: &Value) -> &'static str {
    let evidence = facts.get("rights").and_then(|r| r.get("evidence"));
    match evidence.and_then(Value::array).unwrap_or_default() {
        [] => "missing",
        items if items.iter().any(|item| evidence_gap(item).is_some()) => "incomplete",
        _ => "complete",
    }
}

fn load_edition(stated: &Value, work: &str) -> Result<Edition, String> {
    let place = format!("Source.toml, {}", one_line(work));
    let label = need_name(stated, "edition", &place)?;
    let name = one_line(&label);
    let held = need(stated, "held", &place)?.bool();
    let held = held.ok_or(format!("{place}: 'held' of {name} isn't true or false"))?;
    let status = stated.get("publication_status").and_then(Value::text);
    if status.is_none_or(str::is_empty) {
        return Err(format!(
            "{place}: {name} lacks 'publication_status', what the publisher calls it, such as consolidation. \
             Write unknown when it doesn't say"
        ));
    }
    let withdrawn = stated.get("withdrawn");
    let mut last_seen = None;
    if let Some(withdrawn) = withdrawn {
        let seen = withdrawn.get("last_seen_generated_at");
        if held {
            return Err(format!(
                "{place}: {name} is withdrawn, so it needs held = false"
            ));
        }
        if seen != Some(&Value::Null) {
            last_seen = Some(time(withdrawn, "last_seen_generated_at", &place)?);
        }
        let how = withdrawn.get("how").and_then(Value::text);
        let fits = match last_seen {
            Some(_) => "item_deleted",
            None => "deleted_unseen",
        };
        if how != Some(fits) {
            return Err(format!(
                "{place}: 'how' in 'withdrawn' of {name} is item_deleted with a last_seen_generated_at, and \
                     deleted_unseen without one. That an edition is missing from a list never shows that it was withdrawn"
            ));
        }
    }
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
                    "{shown}: publisher_sha512 is 128 lowercase hex digits: leave it out when the publisher gives none"
                ));
            }
            let publisher_sha512 = whole.map(str::to_string);
            let rebuilt_zip = file
                .get("rebuilt_zip")
                .map(|_| need_text(file, "rebuilt_zip", &shown))
                .transpose()?;
            if rebuilt_zip.is_some() && publisher_sha512.is_some() {
                return Err(format!(
                    "{shown}: rebuilt_zip and publisher_sha512 name different digest targets; choose one"
                ));
            }
            Some(File {
                path,
                publisher_sha512,
                rebuilt_zip,
                digest_source: Cell::new(DigestSource::Editions),
            })
        }
    };
    let unknown = |key| Ok::<_, String>(*need(stated, key, &place)? == Value::Null);
    let (shown, registered_at) = match (unknown("shown")?, unknown("registered_at")?) {
        (true, true) if withdrawn.is_some() => {
            return Err(format!(
                "{place}: {name} is withdrawn, so it needs 'shown' and 'registered_at', because the Engine \
                 refuses it without them"
            ));
        }
        (true, true) => (None, None),
        (false, false) => (
            Some(period(stated, "shown", &place)?),
            Some(time(stated, "registered_at", &place)?),
        ),
        _ => {
            return Err(format!(
                "{place}: 'shown' and 'registered_at' of {name} are both stated or both left out, because the Engine \
                 takes no other"
            ));
        }
    };
    if stated.get("in_force").is_none() {
        return Err(format!(
            "{place}: {name} lacks 'in_force', the days it was in force. A text without such days isn't a law here: \
             use profile = \"document\""
        ));
    }
    let mut seen = Vec::new();
    if stated.get("observations").is_some() {
        for observation in need_list(stated, "observations", &place)? {
            let place = format!("{place}: an observation of {name}");
            let file = need(observation, "file", &place)?;
            seen.push(Seen {
                path: need_text(file, "path", &place)?,
                sha256: need_text(file, "sha256", &place)?,
                size: file.get("size").and_then(Value::offset),
                verified: observation.get("verified").and_then(Value::bool) == Some(true),
                manifest: observation
                    .get("manifest")
                    .and_then(Value::text)
                    .map(str::to_owned),
                publisher: observation.get("origin").and_then(Value::text) == Some("publisher"),
                url: need_text(observation, "url", &place)?,
                catalogue_item: observation.get("catalogue_item").cloned(),
                derived_address: observation.get("derived_address").cloned(),
            });
            if observation.get("derived_address").is_some() {
                if observation.get("catalogue_item").is_some() {
                    return Err(format!(
                        "{place} has both catalogue_item and derived_address. The publisher's list states the \
                         address or it doesn't"
                    ));
                }
                if !held {
                    return Err(format!(
                        "{place} has a derived_address, and only a held edition can have one"
                    ));
                }
            }
        }
    }
    Ok(Edition {
        label,
        in_force: period(stated, "in_force", &place)?,
        shown,
        registered_at,
        file,
        withdrawn: withdrawn.is_some(),
        last_seen,
        seen,
    })
}

/// What the publisher says, with its source and the day it was checked, in an object of `members`.
fn load_word(stated: &Value, members: usize) -> Option<String> {
    let text = |key| {
        let text = stated.get(key)?.text()?;
        (!text.trim().is_empty()).then_some(text)
    };
    let (statement, source) = (text("statement")?, text("source")?);
    let day = text("checked_on").filter(|day| is_day(day))?;
    (stated.object()?.len() == members).then(|| format!("{statement} ({source}, checked on {day})"))
}

fn load_stated_end(stated: &Value) -> Option<(String, String)> {
    let day = stated.get("day")?.text().filter(|day| is_day(day))?;
    Some((day.to_string(), load_word(stated, 4)?))
}

/// Only these three places can be filled in, so anyone can work the address out again.
fn load_pattern(pattern: &str) -> Option<String> {
    let places = ["{identifier}", "{date}", "{edition}"];
    // A space, so that what stands around one place never closes up into another.
    let rest = places
        .iter()
        .fold(pattern.to_string(), |rest, place| rest.replace(place, " "));
    let [law, date, edition] = places.map(|place| pattern.contains(place));
    let one_edition = edition || law && date;
    (one_edition && pattern.contains("://") && !rest.contains(['{', '}'])).then(|| pattern.into())
}

fn load_work(stated: &Value) -> Result<Work, String> {
    let id = need_name(stated, "work", "Source.toml")?;
    let place = format!("Source.toml, {}", one_line(&id));
    let manifest = need(stated, "publisher_manifest", &place)?;
    let mut editions: Vec<Edition> = Vec::new();
    let mut labels = HashSet::new();
    for edition in need_list(stated, "editions", &place)? {
        let edition = load_edition(edition, &id)?;
        if !labels.insert(edition.label.clone()) {
            return Err(format!(
                "Source.toml lists {} more than once",
                one_line(&format!("{id} {}", edition.label))
            ));
        }
        editions.push(edition);
    }
    let generated_at = time(manifest, "generated_at", &place)?;
    let stamp = need_text(manifest, "generated_at", &place)?;
    let last = amsterdam_day(generated_at).max(stamp[..10].to_string());
    let shown = |edition: &&Edition| edition.shown.as_ref()?.until.clone();
    if let Some(edition) = editions
        .iter()
        .find(|own| shown(own).is_some_and(|day| day > last))
    {
        return Err(format!(
            "{place}: leave 'until' out of 'shown' of {}. That day comes after the list, so the publisher still showed \
             it, and the Engine would tell readers that the edition was replaced",
            one_line(&edition.label)
        ));
    }
    let basis = manifest.get("generated_at_basis").and_then(Value::text);
    if basis.is_some_and(|basis| basis != "http_date") {
        return Err(format!(
            "{place}: 'generated_at_basis' can only be \"http_date\". Leave it out when the publisher states the time of \
             its list"
        ));
    }
    if basis == Some("http_date") && editions.iter().any(|edition| edition.shown.is_some()) {
        return Err(format!(
            "{place}: generated_at is only the time of an answer (http_date), so it says nothing about when an \
             edition was shown. Leave 'shown' and 'registered_at' out"
        ));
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
        digests: match stated.get("digest_list") {
            None => None,
            Some(list) => Some(need_text(list, "path", &format!("{place}, digest_list"))?),
        },
        address_pattern: match stated.get("address_pattern") {
            None => None,
            Some(pattern) => Some(pattern.text().and_then(load_pattern).ok_or(format!(
                "{place}: 'address_pattern' isn't a full address with {{edition}}, or {{identifier}} and {{date}}, \
                 in it, and nothing else in braces"
            ))?),
        },
        generated_at,
        stamp,
        shown_converted: match manifest.get("shown_in") {
            None => false,
            Some(zone) if zone.text() == Some("Europe/Amsterdam") => true,
            Some(_) => {
                return Err(format!(
                    "{place}: 'shown_in' can only be \"Europe/Amsterdam\", because a lookup counts days there"
                ));
            }
        },
        coverage: period(stated, "coverage", &place)?,
        live_from: match start {
            Some(_) => Some(time(stated, "register_live_from", &place)?),
            None => None,
        },
        open_end: match stated.get("open_end") {
            None => None,
            Some(open_end) => Some(load_word(open_end, 3).ok_or(format!(
                "{place}: 'open_end' needs a statement, a source and checked_on, a day such as 2024-05-01"
            ))?),
        },
        stated_end: match stated.get("stated_end") {
            None => None,
            Some(end) => Some(load_stated_end(end).ok_or(format!(
                "{place}: 'stated_end' needs a day, a statement, a source and checked_on, with days such as 2024-05-01"
            ))?),
        },
        editions,
        id,
    })
}

pub fn load_works(facts: &Value) -> Result<Vec<Work>, String> {
    need_text(facts, "language", "Source.toml")?;
    for other in ["documents", "link_sets", "lists"] {
        if facts.get(other).is_some() {
            return Err(format!(
                "Source.toml: '{other}' belongs to the profiles document and relation, and this is a law"
            ));
        }
    }
    let mut works: Vec<Work> = Vec::new();
    let mut ids = HashSet::new();
    for work in need_list(facts, "works", "Source.toml")? {
        let work = load_work(work)?;
        if !ids.insert(work.id.clone()) {
            return Err(format!(
                "Source.toml lists {} more than once; put all its editions in one entry",
                one_line(&work.id)
            ));
        }
        works.push(work);
    }
    Ok(works)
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
pub fn names(listed: &Option<String>, path: &str) -> bool {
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

/// Whether this value stands in the file, and not only as a piece of a longer number or word.
fn stands_alone(data: &[u8], value: &str) -> bool {
    let text = String::from_utf8_lossy(data);
    let mut places = text.match_indices(value);
    !value.is_empty()
        && places.any(|(at, _)| {
            !text[..at].ends_with(char::is_alphanumeric)
                && !text[at + value.len()..].starts_with(char::is_alphanumeric)
        })
}

/// Whether two addresses are the same but for `http` or `https`.
fn same_address(a: &str, b: &str) -> bool {
    let rest = |address: &str| {
        let web = address.strip_prefix("https://");
        let web = web.or_else(|| address.strip_prefix("http://"));
        web.map(str::to_string)
    };
    a == b || rest(a).is_some_and(|a| rest(b) == Some(a))
}

/// The name that a file has inside the archive that the list means, `None` when the list means no
/// folder this file is in. The list says `DOC_1`, and the file is `inputs/DOC_1/act.xml`.
fn member_of<'a>(listed: &Option<String>, path: &'a str) -> Option<&'a str> {
    let (folder, member) = path.rsplit_once('/')?;
    names(listed, folder).then_some(member)
}

/// Whether the list means this file, or an archive that it came out of.
fn means(listed: &Option<String>, path: &str) -> bool {
    names(listed, path) || member_of(listed, path).is_some()
}

/// The one row of the list that this edition is, or why there is none.
fn own_row<'a>(
    work: &Work,
    edition: &Edition,
    listed: &[&'a Listed],
) -> Result<&'a Listed, &'static str> {
    let same = |row: &&&Listed| row.work == work.id && row.edition == edition.label;
    let rows: Vec<&Listed> = listed.iter().filter(same).copied().collect();
    let [first, others @ ..] = &rows[..] else {
        return Err("edition_not_in_publisher_list");
    };
    let twice = "edition_twice_in_publisher_list";
    // A catalogue can list one edition once for each of its files.
    if others
        .iter()
        .any(|row| (&row.from, &row.until) != (&first.from, &first.until))
    {
        return Err(twice);
    }
    let Some(file) = edition.file.as_ref().filter(|_| !others.is_empty()) else {
        return Ok(first);
    };
    let mut own = rows.iter().filter(|row| means(&row.file, &file.path));
    own.next()
        .filter(|_| own.next().is_none())
        .copied()
        .ok_or(twice)
}

/// Every file below `folder` as a path from the root. Anything but a file or a folder is refused.
pub fn files_below(root: &Path, folder: &str, found: &mut BTreeSet<String>) -> Result<(), String> {
    let shown = one_line(folder);
    let wrong = |error: std::io::Error| format!("{shown}: {error}");
    let own = std::fs::symlink_metadata(root.join(folder)).map_err(wrong)?;
    if !own.is_dir() && !own.is_file() {
        return Err(not_regular(folder));
    }
    for entry in std::fs::read_dir(root.join(folder)).map_err(wrong)? {
        let entry = entry.map_err(wrong)?;
        let name = entry.file_name().into_string();
        let name = name.map_err(|_| format!("{shown} holds a name that isn't UTF-8"))?;
        let path = format!("{folder}/{name}");
        let kind = entry.file_type().map_err(wrong)?;
        if kind.is_dir() {
            files_below(root, &path, found)?;
        } else if kind.is_file() {
            found.insert(path);
        } else {
            return Err(not_regular(&path));
        }
    }
    Ok(())
}

#[derive(Clone)]
pub struct Row {
    bytes: String,
    pub sha256: String,
    pub url: Option<String>,
    pub retrieved_at: Option<String>,
    redirected_from: Option<String>,
}

impl Row {
    pub(crate) fn matches(&self, data: &[u8]) -> bool {
        data.len().to_string() == self.bytes && sha256(data) == self.sha256
    }

    pub(crate) fn restore_item(
        &self,
        path: &str,
        kind: crate::restore::InputKind,
    ) -> Result<(usize, Value), String> {
        use crate::restore::InputKind;
        let (allowed, format) = match kind {
            InputKind::Xml => (path.ends_with(".xml"), "XML"),
            InputKind::RelationXml => (path.ends_with(".xml") || path.ends_with(".WTI"), "XML"),
            InputKind::RelationJson => (path.ends_with(".json"), "JSON"),
        };
        let wrong = || {
            format!(
                "cannot_restore\t{}: expected a plain {format} path, HTTPS address, 1 to 67108864 bytes and SHA-256",
                one_line(path)
            )
        };
        let size = self.bytes.parse::<usize>().map_err(|_| wrong())?;
        // The CLI requires a string in the plan. An archive member has no fetch URL.
        let url = match self.url.as_deref() {
            None if matches!(kind, InputKind::RelationXml) => "",
            Some(url) if url.starts_with("https://") && !url.chars().any(char::is_whitespace) => {
                url
            }
            _ => return Err(wrong()),
        };
        if self.retrieved_at.is_some() && self.download().is_none() {
            return Err(format!(
                "cannot_restore\t{}: invalid retrieved_at",
                one_line(path)
            ));
        }
        if !below_inputs(path)
            || !allowed
            || path.split('/').any(|part| {
                part.starts_with('.')
                    || part.ends_with('.')
                    || !part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            })
            || !(1..=64 * 1024 * 1024).contains(&size)
            || self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(wrong());
        }
        Ok((
            size,
            object([
                ("id", Value::String(path.into())),
                ("url", Value::String(url.into())),
                ("bytes", Value::Number(self.bytes.clone())),
                ("sha256", Value::String(self.sha256.clone())),
            ]),
        ))
    }

    fn address(&self) -> Option<&str> {
        self.url.as_deref().filter(|url| url.contains("://"))
    }

    /// When and where the file was downloaded, when the row says both in full.
    fn download(&self) -> Option<(String, &str)> {
        let url = self.address()?;
        let time = self.retrieved_at.as_deref()?;
        let time = match time.strip_suffix('Z') {
            Some(time) => format!("{time}+00:00"),
            None => time.into(),
        };
        instant(&time).map(|_| (time, url))
    }
}

/// The rows of `inputs/retrieval.toml` by path.
pub fn retrieval(files: &[Value]) -> Result<BTreeMap<String, Row>, String> {
    let name = OUR_RECORDS[1];
    let mut rows = BTreeMap::new();
    for file in files {
        let path = need_text(file, "path", name)?;
        let place = format!("{name}, {}", one_line(&path));
        let text = |key| file.get(key).and_then(Value::text).map(str::to_string);
        let known = |key: &'static str| match text(key) {
            Some(own) if own == "unknown" || own.is_empty() => Err(format!(
                "{place}: leave '{key}' out when nobody recorded it"
            )),
            own => Ok(own),
        };
        let row = Row {
            bytes: need(file, "bytes", &place)?.line(),
            sha256: need_text(file, "sha256", &place)?,
            url: known("url")?,
            retrieved_at: known("retrieved_at")?,
            redirected_from: known("redirected_from")?,
        };
        if rows.insert(path, row).is_some() {
            return Err(format!("{place}: this file is recorded twice"));
        }
    }
    for file in files {
        let text = |key| file.get(key).and_then(Value::text).unwrap_or_default();
        let place = format!("{name}, {}", one_line(text("path")));
        let shown_in = text("official_status_in");
        match text("official_status") {
            "" | "unknown" if shown_in.is_empty() => {}
            "authorised" | "not_authorised" | "derived" => {
                if shown_in == text("path") || !rows.contains_key(shown_in) {
                    return Err(format!(
                        "{place}: official_status_in isn't another recorded file. Without a file that shows the \
                         status, it's unknown"
                    ));
                }
            }
            _ => {
                return Err(format!(
                    "{place}: official_status is authorised, not_authorised or derived, with a file in \
                     official_status_in, or else unknown"
                ));
            }
        }
    }
    Ok(rows)
}

/// Says so of the path itself, because a file that isn't there has the same mistake.
fn below_inputs(path: &str) -> bool {
    let inside = path.strip_prefix("inputs/");
    inside.is_some_and(|rest| rest.split('/').all(|part| !["", ".", ".."].contains(&part)))
}

fn outside_inputs(path: &str) -> Finding {
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !["", "."].contains(part))
        .collect();
    let plain = parts.join("/");
    let advice = match below_inputs(&plain) && !path.starts_with('/') {
        true => format!("write the path as {}", one_line(&plain)),
        false => "every file has to be below inputs/, without '..' in its path: move it there, and correct its path in \
                  Source.toml and inputs/retrieval.toml"
            .into(),
    };
    (
        "file_outside_inputs",
        format!("{}\t{advice}", one_line(path)),
    )
}

/// Every file without a row, every row without a file and every file that changed, with the files
/// that are there.
pub fn frozen_problems(inputs: &Inputs) -> Result<Vec<Finding>, String> {
    let (present, recorded) = (inputs.present(), inputs.recorded()?);
    let mut findings: Vec<Finding> = Vec::new();
    for path in present {
        if !recorded.contains_key(path) && !OUR_RECORDS.contains(&path.as_str()) {
            findings.push(("unlisted_file", one_line(path)));
        }
    }
    for path in recorded.keys().filter(|path| !present.contains(*path)) {
        findings.push(match below_inputs(path) {
            true => ("missing_file", one_line(path)),
            false => outside_inputs(path),
        });
    }
    for (path, row) in recorded.iter().filter(|(path, _)| present.contains(*path)) {
        let data = inputs.bytes(path)?;
        if !row.matches(&data) {
            inputs.diagnostics.record(Issue::OwnDigest(path));
            findings.push(("own_digest_mismatch", one_line(path)));
        }
        // Readers of PDF look for the mark in the first 1,024 bytes.
        let mark = |data: &[u8]| data.windows(5).take(1024).any(|mark| mark == b"%PDF-");
        if path.to_ascii_lowercase().ends_with(".pdf") && !mark(&data) {
            findings.push(("not_a_pdf", one_line(path)));
        }
    }
    Ok(findings)
}

pub fn require_empty(inputs: &Inputs, out: &Path) -> Result<(), String> {
    let wrong = |error: std::io::Error| format!("{}: {error}", out.display());
    if out.exists() && !(out.is_dir() && out.read_dir().map_err(wrong)?.next().is_none()) {
        inputs.diagnostics.record(Issue::Occupied(out));
        return Err(format!("{} is not an empty folder", out.display()));
    }
    Ok(())
}

pub fn add_our_records(
    inputs: &Inputs,
    package: &mut BTreeMap<String, Bytes>,
) -> Result<(), String> {
    for path in OUR_RECORDS
        .iter()
        .filter(|path| inputs.present().contains(**path))
    {
        package.insert(path.to_string(), inputs.bytes(path)?);
    }
    Ok(())
}

/// Writes these files and `source.json`, which lists each with its size and digest. Gives the
/// SHA-256 of `source.json`, the pin that binds all of them.
pub fn write_package(
    out: &Path,
    mut manifest: Value,
    mut package: BTreeMap<String, Bytes>,
) -> Result<String, String> {
    let wrong = |error: std::io::Error| format!("{}: {error}", out.display());
    let files = package.iter().map(|(path, data)| {
        object([
            ("path", path.as_str().into()),
            ("size", data.len().into()),
            ("sha256", sha256(data).into()),
        ])
    });
    manifest.set("files", Value::Array(files.collect()));
    let manifest = (manifest.page() + "\n").into_bytes();
    let pin = format!("sha256:{}", sha256(&manifest));
    package.insert("source.json".into(), Rc::new(manifest));
    for (path, data) in package {
        let path = out.join(path);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(wrong)?;
        }
        std::fs::write(path, &*data).map_err(wrong)?;
    }
    Ok(pin)
}

impl Source {
    pub fn load(settings: &Inputs, readers: Readers, shapes: Vec<String>) -> Result<Self, String> {
        let facts = settings.manifest()?.facts;
        check_package(&facts)?;
        check_rights(&facts)?;
        let works = load_works(&facts)?;
        let inputs = settings.checked(&readers)?;
        check_provenance(&facts, &inputs)?;
        Ok(Source {
            inputs,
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
        held_in(&self.works)
    }

    fn file(&self, path: &str) -> Result<Rc<Held>, String> {
        if let Some(file) = self.files.borrow().get(path) {
            return Ok(file.clone());
        }
        let file = Rc::new(Held {
            data: self.inputs.bytes(path)?,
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
            let reading = self.readers.read_edition(&file.data);
            let reading = reading.map_err(|error| one_line(&error));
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
            states_more(&reading, file.data.len()).map_err(|error| one_line(&error))?;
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
        let stated = self.inputs.outlines()?.unwrap_or(object([]));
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
    fn loose(&self) -> Result<&[(String, Bytes)], String> {
        if let Some(loose) = self.loose.get() {
            return Ok(loose);
        }
        let mut loose = Vec::new();
        for path in self.inputs.recorded()?.keys() {
            let is_list = |work: &Work| work.list == *path || work.digests.as_ref() == Some(path);
            let list = self.works.iter().any(is_list);
            if !list
                && !self.held().any(|(_, _, file)| {
                    file.path == *path || file.rebuilt_zip.as_ref() == Some(path)
                })
            {
                loose.push((path.clone(), self.inputs.bytes(path)?));
            }
        }
        Ok(self.loose.get_or_init(|| loose))
    }

    fn outline(&self, work: &Work, edition: &Edition) -> Result<Option<&Outline>, String> {
        let name = (work.id.clone(), edition.label.clone());
        Ok(self.outlines()?.get(&name))
    }

    /// Every problem with the files in `inputs/`.
    pub fn check_inputs(&self) -> Result<Vec<Finding>, String> {
        let recorded = self.inputs.recorded()?;
        let mut findings = frozen_problems(&self.inputs)?;
        let lists: BTreeSet<&str> = self.works.iter().map(|work| work.list.as_str()).collect();
        let mut used: BTreeSet<&str> = self.held().map(|(_, _, file)| file.path.as_str()).collect();
        used.extend(
            self.held()
                .filter_map(|(_, _, file)| file.rebuilt_zip.as_deref()),
        );
        used.extend(&lists);
        used.extend(self.works.iter().flat_map(|work| work.digests.as_deref()));
        for path in used.iter().filter(|path| !recorded.contains_key(**path)) {
            findings.push(match below_inputs(path) {
                true => ("not_in_retrieval_record", one_line(path)),
                false => outside_inputs(path),
            });
        }
        let every = self.works.iter().flat_map(|work| &work.editions);
        for seen in every.flat_map(|edition| &edition.seen) {
            let path = one_line(&seen.path);
            match recorded.get(&seen.path) {
                None => findings.push(("not_in_retrieval_record", path)),
                Some(row) if row.sha256 != seen.sha256 => {
                    findings.push(("observation_of_other_bytes", path));
                }
                Some(_) => {}
            }
        }
        // Without a `shown`, the Engine only gives a text that it knows one download of.
        for (_, edition, file) in self.held().filter(|(_, held, _)| held.shown.is_none()) {
            let Some(row) = recorded.get(&file.path) else {
                continue;
            };
            let from_publisher: Vec<&Seen> = edition.seen.iter().filter(|s| s.publisher).collect();
            let single = match &from_publisher[..] {
                [] => edition.seen.is_empty() && row.download().is_some(),
                [one] => one.sha256 == row.sha256,
                _ => false,
            };
            if !single {
                let detail = format!(
                    "{}\t'shown' is left out, so the Engine needs the one download from the publisher these bytes came \
                     from. Give its url and its time, such as 2026-12-02T10:00:00Z, in inputs/retrieval.toml, or one \
                     observation in Source.toml",
                    one_line(&file.path)
                );
                findings.push(("no_single_download", detail));
            }
        }
        for (work, edition) in self.works.iter().flat_map(|work| {
            let editions = work.editions.iter();
            editions.map(move |edition| (work, edition))
        }) {
            let held = edition.file.as_ref().map(|file| &file.path);
            for seen in edition.seen.iter().filter(|seen| Some(&seen.path) != held) {
                let detail = format!(
                    "{}\tan observation of {} can only be of the file it holds, because this core reads no other copy \
                     and the Engine needs that reading",
                    one_line(&seen.path),
                    one_line(&format!("{} {}", work.id, edition.label))
                );
                findings.push(("observation_of_another_file", detail));
            }
        }
        for (_, _, file) in self
            .held()
            .filter(|(_, _, file)| self.inputs.present().contains(&file.path))
        {
            let stated = file.publisher_sha512.as_ref();
            if stated.is_some_and(|s| self.file(&file.path).is_ok_and(|f| sha512(&f.data) != *s)) {
                self.inputs
                    .diagnostics
                    .record(Issue::PublisherDigest(&file.path));
                findings.push(("publisher_digest_mismatch", one_line(&file.path)));
            }
        }
        // A reader can stop on a damaged file, and then nothing would name that file. So read
        // nothing until all are intact.
        if !findings.is_empty() {
            return Ok(findings);
        }
        let mut rows: BTreeMap<&str, Vec<Listed>> = BTreeMap::new();
        let mut proofs = BTreeMap::new();
        for &path in &lists {
            match self.list(path)? {
                Ok(list) => {
                    if let Some(mapping) = &self.readers.proof_list {
                        let mut items = Vec::new();
                        let described =
                            mapping.read_with_proofs(&self.file(path)?.data, &mut items);
                        if described.as_ref() != Ok(&list) {
                            findings.push(("publisher_list_differs", one_line(path)));
                            continue;
                        }
                        proofs.insert(path, items);
                    }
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
        let mut undecided: Vec<Finding> = Vec::new();
        for work in &self.works {
            if let Some(path) = &work.digests {
                let listed = rows.get_mut(work.list.as_str()).into_iter().flatten();
                undecided.extend(self.add_digests(work, path, listed)?);
            }
        }
        if !undecided.is_empty() {
            findings.extend(undecided);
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
        let stated = |key| self.facts.get(key).and_then(Value::text);
        let cited = stated("jurisdiction") == Some("nl") && stated("register") == Some("BWB");
        for work in &self.works {
            let listed: Vec<&Listed> = rows[work.list.as_str()].iter().collect();
            for edition in &work.editions {
                findings.extend(check_edition(
                    work,
                    edition,
                    &listed,
                    &everything,
                    recorded,
                    cited,
                ));
                let proof = proofs.get(work.list.as_str()).map(Vec::as_slice);
                findings.extend(self.check_archive(work, edition, &listed, recorded, proof)?);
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
            let stated = |edition| work.stated_end_problem(edition);
            findings.extend(work.editions.iter().filter_map(stated));
            let clock = |edition| work.clock_problem(edition);
            findings.extend(work.editions.iter().filter_map(clock));
            if work.shown_on_another_clock() && !work.shown_converted {
                let detail = format!(
                    "{}\tthe publisher's list has another time zone than Amsterdam, where a lookup counts the days in \
                     'shown'. Work each of them out for Amsterdam, and then write shown_in = \"Europe/Amsterdam\" in \
                     publisher_manifest",
                    one_line(&work.id)
                );
                findings.push(("shown_clock_not_stated", detail));
            }
            for edition in work.editions.iter().filter(|edition| work.hidden(edition)) {
                let name = one_line(&format!("{} {}", work.id, edition.label));
                let day = work.chosen_on();
                let begun = edition.shown.as_ref().is_none_or(|days| days.from <= day);
                let undated = |other: &Edition| {
                    other.label != edition.label
                        && other.file.is_some()
                        && other.shown.is_none()
                        && other.in_force.overlaps(&[&edition.in_force])
                };
                let undated = work.editions.iter().any(undated);
                let way = match edition.withdrawn && begun {
                    true if undated => {
                        "The other one has no 'shown', so nothing tells which was first. Give that one held = false"
                    }
                    true => {
                        "Let its 'shown' run as long as that of the other one, and then the Engine names it as withdrawn"
                    }
                    false => {
                        "End 'coverage' before this edition began, or use a list made when it was shown"
                    }
                };
                let detail = format!(
                    "{name}\ta lookup would give the text of another edition without naming this one. {way}"
                );
                findings.push(("edition_passed_over", detail));
            }
            let shown = work.editions.iter().filter(|edition| !edition.withdrawn);
            let shown: Vec<&Edition> = shown.collect();
            for (at, a) in shown.iter().enumerate() {
                for b in &shown[at + 1..] {
                    if work.both_answer(a, b) {
                        let names = one_line(&format!("{} {} {}", work.id, a.label, b.label));
                        let detail = format!(
                            "{names}\tthe day of the change belongs to the new edition, so 'shown' of the old one \
                             ends the day before"
                        );
                        findings.push(("editions_shown_on_the_same_days", detail));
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
            if edition.shown.is_none() && edition.seen.is_empty() {
                findings.extend(self.origin(work, edition, file, recorded, None)?.err());
            }
            for seen in &edition.seen {
                findings.extend(self.check_observed(work, edition, file, recorded, seen)?);
            }
        }
        for (work, edition, file) in self.held() {
            findings.extend(self.check_reading(work, edition, &file.path)?);
        }
        for name in self.readers.unmet.borrow().iter().flatten() {
            let detail = format!(
                "Source.toml\t'{name}' in reader.second.no_law is no element in any file. Take it out, because a loose \
                 word can also be the name of a part with law"
            );
            findings.push(("no_law_name_in_no_file", detail));
        }
        Ok(findings)
    }

    /// Gives each row of the list of editions the digest that the other list states for its file.
    fn add_digests<'a>(
        &self,
        work: &Work,
        path: &str,
        listed: impl Iterator<Item = &'a mut Listed>,
    ) -> Result<Vec<Finding>, String> {
        let read = (self.readers.digests)(&self.file(path)?.data);
        let stated = match read.map_err(|error| one_line(&error))? {
            Ok(stated) => stated,
            Err(error) => {
                let detail = format!("{}\t{}", one_line(path), one_line(&error.to_string()));
                return Ok(vec![("digest_list_unreadable", detail)]);
            }
        };
        let mut findings = Vec::new();
        for row in listed.filter(|row| row.work == work.id && work.lists(row)) {
            let Some(file) = &row.file else {
                continue;
            };
            let same = |digest: &&Digest| {
                names(&Some(digest.file.clone()), file) || names(&row.file, &digest.file)
            };
            let digests: BTreeSet<&str> = stated
                .iter()
                .filter(same)
                .map(|digest| digest.sha512.as_str())
                .collect();
            let digests = Vec::from_iter(digests);
            let code = match (&digests[..], &row.sha512) {
                ([], _) => continue,
                ([one], own) if own.as_ref().is_none_or(|own| own == one) => {
                    for held in work
                        .editions
                        .iter()
                        .filter(|edition| edition.label == row.edition)
                        .filter_map(|edition| edition.file.as_ref())
                        .filter(|held| means(&row.file, &held.path))
                    {
                        held.digest_source.set(if own.is_some() {
                            DigestSource::Both
                        } else {
                            DigestSource::Separate
                        });
                    }
                    row.sha512 = Some(one.to_string());
                    continue;
                }
                ([_], _) => "digests_differ_between_lists",
                _ => "file_ambiguous_in_digest_list",
            };
            findings.push((code, format!("{}\t{}", one_line(path), one_line(file))));
        }
        Ok(findings)
    }

    /// The recorded archives that a row of the list means, by their path or address.
    fn archives(
        &self,
        row: &Listed,
        recorded: &BTreeMap<String, Row>,
    ) -> Result<Vec<(String, Rc<Held>)>, String> {
        let mut archives = Vec::new();
        for (path, own) in recorded {
            let address = own.url.as_deref().unwrap_or_default();
            if names(&row.file, path) || names(&row.file, address) {
                let held = self.file(path)?;
                if zip::is_zip(&held.data) {
                    archives.push((path.clone(), held));
                }
            }
        }
        Ok(archives)
    }

    /// Whether this row is the only one its edition can mean in a pattern: the only one of its law,
    /// and of any law when the address doesn't name the law.
    fn is_only_row(
        &self,
        work: &Work,
        row: &Listed,
        listed: &[&Listed],
        pattern: &str,
    ) -> Result<bool, String> {
        let names_law = pattern.contains("{identifier}");
        let same =
            |other: &Listed| other.edition == row.edition && (!names_law || other.work == row.work);
        if listed.iter().filter(|other| same(other)).count() != 1 {
            return Ok(false);
        }
        let others: BTreeSet<&str> = self.works.iter().map(|own| own.list.as_str()).collect();
        for path in others.into_iter().filter(|path| *path != work.list) {
            let rows = self.list(path)?;
            // Two lists can both have this law, and then they state the same row.
            if rows
                .iter()
                .flatten()
                .any(|other| same(other) && other.work != row.work)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The address that a held file, or the archive it came out of, was fetched for, or why nobody
    /// can say. An observation in `Source.toml` can state another `url` for a loose file.
    fn origin(
        &self,
        work: &Work,
        edition: &Edition,
        file: &File,
        recorded: &BTreeMap<String, Row>,
        seen: Option<&Seen>,
    ) -> Result<Result<Origin, Finding>, String> {
        let path = one_line(&file.path);
        let refuse = |code, why: &str| Ok(Err((code, format!("{path}\t{why}"))));
        let list = self.list(&work.list)?;
        let listed: Vec<&Listed> = list.iter().flatten().collect();
        let Ok(row) = own_row(work, edition, &listed) else {
            return refuse(
                "no_catalogue_item",
                "the publisher's list has no row for this edition to take the address from",
            );
        };
        let own = &recorded[&file.path];
        let by_hand = seen.map(|seen| seen.url.as_str());
        let loose = Some((own, by_hand.or(own.address())));
        let item = match member_of(&row.file, &file.path) {
            None => loose,
            Some(_) => match &self.archives(row, recorded)?[..] {
                [(archive, _)] => Some((&recorded[archive], recorded[archive].address())),
                [] if names(&row.file, own.url.as_deref().unwrap_or_default()) => loose,
                _ => None,
            },
        };
        let Some((item, Some(url))) = item else {
            return refuse(
                "no_catalogue_item",
                "'shown' is left out, so the Engine needs the address of the archive this file came out of. Keep the \
                 archive in inputs/, with its url in retrieval.toml",
            );
        };
        let address = row.address.as_deref().filter(|a| a.contains("://"));
        match (&work.address_pattern, address) {
            (None, None) => refuse(
                "no_catalogue_item",
                "the reader of the publisher's list gives no full address for this edition. When the list states \
                 none, give address_pattern in Source.toml, so the address is marked as derived",
            ),
            (Some(_), Some(_)) => refuse(
                "address_listed_and_derived",
                "the publisher's list states the address, so leave address_pattern out of Source.toml",
            ),
            (Some(pattern), None) => {
                let numbered = pattern.contains("{edition}");
                if numbered && !self.is_only_row(work, row, &listed, pattern)? {
                    let why = format!(
                        "the publisher's lists have {} in more than one row, so address_pattern doesn't say which \
                         one the address is for",
                        one_line(&row.edition)
                    );
                    return refuse("derived_edition_ambiguous", &why);
                }
                if numbered && !stands_alone(&self.file(&work.list)?.data, &row.edition) {
                    let why = format!(
                        "the reader gives the edition {}, and it isn't in {}. An address can only be worked out from \
                         a number the publisher states",
                        one_line(&row.edition),
                        one_line(&work.list)
                    );
                    return refuse("derived_edition_not_in_list", &why);
                }
                let address = pattern
                    .replace("{date}", &row.from)
                    .replace("{identifier}", &work.id)
                    .replace("{edition}", &row.edition);
                if address != url {
                    let why = format!(
                        "address_pattern gives {}, and the download came from {}",
                        one_line(&address),
                        one_line(url)
                    );
                    return refuse("derived_address_differs", &why);
                }
                let mut derived = object([
                    ("address", address.into()),
                    ("pattern", pattern.as_str().into()),
                    ("identifier", work.id.as_str().into()),
                    ("date", row.from.as_str().into()),
                ]);
                if numbered {
                    derived.set("edition", row.edition.as_str().into());
                }
                derived.set("listed_in", work.list.as_str().into());
                Ok(Ok(Origin::Derived(derived)))
            }
            (None, Some(address)) => {
                let bytes = self.file(&work.list)?;
                let text = String::from_utf8_lossy(&bytes.data);
                // XML writes `&` as `&amp;`, and JSON can write `/` as `\/`.
                let written = [
                    address.to_string(),
                    address.replace('&', "&amp;"),
                    address.replace('/', "\\/"),
                ];
                if !written.iter().any(|written| text.contains(written)) {
                    let why = format!(
                        "the reader gives the address {}, and it isn't in {}. When you worked it out yourself, use \
                         address_pattern in Source.toml",
                        one_line(address),
                        one_line(&work.list)
                    );
                    return refuse("catalogue_item_not_in_list", &why);
                }
                let redirected = item
                    .redirected_from
                    .as_deref()
                    .filter(|_| item.address() == Some(url))
                    .is_some_and(|from| same_address(address, from));
                if !same_address(address, url) && !redirected {
                    let why = format!(
                        "the publisher's list gives {}, and the download came from {}. When the first address \
                         redirects to the second, record it as redirected_from in retrieval.toml",
                        one_line(address),
                        one_line(url)
                    );
                    return refuse("catalogue_item_of_another_download", &why);
                }
                Ok(Ok(Origin::Listed(address.into())))
            }
        }
    }

    /// Check the evidence even when the publisher already states when it showed the edition.
    fn check_observed(
        &self,
        work: &Work,
        edition: &Edition,
        file: &File,
        recorded: &BTreeMap<String, Row>,
        seen: &Seen,
    ) -> Result<Option<Finding>, String> {
        if seen.verified {
            let list = work.digest_path(file);
            let also_in_editions = file.digest_source.get() == DigestSource::Both
                && seen.manifest.as_ref() == Some(&work.list);
            let why = if file.publisher_sha512.is_none() {
                Some("the publisher gives no SHA-512 for this file".to_owned())
            } else if seen.manifest.as_deref() != Some(list) && !also_in_editions {
                Some(format!(
                    "set manifest to the list that states this file's SHA-512: {}",
                    one_line(list)
                ))
            } else if seen
                .size
                .is_some_and(|size| size.to_string() != recorded[&file.path].bytes)
            {
                Some("the observed size differs from the file".to_owned())
            } else {
                None
            };
            if let Some(why) = why {
                return Ok(Some((
                    "unverified_observation",
                    format!("{}\t{why}", one_line(&file.path)),
                )));
            }
        }
        let needed = edition.shown.is_none() && seen.publisher;
        if !needed && seen.derived_address.is_none() {
            return Ok(None);
        }
        let path = one_line(&file.path);
        let item = seen.catalogue_item.as_ref();
        if item.and_then(Value::text).is_none_or(str::is_empty) && seen.derived_address.is_none() {
            let why = "the observation in Source.toml has no catalogue_item. Give the address as the publisher's list \
                       writes it";
            return Ok(Some(("no_catalogue_item", format!("{path}\t{why}"))));
        }
        let (name, value) = match self.origin(work, edition, file, recorded, Some(seen))? {
            Ok(origin) => origin.member(),
            Err(finding) => return Ok(Some(finding)),
        };
        let own = match name {
            "catalogue_item" => item,
            _ => seen.derived_address.as_ref(),
        };
        Ok((own != Some(&value)).then(|| {
            let detail = format!(
                "{path}\tthe observation in Source.toml has to say \"{name}\": {}",
                one_line(&value.line())
            );
            ("observation_with_another_address", detail)
        }))
    }

    /// Check the size against the same row as the digest. A rebuilt ZIP isn't a download.
    fn check_archive(
        &self,
        work: &Work,
        edition: &Edition,
        listed: &[&Listed],
        recorded: &BTreeMap<String, Row>,
        proofs: Option<&[crate::mapping::FileProof]>,
    ) -> Result<Option<Finding>, String> {
        let (Some(file), Ok(row)) = (&edition.file, own_row(work, edition, listed)) else {
            return Ok(None);
        };
        let proof = proofs.and_then(|items| {
            listed
                .iter()
                .zip(items)
                .find(|(item, _)| **item == row)
                .map(|(_, proof)| proof)
        });
        let path = file.rebuilt_zip.as_ref().unwrap_or(&file.path);
        let entry = &recorded[path];
        if proof.is_some_and(|p| p.size.as_ref() != Some(&entry.bytes)) {
            return Ok(Some(("publisher_size_mismatch", one_line(path))));
        }
        if let Some(archive) = &file.rebuilt_zip {
            let problem = |code| Ok(Some((code, one_line(archive))));
            if entry.url.is_some()
                || entry.retrieved_at.is_some()
                || entry.redirected_from.is_some()
            {
                return problem("rebuilt_zip_not_downloaded");
            }
            let Some((members, (digest, name))) = proof
                .and_then(|p| p.members.as_ref())
                .zip(row.sha512.as_ref().zip(row.file.as_ref()))
            else {
                return problem("rebuilt_zip_missing_evidence");
            };
            if work.digests.is_some() || !names(&row.file, &file.path) {
                return problem("rebuilt_zip_missing_evidence");
            }
            let data = self.file(archive)?;
            if sha512(&data.data) != *digest {
                self.inputs
                    .diagnostics
                    .record(Issue::PublisherDigest(archive));
                return problem("publisher_digest_mismatch");
            }
            if zip::rebuilt(&data.data, members, name, &self.file(&file.path)?.data).is_none() {
                return problem("rebuilt_zip_contents_differ");
            }
            return Ok(None);
        }
        let Some(member) = member_of(&row.file, &file.path) else {
            return Ok(None);
        };
        let path = one_line(&file.path);
        let archives = self.archives(row, recorded)?;
        let [(archive, held)] = &archives[..] else {
            // Without the archive its digest can't be checked, and it would pass unseen.
            let code = match (archives.len(), &row.sha512) {
                (0, None) => return Ok(None),
                (0, Some(_)) => "archive_with_a_digest_not_found",
                _ => "archive_twice_in_inputs",
            };
            return Ok(Some((code, path)));
        };
        if row
            .sha512
            .as_ref()
            .is_some_and(|stated| sha512(&held.data) != *stated)
        {
            self.inputs
                .diagnostics
                .record(Issue::PublisherDigest(archive));
            return Ok(Some(("publisher_digest_mismatch", one_line(archive))));
        }
        let code = match zip::holds(&held.data, member, &self.file(&file.path)?.data) {
            Some(true) => return Ok(None),
            Some(false) => "file_not_in_its_archive",
            None => "archive_unreadable",
        };
        Ok(Some((code, format!("{path}\t{}", one_line(archive)))))
    }

    /// Names each file that the list only knows as part of an archive, and what shows that it was.
    pub fn archive_lines(&self) -> Result<Vec<String>, String> {
        let recorded = self.inputs.recorded()?;
        let mut lines = Vec::new();
        for (work, edition, file) in self.held() {
            let Ok(list) = self.list(&work.list)? else {
                continue;
            };
            let listed: Vec<&Listed> = list.iter().collect();
            let Ok(row) = own_row(work, edition, &listed) else {
                continue;
            };
            if member_of(&row.file, &file.path).is_none() {
                continue;
            }
            let path = one_line(&file.path);
            lines.push(match &self.archives(row, recorded)?[..] {
                [(archive, _), ..] => {
                    format!("same bytes in its archive\t{path}\t{}", one_line(archive))
                }
                [] => self.inputs.diagnostics.warning("archive_not_found", Some(&file.path), format!(
                    "archive not found\t{path}\tthe list names {}, and no file has that path or url in retrieval.toml, so nothing shows that this file came out of it",
                    one_line(row.file.as_deref().unwrap_or_default())
                )),
            });
        }
        Ok(lines)
    }

    /// Asks for the ground under `rights` when `Source.toml` doesn't give it. Only a person can weigh
    /// that ground, so this never stops a command.
    pub fn rights(&self) -> Vec<String> {
        let evidence = self.facts.get("rights").and_then(|r| r.get("evidence"));
        let items = evidence.and_then(Value::array).unwrap_or_default();
        let mut lacking = (1..)
            .zip(items)
            .filter_map(|(at, item)| Some((at, evidence_gap(item)?)));
        let message = if let Some((at, key)) = lacking.next() {
            format!(
                "no ground for the rights\trights.evidence in Source.toml\tnumber {at} has no usable '{key}'. Each needs a \
                 'statement', a 'source' and the day you checked it in 'checked_on', such as 2026-12-22"
            )
        } else if !items.is_empty() {
            return Vec::new();
        } else {
            "no ground for the rights\trights.evidence in Source.toml\tstate the licence or other legal ground for the \
             publisher's files, where it says so and the day you checked it. The licence of the code doesn't cover \
             those files"
                .into()
        };
        vec![self.inputs.diagnostics.warning(
            "no_ground_for_the_rights",
            Some("Source.toml"),
            message,
        )]
    }

    /// The editions that a command tried to read before it stopped, and why each can't be read. This reads nothing
    /// itself, because the command can have stopped on a file that differs from its digest.
    pub fn unread(&self) -> Vec<String> {
        let files = self.files.borrow();
        let line = |(work, edition, file): (_, _, &File)| {
            let reading = files.get(&file.path)?.reading.get()?.as_ref().ok()?;
            Some(not_read(
                &self.inputs,
                work,
                edition,
                file,
                reading.as_ref().err()?,
            ))
        };
        self.held().filter_map(line).collect()
    }

    /// The status of every article and paragraph per edition, with the names of those that aren't
    /// current, or why the edition can't be read.
    pub fn statuses(&self) -> Result<Vec<String>, String> {
        let (mut lines, mut undated) = (Vec::new(), Vec::new());
        let own_check = match (&self.readers.own_check, &self.readers.inputs) {
            (_, None) => None,
            (Some(command), _) => Some(format!("'{}'", one_line(command))),
            (None, Some(_)) => Some("`readers.inputs` in main.rs".into()),
        };
        lines.push(match own_check {
            None => self.inputs.diagnostics.warning("no_check_of_its_own", None, "no check of its own\tonly Source.toml says that the list is the publisher's and complete, when it \
                     was made, which language the files are in, when each edition was shown and what an edition \
                     without an end means. Compare all of this with the publisher"
                .into()),
            Some(check) => self.inputs.diagnostics.warning("own_check_not_reviewed", None, format!(
                "own check, not reviewed\t{check} accepted the files. Whoever wrote it has to be right, so compare \
                 Source.toml and the list with the publisher too"
            )),
        });
        for (work, edition, file) in self.held() {
            let name = one_line(&format!("{} {}", work.id, edition.label));
            let held = self.file(&file.path)?;
            let reading = match self.reading(&held)? {
                Ok(reading) => reading,
                Err(error) => {
                    lines.push(not_read(&self.inputs, work, edition, file, error));
                    continue;
                }
            };
            let units = reading.units.iter().map(|unit| &unit.more);
            let texts = reading.texts.iter().flatten().map(|text| &text.more);
            if units.chain(texts).any(|more| first_day(more).is_none()) {
                undated.push(name.clone());
            }
            let later = begins_later(reading, &edition.in_force.from);
            if !later.is_empty() {
                let shown = later
                    .iter()
                    .map(|(own, day)| format!("{} on {day}", one_line(own)));
                lines.push(self.inputs.diagnostics.warning("text_starts_after_its_edition_began", Some(&file.path), format!(
                    "text starts after its edition began\t{name}\t{}\ta lookup gives it from {} on, so compare both days \
                     with the publisher",
                    shown.collect::<Vec<_>>().join(", "),
                    edition.in_force.from
                )));
            }
            let all = reading.units.len();
            let counts = Status::ALL.map(|status| {
                let own = reading.units.iter().filter(|unit| unit.status == status);
                let own: Vec<String> = own.map(short_name).collect();
                match (status, own.len()) {
                    (_, 0) => format!("0 {}", status.name()),
                    (Status::Current, count) => format!("{count} {}", status.name()),
                    (_, count) if count == all => format!("all {count} {}", status.name()),
                    (_, count) => format!("{count} {}: {}", status.name(), own.join(", ")),
                }
            });
            let counts = one_line(&counts.join("; "));
            lines.push(format!("status\t{name}\t{counts}"));
            if states_more(reading, held.data.len())? {
                lines.push(self.inputs.diagnostics.warning(
                    "only_your_reader_states_this",
                    Some(&file.path),
                    format!(
                        "only your reader states this\t{name}\t{}",
                        more::line(reading)
                    ),
                ));
                lines.push(match self.incomplete(&held)? {
                    None => format!(
                        "complete\t{name}\tboth readings account for the whole file, so a lookup says that another \
                         article is absent, or another paragraph beside numbered ones"
                    ),
                    Some(why) => self.inputs.diagnostics.warning("not_complete", Some(&file.path), format!("not complete\t{name}\t{why}")),
                });
            }
        }
        if !undated.is_empty() {
            lines.push(self.inputs.diagnostics.warning("first_day_not_compared_with_the_file", None, format!(
                "first day not compared with the file\t{}\tfor at least one article, paragraph or other text \
                 the reader returns no first day or a change of unknown reach, so a mistake that the list and \
                 Source.toml share can pass",
                undated.join(", ")
            )));
        }
        if let Some(why) = self.nothing_to_find(&self.works)? {
            lines.push(self.inputs.diagnostics.warning(
                "no_article_can_be_found",
                None,
                format!("no article can be found\t{why}\tbuild-package refuses this"),
            ));
            return Ok(lines);
        }
        for work in &self.works {
            if let Some(why) = self.nothing_to_find(std::slice::from_ref(work))? {
                let id = one_line(&work.id);
                lines.push(self.inputs.diagnostics.warning(
                    "no_article_can_be_found",
                    None,
                    format!("no article can be found\t{id}\t{why}"),
                ));
            }
        }
        Ok(lines)
    }

    /// Compares the edition a file names with `Source.toml`, and what the reader made of the file
    /// with `outline.json`.
    fn check_reading(
        &self,
        work: &Work,
        edition: &Edition,
        path: &str,
    ) -> Result<Vec<Finding>, String> {
        let file = self.file(path)?;
        let whole = whole_places(&file.data, self.readers.runs);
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
        if let Some(day) = first_text(reading).filter(|day| *day > edition.in_force.from.as_str()) {
            let detail = format!(
                "{path}\tthe reader says that no text starts before {day}, and Source.toml that the edition was in force \
                 from {}. Compare both with the publisher. When that day means something else, let the reader return \
                 \"unknown\"",
                edition.in_force.from
            );
            findings.push(("edition_begins_before_its_text", detail));
        }
        // The BWB marks every article, so an open status there is a mistake of the reader.
        let register = self.facts.get("register").and_then(Value::text);
        let marks_each = register == Some("BWB") || work.id.starts_with("BWBR");
        let open = reading
            .units
            .iter()
            .filter(|unit| unit.status == Status::Unknown);
        let open: Vec<String> = open.map(short_name).collect();
        if marks_each && !open.is_empty() {
            let why = self.readers.without_status.borrow();
            let why = why.as_deref().unwrap_or(
                "your own reader returns 'unknown': let it return the publisher's mark as 'status', if the file has one",
            );
            let (count, all) = (open.len(), reading.units.len());
            let names = match count == all {
                true => "all articles and paragraphs".into(),
                false => one_line(&open.join(", ")),
            };
            let detail = format!(
                "{path}\t{count} of {all}\t{why}. See 'When a BWB text has no status' in the README\t{names}"
            );
            findings.push(("status_unknown_in_bwb", detail));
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
        for text in reading.texts.iter().flatten() {
            let detail = format!(
                "{path}\t{} {} {}",
                one_line(&text.path),
                text.start,
                text.end
            );
            if !paths.insert(&text.path) {
                findings.push(("path_used_twice", detail.clone()));
            }
            if !whole.holds(&file.data, text.start, text.end) {
                findings.push(("text_is_not_whole", detail.clone()));
            }
            let mut units = reading.units.iter();
            if units.any(|unit| unit.start < text.end && text.start < unit.end) {
                findings.push(("text_overlaps_an_article", detail));
            }
        }
        for (own, status, around) in milder(reading) {
            let detail = format!(
                "{path}\t{}: {}, in one that is {}",
                one_line(own),
                status.name(),
                around.name()
            );
            findings.push(("status_milder_than_around_it", detail));
        }
        let code = match whole {
            Whole::Runs(_) => "unit_is_not_whole_siblings",
            Whole::Elements(_) => "unit_is_not_one_element",
        };
        for unit in reading
            .units
            .iter()
            .filter(|unit| !whole.holds(&file.data, unit.start, unit.end))
        {
            let own = one_line(&unit.path);
            let detail = format!("{path}\t{own} {} {}", unit.start, unit.end);
            findings.push((code, detail));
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

    /// Why the index of this edition can't say that it lists every article and paragraph.
    fn incomplete(&self, file: &Held) -> Result<Option<String>, String> {
        let Ok(reading) = self.reading(file)? else {
            return Ok(Some("the reader can't read this file".into()));
        };
        if self.readers.runs {
            let why = "an article here can be several elements in a row, so its name tells nothing";
            return Ok(Some(why.into()));
        }
        if self.readers.one_program {
            let why = "one program makes both readings, so they can miss the same things";
            return Ok(Some(why.into()));
        }
        let evidence = Evidence {
            data: &file.data,
            units: &reading.units,
            parts: self.parts(file)?,
            shapes: &self.shapes,
            loose: self.loose()?,
        };
        let texts = reading.texts.iter().flatten();
        let texts: Vec<_> = texts.map(|text| (text.start, text.end)).collect();
        Ok(incomplete(&evidence, &texts))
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
                "Source.toml lists no edition of {} in force on {as_of}, a day it covers",
                one_line(&work.id)
            ));
        }
        let on_that_day = |e: &&Edition| e.shown.as_ref().is_none_or(|own| own.holds(&shown_on));
        let shown: Vec<&Edition> = editions().filter(on_that_day).collect();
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
        let not_yet = match edition.registered_at {
            Some(registered_at) => live && cut_off < registered_at,
            // Nobody knows what the publisher showed on an earlier day.
            None => as_known_on.is_some(),
        };
        match not_yet {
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
            // Only the newer index can say that it's complete, and the Engine answers from that.
            let complete = states_more(reading, file.data.len())?
                && shows_absence(&reading.units, article, paragraph)
                && self.incomplete(&file)?.is_none();
            let missing = in_edition(match complete {
                true => "absent_in_edition",
                false => "not_indexed",
            });
            let Some(stated) = self.outline(work, edition)? else {
                let mut answer = missing;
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
            return Ok(missing);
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
        answer.set("status", unit.status.name().into());
        for (name, value) in unit.more.iter().filter(|(name, _)| DAYS.contains(&&**name)) {
            answer.set(name, value.clone());
        }
        // `check_reading` refused the file if one of these disagreed with the reader.
        let bounds = match self.readers.runs {
            true => "bounds of whole elements beside each other",
            false => "bounds of one element",
        };
        let mut confirmed = vec![bounds.to_string()];
        if self.parts(&file)?.is_some() {
            confirmed.push(format!("second reading by {}", self.readers.second));
        }
        answer.set("confirmed_by", confirmed.into());
        answer.set("text", text.as_ref().into());
        Ok(answer)
    }

    /// Every answer that differs from `tests/cases.toml`, and every case that differs from the frozen
    /// file itself.
    pub fn check_cases(&self) -> Result<Vec<Finding>, String> {
        let cases = self.inputs.cases()?;
        let (mut findings, mut proven) = (Vec::new(), HashSet::new());
        let mut asked = HashSet::new();
        for case in &cases {
            let title = one_line(&need_text(case, "title", "tests/cases.toml")?);
            let place = format!("tests/cases.toml, {title}");
            let fingerprint = case.get("outcome").and_then(Value::text) == Some("found")
                && case.get("text").is_none()
                && (case.get("text_sha256").is_some() || case.get("text_bytes").is_some());
            let known = |name: &str| {
                CASE.contains(&name)
                    || DAYS.contains(&name)
                    || (fingerprint && matches!(name, "text_sha256" | "text_bytes"))
            };
            let mut names = case.object().unwrap_or_default().iter();
            if let Some((name, _)) = names.find(|(name, _)| !known(name)) {
                return Err(format!(
                    "unknown_key\t{place} has no key '{}'",
                    one_line(name)
                ));
            }
            for field in ["as_of", "as_known_on"] {
                let day = case.get(field);
                if let Some(day) = day.filter(|day| !day.text().is_some_and(is_day)) {
                    let day = json_line(day);
                    return Err(format!(
                        "{place}: {field} {day} isn't a day written as YYYY-MM-DD"
                    ));
                }
            }
            if matches!(case.get("paragraph"), Some(own) if *own != Value::Null && own.text().is_none())
            {
                return Err(format!("{place}: 'paragraph' isn't a text, such as \"1\""));
            }
            let text = |key| need_text(case, key, &place);
            let (work, article, as_of) = (text("work")?, text("article")?, text("as_of")?);
            let mut fields = vec!["outcome", "edition"];
            let held_file;
            let mut expected_bytes = None;
            if text("outcome")? == "found" {
                if !fingerprint {
                    fields.push("text");
                }
                fields.extend(["start", "end", "status"]);
                fields.extend(DAYS.iter().filter(|name| case.get(name).is_some()));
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
                need(case, "status", &place)?;
                held_file = self.file(&file.path)?;
                let passage = held_file.data.get(start..end);
                let matches = if fingerprint {
                    let digest = text("text_sha256")?;
                    let count = offset("text_bytes")?;
                    expected_bytes = passage;
                    passage.is_some_and(|p| p.len() == count && sha256(p) == digest)
                } else {
                    passage == Some(text("text")?.as_bytes())
                };
                if !matches {
                    findings.push(("case_differs_from_file", title.clone()));
                }
                let paragraph = case.get("paragraph").and_then(Value::text);
                asked.insert((label.clone(), article.clone(), paragraph, work.clone()));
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
            if let Some(bytes) = expected_bytes {
                if answer.get("text").and_then(Value::text).map(str::as_bytes) != Some(bytes) {
                    findings.push((
                        "answer_differs_from_case",
                        format!("{title}\ttext: differs"),
                    ));
                }
            }
            for field in fields {
                let null = Value::Null;
                let own = answer.get(field).unwrap_or(&null);
                let wanted = case.get(field).unwrap_or(&null);
                // `null` says that the file gives no day, which a reader that states none doesn't.
                let unstated = DAYS.contains(&field) && answer.get(field).is_none();
                if own != wanted || unstated {
                    let shown = |value: &Value| match value {
                        Value::String(text) => format!("'{}'", one_line(text)),
                        value => json_line(value),
                    };
                    let detail = match field {
                        _ if unstated => "your reader doesn't state it".into(),
                        "text" => "differs".into(),
                        "outcome" => format!(
                            "{}, not {}{}",
                            shown(own),
                            shown(wanted),
                            self.why_unread(&work, &answer)?
                        ),
                        _ => format!("{}, not {}", shown(own), shown(wanted)),
                    };
                    let detail = format!("{title}\t{field}: {detail}");
                    findings.push(("answer_differs_from_case", detail));
                }
            }
        }
        for (work, edition, file) in self.held() {
            let held = self.file(&file.path)?;
            let Ok(reading) = self.reading(&held)? else {
                continue;
            };
            let name = one_line(&format!("{} {}", work.id, edition.label));
            if !proven.contains(&(work.id.clone(), edition.label.clone())) {
                findings.push(("edition_without_found_case", name.clone()));
            }
            for unit in after_raised(&held.data, &reading.units) {
                let paragraph = unit.paragraph.as_deref();
                let (label, article) = (edition.label.clone(), unit.article.clone());
                if asked.contains(&(label, article, paragraph, work.id.clone())) {
                    continue;
                }
                let own = paragraph.map(|own| format!("({own})")).unwrap_or_default();
                let detail = format!(
                    "{name}\t{}\tthe text before it has the number of article {} with a raised number behind it, so it \
                     can belong to another article. When it does, let the reader refuse this file or give that \
                     article its own number. When it doesn't, add a found case for it",
                    one_line(&format!("{}{own}", unit.article)),
                    one_line(&unit.article)
                );
                findings.push(("raised_number_without_case", detail));
            }
        }
        // Every answer then says why there's no text, and the cases can all expect exactly that.
        findings.extend(
            self.nothing_to_find(&self.works)?
                .map(|why| ("no_article_can_be_found", why)),
        );
        Ok(findings)
    }

    /// Why no lookup gives a text in any of these laws.
    fn nothing_to_find(&self, works: &[Work]) -> Result<Option<String>, String> {
        let mut why = String::new();
        for (_, _, file) in held_in(works) {
            let held = self.file(&file.path)?;
            match self.reading(&held)? {
                Ok(reading) if !reading.units.is_empty() => return Ok(None),
                Err(error) if why.is_empty() => {
                    why = one_line(&format!(
                        ", such as {}, which isn't read: {error}",
                        file.path
                    ));
                }
                _ => {}
            }
        }
        Ok(Some(format!(
            "no file gives an article, so no lookup gives a text{why}"
        )))
    }

    /// The file and the reason behind an answer `unsupported_format`, or nothing for another answer.
    fn why_unread(&self, work: &str, answer: &Value) -> Result<String, String> {
        let label = answer.get("edition").and_then(Value::text);
        let mut held = self.held();
        let Some((_, _, file)) =
            held.find(|(own, edition, _)| own.id == work && Some(&*edition.label) == label)
        else {
            return Ok(String::new());
        };
        let held = self.file(&file.path)?;
        Ok(match self.reading(&held)? {
            Ok(_) => String::new(),
            Err(error) => one_line(&format!(", because {} isn't read: {error}", file.path)),
        })
    }

    /// Writes the package the Engine installs: the inputs, an index per edition it can read, and
    /// `source.json`. Gives the pin of that last file.
    pub fn build_package(&self, out: &Path) -> Result<String, String> {
        self.require_clean_inputs()?;
        require_empty(&self.inputs, out)?;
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

        let mut package: BTreeMap<String, Bytes> = BTreeMap::new();
        let recorded = self.inputs.recorded()?;
        for path in recorded.keys() {
            package.insert(path.clone(), self.inputs.bytes(path)?);
        }
        add_our_records(&self.inputs, &mut package)?;
        let mut manifest = object([("contract", "checkablelaw.source-manifest/0.1".into())]);
        for (key, value) in self.facts.object().unwrap_or_default() {
            manifest.set(key, value.clone());
        }
        let mut works = need_list(&self.facts, "works", "Source.toml")?.to_vec();
        for (stated, work) in works.iter_mut().zip(&self.works) {
            let mut editions = need_list(stated, "editions", "Source.toml")?.to_vec();
            for (stated, edition) in editions.iter_mut().zip(&work.editions) {
                if let Some(file) = &edition.file {
                    self.pack_edition(work, edition, file, stated, &mut package)?;
                    if edition.shown.is_none() && edition.seen.is_empty() {
                        let origin = self.origin(work, edition, file, recorded, None)?.ok();
                        let row = &recorded[&file.path];
                        let seen =
                            origin.and_then(|origin| observation(work, file, row, origin, stated));
                        stated.set("observations", Value::Array(Vec::from_iter(seen)));
                    } else if !edition.seen.is_empty() {
                        let own = need_list(stated, "observations", "Source.toml")?.to_vec();
                        let own = own.into_iter().map(|own| with_reading(own, stated));
                        let own = Value::Array(own.collect());
                        stated.set("observations", own);
                    }
                }
            }
            stated.set("editions", Value::Array(editions));
        }
        manifest.set("works", Value::Array(works));
        write_package(out, manifest, package)
    }

    fn pack_edition(
        &self,
        work: &Work,
        edition: &Edition,
        file: &File,
        stated: &mut Value,
        package: &mut BTreeMap<String, Bytes>,
    ) -> Result<(), String> {
        let held = self.file(&file.path)?;
        let mut record = need(stated, "file", "Source.toml")?.clone();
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
        let units = reading.units.iter().map(|unit| {
            let mut row = unit_json(unit);
            row.set("repealed", unit.status.repealed().into());
            row
        });
        let mut index = object([
            ("format", "checkablelaw.source-index/0.3-trial".into()),
            ("work", work.id.as_str().into()),
            ("expression", edition.label.as_str().into()),
            ("file", name.into()),
            ("complete", false.into()),
            ("units", Value::Array(units.collect())),
            ("absent", Value::Array(absent)),
            ("texts", Value::Array(Vec::new())),
            ("texts_complete", false.into()),
        ]);
        if self.readers.runs {
            index.set("unit_shape", "sibling_elements".into());
        }
        if states_more(reading, held.data.len())? {
            index.set("format", "checkablelaw.source-index/0.4-trial.2".into());
            let texts: &[OtherText] = reading.texts.as_deref().unwrap_or_default();
            let rows = texts.iter().map(|text| {
                let mut row = text_json(text);
                row.set("repealed", text.status.repealed().into());
                row
            });
            index.set("texts", Value::Array(rows.collect()));
            let read = reading.units.iter().map(|unit| (unit.start, unit.end));
            let read: Vec<_> = read
                .chain(texts.iter().map(|text| (text.start, text.end)))
                .collect();
            let whole = match self.parts(&held)? {
                Some(parts) => other_words(&held.data, &read, parts).is_empty(),
                None => false,
            };
            index.set("texts_complete", whole.into());
            index.set("complete", self.incomplete(&held)?.is_none().into());
        }
        package.insert(path, Rc::new((index.page() + "\n").into_bytes()));
        Ok(())
    }

    /// What `check-inputs` prints about each file.
    pub fn describe(&self) -> Result<Vec<String>, String> {
        let mut lines = Vec::new();
        for (work, _, file) in self.held() {
            let held = self.file(&file.path)?;
            let vouched = if let Some(path) = &file.rebuilt_zip {
                format!(
                    "same XML in rebuilt ZIP {} checked against the list's size and SHA-512",
                    one_line(path)
                )
            } else {
                match (
                    &file.publisher_sha512,
                    work.digests.as_ref().map(|_| work.digest_path(file)),
                ) {
                    (Some(_), None) => "own digest, and the one in the list".into(),
                    (Some(_), Some(list)) => {
                        format!("own digest, and the one in {}", one_line(list))
                    }
                    // Whoever changes the file can change its row too, so only an earlier one tells.
                    (None, _) => format!("own digest only, SHA-256 {}", sha256(&held.data)),
                }
            };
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
                    format!("{named}\t{read}")
                }
            };
            let path = one_line(&file.path);
            lines.push(format!("ok\t{path}\t{vouched}\t{named}"));
        }
        for (path, _) in self.loose()? {
            lines.push(self.inputs.diagnostics.warning("in_no_edition", Some(path), format!(
                "in no edition\t{}\tany article could be in it, so each absence needs a mention of the whole file",
                one_line(path)
            )));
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
                    lines.push(self.inputs.diagnostics.warning(
                        "absence_not_proven",
                        Some(&file.path),
                        format!("absence not proven\t{name}\t{why}"),
                    ));
                    continue;
                }
                let silent = silent_words(&held.data, self.parts(&held)?.unwrap_or_default());
                if !silent.is_empty() {
                    let places = silent.iter().map(|(s, e)| format!("{s} to {e}"));
                    let places: Vec<String> = places.collect();
                    lines.push(self.inputs.diagnostics.warning("absence_rests_on_parts_without_law", Some(&file.path), format!(
                        "absence rests on parts without law\t{name}\t{} part(s) with words: bytes {}",
                        silent.len(),
                        places.join(", ")
                    )));
                }
                if !absent.mentions.is_empty() {
                    let spots: Vec<&Spot> = absent.mentions.iter().map(|m| &m.at).collect();
                    lines.push(self.inputs.diagnostics.warning(
                        "absence_rests_on_your_reasons",
                        Some(&file.path),
                        format!(
                            "absence rests on your reasons\t{name}\tentry {} in 'absent', {}",
                            this + 1,
                            named_spots(&spots)
                        ),
                    ));
                }
            }
        }
        Ok(lines)
    }

    /// Names the days that rest on what the maker states about an edition without an end, and the
    /// earlier editions that may still have been in force.
    pub fn days(&self) -> Result<Vec<String>, String> {
        let mut lines = Vec::new();
        for work in &self.works {
            for edition in work.editions.iter().filter(|e| work.passes_first_day(e)) {
                lines.push(self.inputs.diagnostics.warning(
                    "days_rest_on_your_statement",
                    None,
                    format!(
                        "days rest on your statement\t{}\tin force after {}: {}",
                        one_line(&format!("{} {}", work.id, edition.label)),
                        edition.in_force.from,
                        one_line(work.open_end.as_deref().unwrap_or_default())
                    ),
                ));
            }
            for edition in &work.editions {
                let end = work.end_to_prove(edition);
                if let Some(word) = end.and_then(|end| work.word_about(end)) {
                    lines.push(self.inputs.diagnostics.warning(
                        "days_rest_on_your_statement",
                        None,
                        format!(
                            "days rest on your statement\t{}\tin force after {}: {}",
                            one_line(&format!("{} {}", work.id, edition.label)),
                            work.made_on().max(&edition.in_force.from),
                            one_line(word)
                        ),
                    ));
                }
            }
            lines.extend(work.passed_over().into_iter().map(|message| {
                self.inputs
                    .diagnostics
                    .warning("withdrawn_edition", None, message)
            }));
            if work.shown_on_another_clock() {
                lines.push(self.inputs.diagnostics.warning("shown_days_rest_on_your_conversion", None, format!(
                    "shown days rest on your conversion\t{}\tcheck each 'shown' against the time the publisher states, \
                     because a day off gives the edition that was replaced",
                    one_line(&work.id)
                )));
            }
            if work.rests_on_utc() {
                lines.push(self.inputs.diagnostics.warning("list_time_in_utc", None, format!(
                    "list time in UTC\t{}\tcheck that {} had begun for the publisher, because further west it hadn't",
                    one_line(&work.id),
                    work.made_on()
                )));
            }
            let Ok(list) = self.list(&work.list)? else {
                continue;
            };
            for row in list
                .iter()
                .filter(|row| row.work == work.id && !work.lists(row) && work.leaves_open(row))
            {
                lines.push(self.inputs.diagnostics.warning("end_not_known", None, format!(
                    "end not known\t{}\tlisted from {} without an end, so it may still have been in force on {}",
                    one_line(&format!("{} {}", work.id, row.edition)),
                    row.from,
                    work.coverage.from
                )));
            }
        }
        Ok(lines)
    }

    pub fn name(&self) -> Result<String, String> {
        let package = need(&self.facts, "package", "Source.toml")?;
        let text = |key| need_text(package, key, "Source.toml");
        let name = format!("{} {}", text("name")?, text("version")?);
        Ok(one_line(&name))
    }
}

fn held_in(works: &[Work]) -> impl Iterator<Item = (&Work, &Edition, &File)> {
    works.iter().flat_map(|work| {
        let editions = work.editions.iter();
        editions.filter_map(move |edition| Some((work, edition, edition.file.as_ref()?)))
    })
}

fn not_read(
    inputs: &Inputs,
    work: &Work,
    edition: &Edition,
    file: &File,
    error: &Unreadable,
) -> String {
    let message = format!(
        "edition not read\t{}\t{}\t{}\tunsupported_format\tno article in this whole edition can be found or cited",
        one_line(&format!("{} {}", work.id, edition.label)),
        one_line(&file.path),
        one_line(&error.to_string())
    );
    inputs
        .diagnostics
        .warning("edition_not_read", Some(&file.path), message)
}

pub fn refuse(findings: Vec<Finding>) -> Result<(), String> {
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

/// The first day of this text, when the reader found one in the file. `None` too when a change reaches back and nobody
/// knows how far.
fn first_day(more: &[(String, Value)]) -> Option<&str> {
    let own = |key| {
        more.iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    };
    let day = own(DAYS[0])?.text().filter(|day| is_day(day))?;
    let changes = own(DAYS[1])?.array()?.iter();
    let back: Option<Vec<&str>> = changes.map(|own| own.get("back_to")?.text()).collect();
    back?.into_iter().chain([day]).min()
}

/// The first day of the earliest article or paragraph. `None` when one of them has no day, or when all are still to come.
fn first_text(reading: &Reading) -> Option<&str> {
    let units = reading
        .units
        .iter()
        .filter(|unit| unit.status != Status::NotYetInForce);
    let days: Option<Vec<&str>> = units.map(|unit| first_day(&unit.more)).collect();
    days?.into_iter().min()
}

/// Every text that starts after this day, with its own. One that's still to come only counts when all of them are.
fn begins_later<'a>(reading: &'a Reading, first: &str) -> Vec<(String, &'a str)> {
    let units = reading
        .units
        .iter()
        .map(|unit| (short_name(unit), unit.status, &unit.more));
    let texts = reading
        .texts
        .iter()
        .flatten()
        .map(|text| (text.path.clone(), text.status, &text.more));
    let planned = |status| status == Status::NotYetInForce;
    let all = reading.units.iter().all(|unit| planned(unit.status));
    units
        .chain(texts)
        .filter(|(_, status, _)| all || !planned(*status))
        .filter_map(|(name, _, more)| Some((name, first_day(more).filter(|day| *day > first)?)))
        .collect()
}

/// The download of a held file as the package states it, with the reading of its edition.
fn observation(
    work: &Work,
    file: &File,
    row: &Row,
    origin: Origin,
    edition: &Value,
) -> Option<Value> {
    let (time, url) = row.download()?;
    let mut seen = object([
        ("observed_at", time.into()),
        ("origin", "publisher".into()),
        ("url", url.into()),
        origin.member(),
        ("verified", file.publisher_sha512.is_some().into()),
    ]);
    if file.publisher_sha512.is_some() {
        seen.set("manifest", work.digest_path(file).into());
    }
    let mut own = object([("path", file.path.as_str().into())]);
    own.set("sha256", row.sha256.as_str().into());
    seen.set("file", own);
    Some(with_reading(seen, edition))
}

/// The Engine refuses an observation that lacks the size or the reading of its file.
fn with_reading(mut seen: Value, edition: &Value) -> Value {
    let size = edition.get("file").and_then(|own| own.get("size"));
    if let (Some(stated), Some(size)) = (seen.get("file"), size) {
        let mut file = object([]);
        for key in ["path", "size", "sha256"] {
            let own = if key == "size" {
                Some(size)
            } else {
                stated.get(key)
            };
            if let Some(own) = own {
                file.set(key, own.clone());
            }
        }
        seen.set("file", file);
    }
    for key in ["reading", "index", "unreadable"] {
        if let Some(value) = edition.get(key) {
            seen.set(key, value.clone());
        }
    }
    seen
}

/// Compares an edition's days, file name and digest with one row of the publisher's list, so rows
/// can't mix.
fn check_edition(
    work: &Work,
    edition: &Edition,
    listed: &[&Listed],
    everything: &[&Listed],
    recorded: &BTreeMap<String, Row>,
    cited: bool,
) -> Vec<Finding> {
    let name = one_line(&format!("{} {}", work.id, edition.label));
    if edition
        .last_seen
        .is_some_and(|seen| seen >= work.generated_at)
    {
        let why = "last_seen_generated_at isn't before generated_at";
        return vec![("withdrawn_edition_still_shown", format!("{name}\t{why}"))];
    }
    let row = match own_row(work, edition, listed) {
        Ok(row) => row,
        Err(code) => return vec![(code, name)],
    };
    let mut findings = Vec::new();
    let own = |other: &&&Listed| (&other.work, &other.edition) == (&row.work, &row.edition);
    let marked = match edition.file {
        Some(_) => row.withdrawn == Some(true),
        None => listed
            .iter()
            .filter(own)
            .all(|row| row.withdrawn == Some(true)),
    };
    match (edition.withdrawn, marked) {
        (true, false) => findings.push((
            "withdrawal_not_in_publisher_list",
            format!(
                "{name}\tno mark in the publisher's list says so. Leave 'withdrawn' out, or let the reader of the list \
                 return the mark"
            ),
        )),
        (false, true) => findings.push((
            "withdrawn_in_publisher_list",
            format!(
                "{name}\tthe publisher's list marks it as withdrawn. Give it held = false and 'withdrawn'"
            ),
        )),
        _ => {}
    }
    if edition.in_force.from != row.from || edition.in_force.until != row.until {
        findings.push(("in_force_differs_from_publisher_list", name));
    }
    let Some(file) = &edition.file else {
        return findings;
    };
    let path = one_line(&file.path);
    if !means(&row.file, &file.path) {
        findings.push(("file_differs_from_publisher_list", path));
        return findings;
    }
    if cited {
        let (id, label) = (&work.id, &edition.label);
        let cited = format!("/{id}/{label}/xml/{id}_{label}.xml");
        let listed = row.file.as_deref().unwrap_or_default();
        let downloaded = recorded.get(&file.path).and_then(Row::address);
        let own = format!("{CITED_BWB}{cited}");
        if !names(&row.file, &cited) || !downloaded.is_some_and(|url| same_address(url, &own)) {
            let detail = one_line(&format!(
                "a citation would send readers to {own}. The publisher's list names {listed}, and the \
                 file came from {}. Name the edition in full, as the publisher's list does. See 'The name of an \
                 edition in the BWB' in the README",
                downloaded.unwrap_or("an address that retrieval.toml doesn't give")
            ));
            findings.push(("cited_address_differs", format!("{path}\t{detail}")));
        }
    }
    let member = member_of(&row.file, &file.path);
    let files = recorded.keys().filter(|path| match member {
        Some(member) => member_of(&row.file, path) == Some(member),
        None => names(&row.file, path),
    });
    let files = files.count();
    // A folder can share its name with another edition, such as the law's first one.
    let claims = everything.iter().filter(|other| match member {
        Some(_) => means(&other.file, &file.path),
        None => names(&other.file, &file.path),
    });
    let claims: HashSet<_> = claims.map(|other| (&other.work, &other.edition)).collect();
    // The digest of an archive isn't one of the file that came out of it.
    let digest = row.sha512.as_ref().filter(|_| member.is_none());
    // A digest from another list says which bytes have this name, and not which edition they are.
    let edition_open = digest.is_none() || work.digests.is_some();
    if digest.is_none() && files > 1 || edition_open && claims.len() > 1 {
        findings.push(("file_ambiguous_in_publisher_list", path.clone()));
    }
    if file.rebuilt_zip.is_none() && file.publisher_sha512.as_ref() != digest {
        let code = match file.publisher_sha512 {
            Some(_) => "publisher_digest_not_in_list",
            None => "publisher_digest_left_out",
        };
        findings.push((code, path));
    }
    findings
}

/// Every entry whose status says less than that of its whole, with both. The Engine refuses a
/// package that has one: repealed and not yet in force hold for everything inside, and a paragraph
/// is only current when its article is. Bytes, paths and `parents` each say what is inside.
fn milder(reading: &Reading) -> Vec<(&str, Status, Status)> {
    struct Entry<'a> {
        path: &'a str,
        /// Its `parents` as a path that ends in a slash.
        parents: String,
        place: (usize, usize),
        status: Status,
        article: Option<&'a str>,
        paragraph: bool,
    }
    let rank = |status| match status {
        Status::Repealed => 0,
        Status::NotYetInForce => 1,
        Status::Unknown => 2,
        Status::Current => 3,
    };
    let units = reading.units.iter().map(|unit| Entry {
        path: &unit.path,
        parents: format!("/{}/", unit.parents.join("/")),
        place: (unit.start, unit.end),
        status: unit.status,
        article: Some(&unit.article),
        paragraph: unit.paragraph.is_some(),
    });
    let texts = reading.texts.iter().flatten().map(|text| Entry {
        path: &text.path,
        parents: String::new(),
        place: (text.start, text.end),
        status: text.status,
        article: None,
        paragraph: false,
    });
    let entries: Vec<Entry> = units.chain(texts).collect();
    let around = |own: &Entry| {
        let holds = |other: &&Entry| {
            let under = |path: &str| {
                let rest = path.strip_prefix(other.path);
                rest.is_some_and(|rest| rest.starts_with('/'))
            };
            let within = other.place.0 <= own.place.0 && own.place.1 <= other.place.1;
            let its_article = own.paragraph && !other.paragraph && own.article == other.article;
            let holds_inside = matches!(other.status, Status::Repealed | Status::NotYetInForce);
            (within || under(own.path) || under(&own.parents)) && (holds_inside || its_article)
        };
        let around = entries
            .iter()
            .filter(|other| rank(other.status) < rank(own.status));
        let around = around.filter(holds).map(|other| other.status);
        around.min_by_key(|status| rank(*status))
    };
    let found = entries
        .iter()
        .filter_map(|own| Some((own.path, own.status, around(own)?)));
    found.collect()
}

/// The places a unit can have, known without any reader.
enum Whole {
    Elements(HashSet<(usize, usize)>),
    /// The start and end of every element, of which a unit may be several in a row.
    Runs(HashMap<usize, usize>),
}

impl Whole {
    fn holds(&self, data: &[u8], start: usize, end: usize) -> bool {
        match self {
            Whole::Elements(places) => places.contains(&(start, end)),
            Whole::Runs(ends) => is_run(data, ends, start, end),
        }
    }
}

/// Whether this is one or more whole elements with only blanks and comments between them. Any other
/// tag stops it, so they all have the same parent.
fn is_run(data: &[u8], ends: &HashMap<usize, usize>, start: usize, end: usize) -> bool {
    let mut at = start;
    while let Some(&next) = ends.get(&at) {
        at = next;
        if at >= end {
            return at == end;
        }
        loop {
            let rest = &data[at..end];
            let blank = rest.iter().take_while(|b| b.is_ascii_whitespace()).count();
            at += blank;
            if !rest[blank..].starts_with(b"<!--") {
                break;
            }
            let Some(length) = data[at + 4..end].windows(3).position(|w| w == b"-->") else {
                return false;
            };
            at += 4 + length + 3;
        }
    }
    false
}

/// A unit is one element, or a run of them when `runs` is set: the package format says so.
fn whole_places(data: &[u8], runs: bool) -> Whole {
    let places = elements(data).unwrap_or_default();
    match runs {
        true => Whole::Runs(places.into_iter().collect()),
        false => Whole::Elements(places),
    }
}

/// A space or line break at either end, or a unit partly in another.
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
    let Some([_, _, status, start, end]) = row.array() else {
        return false;
    };
    let status = status.text().and_then(Status::named);
    status.is_some() && start.offset().is_some() && end.offset().is_some()
}

/// The file's lines, with `[article, paragraph, status, start, end]` for each unit. Skipped parts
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
            unit.status.name().into(),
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
            shown: Some(days(&shown.from, shown.until.as_deref())),
            registered_at: Some(moment(registered)),
            seen: Vec::new(),
            file: None,
            withdrawn: false,
            last_seen: None,
        });
        Work {
            id: "ANY".into(),
            digests: None,
            address_pattern: None,
            list: "list.xml".into(),
            stamp: generated_at.into(),
            shown_converted: false,
            generated_at: moment(generated_at),
            coverage: days("2030-01-01", None),
            live_from: live_from.map(moment),
            open_end: None,
            stated_end: None,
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
            address: None,
            sha512: None,
            withdrawn: None,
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

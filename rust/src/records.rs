//! The rules for documents and links: publications, rulings, codes and other papers, and what
//! refers to what. Nothing here has a day in force, so nothing here takes, stores or answers with
//! one.

use crate::Readers;
use crate::command::{Failure, SetReaders};
use crate::date::{Instant, instant, is_day};
use crate::digest::{sha256, sha512};
use crate::inputs::{Bytes, Inputs, read_path};
use crate::json::Value;
use crate::proof::{Format, day_of, unproven};
use crate::record::{Mark, Passage, Place, Record, Stated, Text};
use crate::source::{
    Finding, Row, check_package, check_provenance, check_rights, frozen_problems, load_works,
    names, need_list, need_text, one_line, refuse,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Display;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Document,
    Relation,
}

/// `None` for a law, which `source.rs` handles.
pub(crate) fn profile(facts: &Value) -> Result<Option<Profile>, String> {
    match facts.get("profile") {
        None => Ok(None),
        Some(stated) => match stated.text() {
            Some("law") => Ok(None),
            Some("document") => Ok(Some(Profile::Document)),
            Some("relation") => Ok(Some(Profile::Relation)),
            _ => Err("Source.toml: this core knows the profiles law, document and relation".into()),
        },
    }
}

#[derive(Default)]
pub struct Options<'a> {
    pub words: Vec<&'a str>,
    pub kind: Option<&'a str>,
    pub edition: Option<&'a str>,
    pub language: Option<&'a str>,
    pub rendition: Option<&'a str>,
    pub snapshot: Option<&'a str>,
    pub text: bool,
    pub paragraphs: bool,
}

impl<'a> Options<'a> {
    fn new(command: &str, arguments: &'a [String]) -> Result<Self, String> {
        let mut options = Options::default();
        let lookup = command == "lookup";
        let chooses = lookup || command == "history";
        let mut rest = arguments.iter();
        while let Some(argument) = rest.next() {
            let slot = match argument.as_str() {
                "--text" if lookup => {
                    options.text = true;
                    continue;
                }
                "--paragraphs" if lookup => {
                    options.paragraphs = true;
                    continue;
                }
                "--snapshot" if lookup => &mut options.snapshot,
                "--kind" if chooses => &mut options.kind,
                "--edition" if chooses => &mut options.edition,
                "--language" if chooses => &mut options.language,
                "--rendition" if chooses => &mut options.rendition,
                "--as-known-on" | "--as-of" => {
                    return Err(format!(
                        "{argument} is for laws. A document has snapshots: use --snapshot."
                    ));
                }
                option if option.starts_with("--") => {
                    return Err(format!(
                        "{option} isn't an option of {command} in this profile."
                    ));
                }
                word => {
                    options.words.push(word);
                    continue;
                }
            };
            *slot = Some(rest.next().ok_or(format!("{argument} needs a value."))?);
        }
        Ok(options)
    }
}

/// The answer to a command in a Source of documents or links, `None` when it's one of laws.
pub fn command<'a>(
    root: &Path,
    settings: &Inputs,
    command: &str,
    arguments: &[String],
    own: &mut Option<SetReaders<'a>>,
) -> Result<Option<String>, Failure> {
    let manifest = settings.manifest().map_err(Failure::Source)?;
    let facts = &manifest.facts;
    let Some(profile) = profile(facts).map_err(Failure::Source)? else {
        return Ok(None);
    };
    let options = Options::new(command, arguments).map_err(Failure::Usage)?;
    if command == "lookup"
        && let Some(day) = options.words.iter().skip(1).find(|word| is_day(word))
    {
        return Err(Failure::Usage(format!(
            "{day} is a day, and a document isn't in force on a day. Ask for a passage by its number."
        )));
    }
    if options.paragraphs && options.words.len() > 1 {
        return Err(Failure::Usage(
            "--paragraphs gives all of them. Leave out the number.".into(),
        ));
    }
    let mut run = || -> Result<Option<String>, String> {
        let config = manifest.settings()?;
        let builtin = config.is_none();
        let mut readers = Readers::new(config.unwrap_or_default(), true);
        if let Some(config) = manifest
            .reader
            .as_ref()
            .and_then(|v| v.get("document"))
            .cloned()
        {
            readers.records = Box::new(move |data| crate::document::read(&config, data));
        } else if let Some(config) = manifest.reader.as_ref().and_then(|v| v.get("relation")) {
            readers.records = crate::relation::reader(config.clone())?;
        } else if builtin && let Some(own) = own.take() {
            own(&mut readers);
        }
        if let ("read", [file]) = (command, &options.words[..]) {
            let data = read_path(root, file)?;
            let read = (readers.records)(&data).map_err(|e| one_line(&e))?;
            return Ok(Some(match read {
                Ok(records) => format!("{records:#?}"),
                Err(error) => one_line(&format!("unreadable: {error}")),
            }));
        }
        let open = || {
            Records::open(
                settings,
                facts.clone(),
                profile,
                &readers,
                manifest.reader.as_ref().and_then(|v| v.get("document")),
            )
        };
        let answer = match (command, &options.words[..]) {
            ("check-inputs", []) => open()?.describe().join("\n"),
            ("build-package", [out]) => {
                let source = open()?;
                let pin = source.build_package(Path::new(out))?;
                let mut lines = vec![format!("built {} in {out}", source.name()?)];
                lines.push(format!("pin\t{pin}"));
                lines.extend(source.describe());
                lines.join("\n")
            }
            ("lookup", [_, ..]) if profile == Profile::Document => open()?.lookup(&options).page(),
            ("links", [id]) => open()?.links(id).page(),
            ("history", [_]) => open()?.history(&options).page(),
            _ => return Ok(None),
        };
        Ok(Some(answer))
    };
    match run() {
        Ok(Some(answer)) => Ok(Some(answer)),
        Ok(None) => Err(Failure::Usage(format!(
            "{command} doesn't take these arguments in this profile, or isn't a command."
        ))),
        Err(problem) => Err(Failure::Source(problem)),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Support {
    File,
    Publisher,
    Manifest,
}

impl Support {
    pub fn description(self) -> &'static str {
        match self {
            Self::File => "the file itself",
            Self::Publisher => "the file's name in the publisher's data",
            Self::Manifest => "Source.toml alone",
        }
    }
}

pub struct Held {
    pub path: String,
    /// `None` when `retrieval.toml` leaves it out, and so for the time.
    pub url: Option<String>,
    pub retrieved_at: Option<String>,
    at: Option<Instant>,
    pub sha256: String,
    pub data: Bytes,
    pub format: Format,
    /// `Err` holds why the reader can't read it.
    pub read: Result<Vec<Record>, String>,
    /// The SHA-256 of each place that was asked for. Thousands of links can stand in one element of
    /// a megabyte.
    digests: RefCell<BTreeMap<(usize, usize), String>>,
}

impl Held {
    pub fn digest(&self, start: usize, end: usize) -> String {
        let mut known = self.digests.borrow_mut();
        let own = known.entry((start, end));
        own.or_insert_with(|| sha256(&self.data[start..end]))
            .clone()
    }

    pub fn passages(&self) -> impl Iterator<Item = &Passage> {
        self.text().into_iter().flat_map(|text| &text.passages)
    }

    pub fn record(&self) -> Option<&Record> {
        self.read.as_ref().ok()?.first()
    }

    pub fn text(&self) -> Option<&Text> {
        self.record()?.text.as_ref()
    }

    /// Whether it's the document itself, and not a file with only facts about it.
    pub fn is_content(&self) -> bool {
        self.read.is_err() || self.text().is_some()
    }

    /// Every place on a page that the reader gave.
    fn on_pages(&self) -> bool {
        self.format == Format::Pdf && self.record().is_some()
    }
}

/// What was served at one time: the files of one language and rendition of one document.
pub struct Snapshot {
    pub files: Vec<String>,
}

pub struct Version {
    /// `None` only for a set of links.
    pub language: Option<String>,
    pub rendition: Option<String>,
    /// The oldest first.
    pub snapshots: Vec<Snapshot>,
}

impl Version {
    pub fn newest(&self) -> &Snapshot {
        self.snapshots.last().expect("a version has a snapshot")
    }
}

/// What a document says about the day it starts to apply. It's quoted, and it never answers a
/// question about a day.
pub struct Application {
    /// Why the day isn't known, or what isn't settled about the days.
    pub note: String,
    /// Empty when the first day is unknown.
    pub days: Vec<FirstDay>,
}

pub struct FirstDay {
    pub from: String,
    pub as_written: String,
    pub condition: String,
}

/// A document, or in the profile `relation` a set of links that the publisher serves as one.
pub struct Document {
    pub id: String,
    pub kind: String,
    pub edition: Option<String>,
    /// Who serves this set of links, when that isn't the register of the whole Source.
    pub register: Option<String>,
    /// Whether the id is this Source's own, because the publisher gives none.
    pub named_by_us: bool,
    pub application: Option<Application>,
    pub versions: Vec<Version>,
}

impl Document {
    pub fn languages(&self) -> Vec<String> {
        let all = self.versions.iter().filter_map(|v| v.language.clone());
        all.collect::<BTreeSet<_>>().into_iter().collect()
    }
}

pub struct Records {
    pub inputs: Inputs,
    pub facts: Value,
    pub profile: Profile,
    pub documents: Vec<Document>,
    pub lists: Vec<String>,
    pub files: BTreeMap<String, Held>,
    pub paired_xml: bool,
    /// Whether something else than the reader found the words on each page again.
    pages_read_twice: bool,
}

/// Refuses a member that this core doesn't know, because leaving it out would hide that it does
/// nothing here.
pub fn only(value: &Value, known: &[&str], place: &str) -> Result<(), String> {
    let members = value.object();
    let members = members.ok_or_else(|| format!("{place} isn't an object"))?;
    for (name, _) in members {
        if known.contains(&name.as_str()) {
            continue;
        }
        if matches!(
            name.as_str(),
            "in_force" | "coverage" | "works" | "editions" | "shown"
        ) {
            return Err(format!(
                "{place}: '{name}' belongs to the profile law. A document or link has no period in force"
            ));
        }
        let name = one_line(name);
        return Err(format!("{place}: this core doesn't support '{name}'"));
    }
    Ok(())
}

fn paths(value: &Value, place: &(impl Display + ?Sized)) -> Result<Vec<String>, String> {
    let list = value.array().filter(|list| !list.is_empty());
    let list = list.ok_or_else(|| format!("{place} isn't a list of files"))?;
    let path = |path: &Value| path.text().map(str::to_string);
    let paths: Option<Vec<String>> = list.iter().map(path).collect();
    paths.ok_or_else(|| format!("{place} isn't a list of files"))
}

fn optional(value: &Value, key: &str, place: &str) -> Result<Option<String>, String> {
    let stated = value.get(key).map(|_| need_text(value, key, place));
    stated.transpose()
}

pub fn is_language(code: &str) -> bool {
    // What this core supports. BCP 47 allows longer tags, and tells programs to take at least this many.
    const LONGEST: usize = 35;
    let first = code.split('-').next().unwrap_or_default();
    let letters = first.bytes().all(|b| b.is_ascii_lowercase());
    let rest = code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let length = (2..=3).contains(&first.len()) && code.len() <= LONGEST;
    length && letters && rest && !code.ends_with('-')
}

/// Whether a code in a file, such as `en-GB`, is this language or a variant of it.
pub fn speaks(stated: &str, language: &str) -> bool {
    let (stated, language) = (stated.to_ascii_lowercase(), language.to_ascii_lowercase());
    let rest = stated.strip_prefix(&language);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

fn has_format(rendition: &str, format: Format) -> Option<bool> {
    match rendition {
        "xml" | "html" => Some(format == Format::Markup),
        "json" => Some(format == Format::Json),
        "pdf" => Some(format == Format::Pdf),
        "text" => Some(format == Format::Other),
        _ => None,
    }
}

fn load_snapshots(value: &Value, place: &(impl Display + ?Sized)) -> Result<Vec<Snapshot>, String> {
    let list = need_list(value, "snapshots", place)?.iter();
    let list = list.map(|files| paths(files, &format_args!("{place}: a snapshot")));
    let list: Result<Vec<_>, _> = list.map(|f| f.map(|files| Snapshot { files })).collect();
    match list? {
        list if list.is_empty() => Err(format!("{place} has no snapshot")),
        list => Ok(list),
    }
}

fn load_versions(stated: &Value, place: &str) -> Result<Vec<Version>, String> {
    let mut versions: Vec<Version> = Vec::new();
    // By language in lower case: each version so far, and every wider language that one of them is a variant of.
    let mut known: HashMap<String, Vec<usize>> = HashMap::new();
    let mut wider = HashSet::new();
    for version in need_list(stated, "versions", place)? {
        only(version, &["language", "rendition", "snapshots"], place)?;
        let language = need_text(version, "language", place)?;
        let shown = one_line(&language);
        if !is_language(&language) {
            return Err(format!(
                "{place}: '{shown}' isn't a language code such as en"
            ));
        }
        let rendition = optional(version, "rendition", place)?;
        if let Some(own) = &rendition
            && has_format(own, Format::Other).is_none()
        {
            let own = one_line(own);
            return Err(format!(
                "{place}: this core knows the renditions xml, html, json, pdf and text, not '{own}'"
            ));
        }
        let plain = language.to_ascii_lowercase();
        let above: Vec<&str> = plain
            .match_indices('-')
            .map(|(at, _)| &plain[..at])
            .collect();
        // `en` beside `en-GB` would make it a matter of chance which of the two answers.
        let related = wider.contains(&plain) || above.iter().any(|own| known.contains_key(*own));
        let same = known.get(&plain).into_iter().flatten();
        let clash = same.map(|at| &versions[*at]).any(|other| {
            other.language.as_ref() != Some(&language)
                || rendition.is_none()
                || other.rendition.is_none()
                || rendition == other.rendition
        });
        if related || clash {
            return Err(format!(
                "{place}: the language {shown} is there twice, without a 'rendition' that tells the two apart"
            ));
        }
        wider.extend(above.into_iter().map(str::to_string));
        known.entry(plain).or_default().push(versions.len());
        versions.push(Version {
            snapshots: load_snapshots(version, &format_args!("{place} {shown}"))?,
            language: Some(language),
            rendition,
        });
    }
    match versions.is_empty() {
        true => Err(format!("{place} has no version")),
        false => Ok(versions),
    }
}

fn load_application(stated: &Value, place: &str) -> Result<Application, String> {
    let place = format!("{place}: 'application'");
    only(stated, &["first_day", "note"], &place)?;
    let note = need_text(stated, "note", &place)?;
    let shape = "has a 'first_day' that is \"unknown\" or a list of {from, as_written, condition}";
    let days = match stated.get("first_day") {
        Some(Value::String(word)) if word == "unknown" => Vec::new(),
        Some(Value::Array(days)) if !days.is_empty() => {
            let mut all = Vec::new();
            for day in days {
                only(day, &["from", "as_written", "condition"], &place)?;
                let from = need_text(day, "from", &place)?;
                let as_written = need_text(day, "as_written", &place)?;
                if !is_day(&from) || day_of(&as_written).is_some_and(|own| own != from) {
                    let from = one_line(&from);
                    return Err(format!(
                        "{place}: {from} isn't the day written as YYYY-MM-DD"
                    ));
                }
                let condition = need_text(day, "condition", &place)?;
                all.push(FirstDay {
                    from,
                    as_written,
                    condition,
                });
            }
            all
        }
        _ => return Err(format!("{place} {shape}")),
    };
    Ok(Application { note, days })
}

fn load_document(stated: &Value, profile: Profile) -> Result<Document, String> {
    let id = need_text(stated, "id", "Source.toml")?;
    let place = format!("Source.toml, {}", one_line(&id));
    let kind = need_text(stated, "kind", &place)?;
    if profile == Profile::Relation {
        only(stated, &["id", "kind", "register", "snapshots"], &place)?;
        let version = Version {
            language: None,
            rendition: None,
            snapshots: load_snapshots(stated, &place)?,
        };
        return Ok(Document {
            id,
            kind,
            edition: None,
            register: optional(stated, "register", &place)?,
            named_by_us: false,
            application: None,
            versions: vec![version],
        });
    }
    let known = [
        "id",
        "kind",
        "edition",
        "id_given_by",
        "application",
        "versions",
    ];
    only(stated, &known, &place)?;
    let named_by_us = match optional(stated, "id_given_by", &place)?.as_deref() {
        None | Some("publisher") => false,
        Some("this_source") => true,
        Some(_) => {
            return Err(format!(
                "{place}: 'id_given_by' is publisher or this_source"
            ));
        }
    };
    let application = stated.get("application");
    Ok(Document {
        edition: optional(stated, "edition", &place)?,
        register: None,
        named_by_us,
        application: application
            .map(|stated| load_application(stated, &place))
            .transpose()?,
        versions: load_versions(stated, &place)?,
        id,
        kind,
    })
}

/// The works, documents or sets of links that this profile has, checked without their files.
pub fn check_contents(facts: &Value) -> Result<(), String> {
    match profile(facts)? {
        None => load_works(facts).map(drop),
        Some(profile) => load_contents(facts, profile).map(drop),
    }
}

pub(crate) fn load_contents(
    facts: &Value,
    profile: Profile,
) -> Result<(Vec<Document>, Vec<String>), String> {
    let group = match profile {
        Profile::Document => "documents",
        Profile::Relation => "link_sets",
    };
    let known = [
        "package",
        "profile",
        "jurisdiction",
        "register",
        "rights",
        "lists",
        group,
    ];
    only(facts, &known, "Source.toml")?;
    let mut documents: Vec<Document> = Vec::new();
    let mut known: HashMap<(String, String), HashSet<Option<String>>> = HashMap::new();
    for stated in need_list(facts, group, "Source.toml")? {
        let own = load_document(stated, profile)?;
        let same = known.entry((own.id.clone(), own.kind.clone())).or_default();
        let unclear = own.edition.is_none() && !same.is_empty() || same.contains(&None);
        if unclear || !same.insert(own.edition.clone()) {
            return Err(format!(
                "Source.toml, {}: this kind and id are there twice, without an 'edition' that tells the two apart",
                one_line(&own.id)
            ));
        }
        documents.push(own);
    }
    // Otherwise one publisher would be named for a link that another one made.
    let unnamed = documents.iter().find(|own| own.register.is_none());
    if let (Profile::Relation, Some(own), 2..) = (profile, unnamed, documents.len()) {
        return Err(format!(
            "Source.toml, {}: with more than one set of links, each needs its own 'register'",
            one_line(&own.id)
        ));
    }
    let lists = match facts.get("lists") {
        Some(lists) if profile == Profile::Document => paths(lists, "Source.toml: 'lists'")?,
        Some(_) => return Err("Source.toml: 'lists' is only for documents".into()),
        None => Vec::new(),
    };
    Ok((documents, lists))
}

impl Records {
    /// Reads every file once, and refuses the whole Source when one was damaged, belongs to
    /// nothing or contradicts what `Source.toml` says about it.
    pub(crate) fn open(
        settings: &Inputs,
        facts: Value,
        profile: Profile,
        readers: &Readers,
        config: Option<&Value>,
    ) -> Result<Self, String> {
        check_package(&facts)?;
        check_rights(&facts)?;
        let (documents, lists) = load_contents(&facts, profile)?;
        if let Some(config) = config {
            crate::document::check_ids(config, &documents)?;
        }
        let inputs = settings.checked(readers)?;
        check_provenance(&facts, &inputs)?;
        refuse(frozen_problems(&inputs)?)?;
        if let Some(config) = config {
            crate::document::check_titles(config, &documents, |path| inputs.get(path))?;
        }

        let mut source = Records {
            inputs,
            facts,
            profile,
            documents,
            lists,
            files: BTreeMap::new(),
            paired_xml: config.is_some(),
            pages_read_twice: readers.page.is_some(),
        };
        let recorded = source.inputs.recorded()?;
        refuse(Self::misplaced(&source.documents, &source.lists, recorded))?;
        let expected: HashMap<_, _> = source
            .documents
            .iter()
            .filter(|_| config.is_some())
            .flat_map(|doc| {
                doc.versions
                    .iter()
                    .flat_map(|v| &v.snapshots)
                    .flat_map(|s| &s.files)
                    .map(move |path| (path, doc.id.as_str()))
            })
            .collect();
        let mut findings = Vec::new();
        for (path, row) in recorded {
            let data = source.inputs.bytes(path)?;
            let shown = one_line(path);
            let retrieved_at = row.retrieved_at.clone();
            let at = retrieved_at.as_ref().map(|at| {
                instant(&at.replace('Z', "+00:00")).ok_or(format!(
                    "inputs/retrieval.toml: {shown} has no retrieved_at written as YYYY-MM-DDTHH:MM:SSZ"
                ))
            });
            let read = match config {
                Some(config) => {
                    crate::document::read_for(config, &data, expected.get(path).copied())
                }
                None => (readers.records)(&data),
            }
            .map_err(|error| format!("{shown}: {}", one_line(&error)))?;
            if let Ok(records) = &read {
                let page = readers.page.as_deref();
                findings.extend(unproven(path, &data, records, profile, page)?);
            }
            let held = Held {
                url: row.url.clone(),
                retrieved_at,
                at: at.transpose()?,
                sha256: row.sha256.clone(),
                format: Format::of(&data),
                data,
                read: read.map_err(|error| one_line(&error.to_string())),
                path: path.clone(),
                digests: RefCell::default(),
            };
            source.files.insert(path.clone(), held);
        }
        refuse(findings)?;
        refuse(source.contradictions())?;
        Ok(source)
    }

    /// Files that no document names, that more than one version names, or that aren't recorded.
    pub(crate) fn misplaced(
        documents: &[Document],
        lists: &[String],
        recorded: &BTreeMap<String, Row>,
    ) -> Vec<Finding> {
        let mut findings: Vec<Finding> = Vec::new();
        let mut owner: BTreeMap<&str, usize> = BTreeMap::new();
        let mut digests: BTreeMap<&str, (usize, &str)> = BTreeMap::new();
        for (number, version) in documents.iter().flat_map(|doc| &doc.versions).enumerate() {
            for path in version.snapshots.iter().flat_map(|own| &own.files) {
                let Some(row) = recorded.get(path) else {
                    findings.push(("not_in_retrieval_record", one_line(path)));
                    continue;
                };
                if *owner.entry(path).or_insert(number) != number {
                    findings.push(("file_in_two_versions", one_line(path)));
                }
                let (first, other) = digests.entry(&row.sha256).or_insert((number, path));
                if *first != number && *other != path {
                    let both = format!("{}\t{}", one_line(other), one_line(path));
                    findings.push(("same_bytes_in_two_versions", both));
                }
            }
        }
        for path in lists {
            if !recorded.contains_key(path) {
                findings.push(("not_in_retrieval_record", one_line(path)));
            }
        }
        let loose = |path: &&String| !owner.contains_key(path.as_str()) && !lists.contains(path);
        let loose = recorded.keys().filter(loose);
        findings.extend(loose.map(|path| ("file_in_no_document", one_line(path))));
        findings
    }

    pub fn versions<'a>(&'a self) -> impl Iterator<Item = (&'a Document, &'a Version)> {
        let own = |document: &'a Document| {
            let versions = document.versions.iter();
            versions.map(move |version| (document, version))
        };
        self.documents.iter().flat_map(own)
    }

    pub fn held<'a>(&'a self, snapshot: &'a Snapshot) -> impl Iterator<Item = &'a Held> {
        snapshot.files.iter().map(|path| &self.files[path])
    }

    /// The file with the text, or else the first one that can't be read.
    pub fn content<'a>(&'a self, snapshot: &'a Snapshot) -> Option<&'a Held> {
        let read = self.held(snapshot).find(|held| held.text().is_some());
        read.or_else(|| self.held(snapshot).find(|held| held.is_content()))
    }

    /// The rows that name this file, each with the file it's in: those of the publisher's lists,
    /// and the facts beside a text.
    pub fn rows_about<'a>(&'a self, path: &'a str) -> impl Iterator<Item = (&'a Held, &'a Record)> {
        let rows = self.files.values().flat_map(|held| {
            let rows = held.read.iter().flatten();
            rows.map(move |row| (held, row))
        });
        rows.filter(|(_, row)| {
            let file = row.file.as_ref().map(|file| file.value.clone());
            file.is_some() && names(&file, path)
        })
    }

    /// The file's own record and the rows that name the file, each with the file that states it.
    pub fn said_about<'a>(
        &'a self,
        held: &'a Held,
    ) -> impl Iterator<Item = (&'a Held, &'a Record)> {
        let own = held.record().map(|record| (held, record));
        own.into_iter().chain(self.rows_about(&held.path))
    }

    /// What bears out something that `Source.toml` says about a file.
    fn rests_on(&self, held: &Held, says: impl Fn(&Record) -> bool) -> Support {
        match held.record().is_some_and(&says) {
            true => Support::File,
            false if self.rows_about(&held.path).any(|(_, row)| says(row)) => Support::Publisher,
            false => Support::Manifest,
        }
    }

    pub fn language_rests_on(&self, held: &Held, language: &str) -> Support {
        self.rests_on(held, |record| {
            let stated = record.language.as_ref();
            stated.is_some_and(|stated| speaks(&stated.value, language))
        })
    }

    pub fn id_rests_on(&self, held: &Held) -> Support {
        self.rests_on(held, |record| record.id.is_some())
    }

    pub fn edition_rests_on(&self, held: &Held) -> Support {
        self.rests_on(held, |record| record.edition.is_some())
    }

    fn contradictions(&self) -> Vec<Finding> {
        let mut findings: Vec<Finding> = Vec::new();
        for path in &self.lists {
            if let Err(error) = &self.files[path].read {
                let detail = format!("{}\t{error}", one_line(path));
                findings.push(("publisher_list_unreadable", detail));
            }
        }
        for held in self.files.values() {
            findings.extend(self.other_digest(held));
        }
        for document in &self.documents {
            findings.extend(self.first_days(document));
        }
        for (document, version) in self.versions() {
            let name = self.name_of(document, version);
            for snapshot in &version.snapshots {
                for held in self.held(snapshot) {
                    findings.extend(self.contradicts(document, version, held));
                }
                if self.profile == Profile::Relation {
                    continue;
                }
                let texts = self.held(snapshot).filter(|held| held.text().is_some());
                if texts.count() > 1 {
                    findings.push(("snapshot_with_two_texts", name.clone()));
                }
                let mut held = self.held(snapshot);
                let alone = held.all(|held| self.id_rests_on(held) == Support::Manifest);
                if alone && !document.named_by_us {
                    let mut detail = name.clone();
                    for held in self.held(snapshot) {
                        if let Err(error) = &held.read {
                            detail += &format!("\t{}: {error}", one_line(&held.path));
                        }
                    }
                    findings.push(("document_not_named_by_publisher", detail));
                }
            }
            let times: Vec<_> = version.snapshots.iter().map(|s| self.seen(s).0).collect();
            if times.len() > 1 && times.contains(&None) {
                findings.push(("snapshot_without_a_time", name.clone()));
            }
            if times.windows(2).any(|pair| pair[0] >= pair[1]) {
                findings.push(("snapshots_not_oldest_first", name));
            }
        }
        findings.sort();
        findings.dedup();
        findings
    }

    /// Whether the publisher states another digest for a file, or one this core can't check.
    fn other_digest(&self, held: &Held) -> Option<Finding> {
        let path = one_line(&held.path);
        let rows = self.rows_about(&held.path);
        for stated in rows.filter_map(|(_, row)| row.digest.as_ref()) {
            let own = match stated.value.len() {
                64 => sha256(&held.data),
                128 => sha512(&held.data),
                _ => return Some(("unsupported_digest", path)),
            };
            if own != stated.value.to_ascii_lowercase() {
                self.inputs
                    .diagnostics
                    .record(crate::diagnostics::Issue::PublisherDigest(&held.path));
                return Some(("publisher_digest_mismatch", path));
            }
        }
        None
    }

    /// Whether `Source.toml` gives exactly the first days that the document's files state.
    fn first_days(&self, document: &Document) -> Vec<Finding> {
        let snapshots = document.versions.iter().flat_map(|own| &own.snapshots);
        let held = snapshots.flat_map(|own| self.held(own));
        let stated: BTreeSet<(&str, &str)> = held
            .filter_map(Held::record)
            .flat_map(|record| &record.applies)
            .map(|own| (&*own.from.value, &*own.condition.value))
            .collect();
        let days = document.application.iter().flat_map(|own| &own.days);
        let ours: BTreeSet<_> = days
            .map(|own| (&*own.as_written, &*own.condition))
            .collect();
        let name = one_line(&format!("{} {}", document.kind, document.id));
        let mut findings = Vec::new();
        if stated.difference(&ours).next().is_some() {
            findings.push(("first_day_left_out", name.clone()));
        }
        if ours.difference(&stated).next().is_some() {
            findings.push(("first_day_not_in_file", name));
        }
        findings
    }

    fn contradicts(&self, document: &Document, version: &Version, held: &Held) -> Vec<Finding> {
        let mut findings: Vec<Finding> = Vec::new();
        let path = one_line(&held.path);
        let records = match &held.read {
            Ok(records) => &records[..],
            // A link that isn't read would pass for one that isn't there.
            Err(error) if self.profile == Profile::Relation => {
                findings.push(("link_set_unreadable", format!("{path}\t{error}")));
                &[]
            }
            Err(_) => &[],
        };
        let mut found = |code| findings.push((code, path.clone()));
        if held.read.is_ok() && records.len() != 1 {
            found("file_without_one_record");
        }
        let differs = |stated: &Option<Stated>, own: &str| {
            let stated = stated.as_ref();
            stated.is_some_and(|stated| stated.value != own)
        };
        let edition = document.edition.as_deref().unwrap_or_default();
        for record in records {
            if self.profile == Profile::Relation
                && held.path.ends_with(".WTI")
                && record.id.is_none()
            {
                found("file_without_identifier");
            }
            if differs(&record.id, &document.id) {
                found("file_names_another_document");
            }
            if differs(&record.kind, &document.kind) {
                found("file_names_another_kind");
            }
            if differs(&record.edition, edition) {
                found("file_names_another_edition");
            }
            let links = Record {
                id: record.id.clone(),
                kind: record.kind.clone(),
                unread: record.unread.clone(),
                links: record.links.clone(),
                ..Record::default()
            };
            if self.profile == Profile::Relation && links != *record {
                found("only_links_in_a_relation");
            }
        }
        let Some(language) = &version.language else {
            return findings;
        };
        let other = |record: &Record| {
            let stated = record.language.as_ref();
            stated.is_some_and(|stated| !speaks(&stated.value, language))
        };
        if records.iter().any(other) {
            found("file_in_another_language");
        }
        for (_, row) in self.rows_about(&held.path) {
            if differs(&row.id, &document.id)
                || differs(&row.kind, &document.kind)
                || differs(&row.edition, edition)
            {
                found("file_listed_for_another_document");
            }
            if other(row) {
                found("file_listed_for_another_language");
            }
        }
        if !held.is_content() {
            return findings;
        }
        let rendition = version.rendition.as_deref();
        if rendition.is_some_and(|own| has_format(own, held.format) == Some(false)) {
            found("file_is_another_rendition");
        }
        // With one language or edition nothing can be swapped for another.
        let alone = Support::Manifest;
        if document.languages().len() > 1 && self.language_rests_on(held, language) == alone {
            found("language_not_shown");
        }
        let same = |other: &&Document| other.id == document.id && other.kind == document.kind;
        let editions = self.documents.iter().filter(same).count();
        if editions > 1 && self.edition_rests_on(held) == alone {
            found("edition_not_shown");
        }
        findings
    }

    /// When the last file of a snapshot came in: by then all of it had been served. `None` when
    /// that wasn't recorded for each of them.
    pub fn seen<'a>(&'a self, snapshot: &'a Snapshot) -> (Option<Instant>, Option<&'a str>) {
        let times = |held: &'a Held| Some((held.at?, held.retrieved_at.as_deref()?));
        let times: Option<Vec<_>> = self.held(snapshot).map(times).collect();
        match times.unwrap_or_default().into_iter().max() {
            Some((at, written)) => (Some(at), Some(written)),
            None => (None, None),
        }
    }

    pub fn name_of(&self, document: &Document, version: &Version) -> String {
        let mut name = format!("{} {}", document.kind, document.id);
        let parts = [&document.edition, &version.language, &version.rendition];
        for part in parts.into_iter().flatten() {
            name += &format!(" {part}");
        }
        one_line(&name)
    }

    /// What the newest things held say about a document in one language, and what that rests on.
    /// The last part is where a file marks the document as withdrawn or replaced.
    pub fn status<'a>(
        &'a self,
        document: &Document,
        version: &'a Version,
    ) -> (&'static str, &'static str, Option<(&'a Held, &'a Stated)>) {
        let snapshot = version.newest();
        let mut own = self.held(snapshot).filter_map(|held| {
            let (mark, stated) = held.record()?.mark.as_ref()?;
            Some((*mark, (held, stated)))
        });
        let own = own.next();
        let content = |snapshot: &Snapshot| self.content(snapshot).is_some();
        let (has_text, had_text) = (content(snapshot), version.snapshots.iter().any(content));
        let entries = self.lists.iter().flat_map(|path| {
            let held = &self.files[path];
            let rows = held.read.as_deref().unwrap_or_default().iter();
            rows.map(move |row| (held, row))
        });
        let about = |row: &Record| {
            let is = |stated: &Option<Stated>, own: &str| {
                stated.as_ref().is_none_or(|stated| stated.value == own)
            };
            let edition = document.edition.as_deref().unwrap_or_default();
            let language = version.language.as_deref().unwrap_or_default();
            let spoken = row.language.as_ref();
            row.id.is_some()
                && is(&row.id, &document.id)
                && is(&row.kind, &document.kind)
                && is(&row.edition, edition)
                && spoken.is_none_or(|spoken| speaks(&spoken.value, language))
        };
        let entry = entries
            .filter(|(_, row)| about(row))
            .max_by_key(|(held, row)| (held.at, row.mark.is_some()));
        // A list from before the document says nothing about it, but a text that was taken back
        // stays so until the publisher serves one again. A list without a time may be the newest.
        let seen = self.seen(snapshot).0;
        let entry = entry.filter(|(held, row)| match row.mark {
            Some(_) => !has_text || held.at.is_none() || held.at >= seen,
            None => held.at >= seen,
        });
        let listed = entry.is_some();
        let entry = entry.and_then(|(held, row)| {
            let (mark, stated) = row.mark.as_ref()?;
            Some((*mark, (held, stated)))
        });
        let name = |mark| match mark {
            Mark::Replaced => "replaced",
            Mark::Withdrawn => "withdrawn",
        };
        match (own, entry, has_text) {
            (Some((mark, at)), _, _) => (name(mark), "document", Some(at)),
            (None, Some((mark, at)), _) => (name(mark), "publisher_list", Some(at)),
            (None, None, true) => ("published", "document", None),
            (None, None, false) if had_text => ("text_removed", "older_snapshot", None),
            (None, None, false) if listed => ("no_text_held", "publisher_list", None),
            (None, None, false) => ("no_text_held", "document_without_reason", None),
        }
    }

    pub fn taken_back(status: &str) -> bool {
        matches!(status, "withdrawn" | "replaced" | "text_removed")
    }

    /// Why nothing confirms the places in a file, `None` when something does.
    pub fn unconfirmed(&self, held: &Held) -> Option<&'static str> {
        let record = held.record()?;
        let places = record.text.is_some() || !record.links.is_empty();
        match held.format {
            Format::Other if places => {
                Some("this core confirms where a passage starts and ends only in XML, JSON and PDF")
            }
            _ if held.on_pages() && !self.pages_read_twice => {
                Some("nothing read the pages a second time: set `readers.page` in main.rs")
            }
            _ => None,
        }
    }

    /// Every part of a snapshot that was seen and not read, with the file that holds it.
    pub fn unread<'a>(
        &'a self,
        snapshot: &'a Snapshot,
    ) -> Vec<(&'a Held, String, Option<&'a Place>)> {
        let mut parts = Vec::new();
        for held in self.held(snapshot) {
            match &held.read {
                Err(why) => parts.push((held, format!("the whole file: {why}"), None)),
                Ok(records) => {
                    for part in records.iter().flat_map(|record| &record.unread) {
                        parts.push((held, part.what.clone(), part.at.as_ref()));
                    }
                }
            }
        }
        parts
    }
}

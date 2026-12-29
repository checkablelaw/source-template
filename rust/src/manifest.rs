//! `Source.toml`: which keys it has, and the facts and reader it stands for.

use crate::conf::Settings;
use crate::inputs::{only_new_files, read_file};
use crate::json::{Json, JsonKind, Value, object};
use crate::records::check_contents;
use crate::source::{check_package, check_rights, evidence_state, one_line};
use crate::tree::parse;
use std::path::{Component, Path};

mod datasets;
pub(crate) use datasets::dataset_manifest;

/// What a key holds. A list of keys has the order in which `source.json` gives them, whatever the
/// order in the file.
enum Shape {
    Text,
    Flag,
    Whole,
    Texts,
    /// Lists of texts in a list.
    TextLists,
    Table(Keys),
    Tables(Keys),
    /// One word, or tables.
    WordOr(Keys),
    /// `null` in `source.json` when it's left out: not known. It never proves anything.
    Open(&'static Shape),
}

type Keys = &'static [(&'static str, Shape)];

use Shape::{Flag, Open, Table, Tables, Text, TextLists, Texts, Whole, WordOr};

const DAYS: Keys = &[("from", Text), ("until", Text)];
const WORD: Keys = &[("statement", Text), ("source", Text), ("checked_on", Text)];
const PLACE: Keys = &[("element", Text), ("in", Texts)];
const UNIT: Keys = &[("element", Text), ("in", Texts), ("number", Texts)];
const AGAIN: Keys = &[("element", Text), ("number", Texts)];
const MARKS: Keys = &[
    ("attribute", Text),
    ("current", Texts),
    ("not_yet_in_force", Texts),
    ("repealed", Texts),
];

const PACKAGE: Keys = &[
    ("name", Text),
    ("version", Text),
    ("profile", Text),
    ("jurisdiction", Text),
    ("language", Text),
    ("register", Text),
];
const RIGHTS: Keys = &[
    ("retain", Text),
    ("redistribute", Text),
    ("attribution", Text),
    (
        "evidence",
        Tables(&[
            ("statement", Text),
            ("source", Text),
            ("checked_on", Text),
            ("attribution", Text),
            ("reviewed", Flag),
            ("reviewed_by", Text),
            ("decided_by", Text),
            ("decided_on", Text),
        ]),
    ),
];
const READER: Keys = &[
    (
        "relation",
        Table(&[
            ("format", Text),
            ("root", Text),
            ("from", Text),
            ("unread", Tables(&[("path", Text), ("what", Text)])),
            (
                "link",
                Tables(&[
                    ("path", Text),
                    ("to", Text),
                    (
                        "reference",
                        Table(&[
                            ("element", Text),
                            ("attribute", Text),
                            ("scheme", Text),
                            ("prefix", Text),
                        ]),
                    ),
                    ("fields", Table(&[("first", Text), ("rest", Texts)])),
                ]),
            ),
            ("context", Text),
            ("number", Text),
            ("kind", Text),
            ("part", Text),
            ("removed", Text),
            ("parents", Text),
            ("suffix", Text),
            ("children", Text),
            ("decisions", Text),
            ("id", Text),
            ("status", Text),
            ("accepted", Text),
            ("prefix", Text),
            ("refuse_next_page", Flag),
        ]),
    ),
    (
        "document",
        Table(&[
            ("metadata", Text),
            ("embedded", Texts),
            ("id", Text),
            ("id_url", Text),
            ("kind", Text),
            ("scheme", Text),
            ("language", Text),
            ("allow_missing_language", Flag),
            ("published_on", Text),
            ("signed_on", Text),
            ("concluded_on", Text),
            ("links", Texts),
            ("issued_on", Text),
            ("text", Texts),
            ("other", Texts),
            ("kinds", Texts),
            (
                "refuse",
                Table(&[("ids", Texts), ("title", Text), ("title_phrases", Texts)]),
            ),
            ("annex", Texts),
            ("ignore", Texts),
            ("quoted", Texts),
            ("commencement", Texts),
            ("signal_inline", Texts),
            ("phrases", Texts),
            (
                "signal",
                Tables(&[("path", Text), ("phrases", Texts), ("ordered", TextLists)]),
            ),
            (
                "passage",
                Tables(&[
                    ("path", Text),
                    ("number", Text),
                    ("unnumbered", Table(&[("heading", Text), ("label", Text)])),
                    ("prefix", Text),
                    ("optional", Flag),
                    ("lowercase", Flag),
                    ("parent", Flag),
                    ("language_in", Text),
                    ("inline", Text),
                ]),
            ),
        ]),
    ),
    ("article_looks_like", Texts),
    ("unit", Text),
    (
        "article_span",
        Table(&[("content", Texts), ("metadata", Text)]),
    ),
    (
        "programs",
        Table(&[
            ("edition", Texts),
            ("list", Texts),
            ("parts", Texts),
            ("digests", Texts),
            ("inputs", Texts),
            ("records", Texts),
        ]),
    ),
    (
        "edition",
        Table(&[
            ("format", Text),
            ("root", Text),
            ("work", Text),
            ("edition", Text),
            ("path", Text),
            ("article", Table(UNIT)),
            ("paragraph", Table(UNIT)),
            ("texts", Tables(PLACE)),
            (
                "effective_from",
                Table(&[("attribute", Text), ("paragraphs", Text)]),
            ),
            (
                "headings",
                Table(&[
                    ("element", Text),
                    ("label", Text),
                    ("number", Text),
                    ("title", Text),
                ]),
            ),
            (
                "references",
                Table(&[
                    ("elements", Texts),
                    ("attribute", Text),
                    ("prefix", Text),
                    ("works", Texts),
                    ("except", Texts),
                ]),
            ),
            (
                "retroactive_amendments",
                Table(&[
                    ("metadata", Text),
                    ("element", Text),
                    ("back_to", Text),
                    ("date", Text),
                    ("value", Text),
                    ("scope", Text),
                    ("notice", Text),
                    ("editorial", Text),
                    ("paragraph", Text),
                    ("number", Text),
                    ("paragraphs", Text),
                ]),
            ),
            ("status", Table(MARKS)),
            ("skip", Texts),
            ("other", WordOr(PLACE)),
        ]),
    ),
    (
        "second",
        Table(&[
            ("check_coverage", Flag),
            ("article", Table(AGAIN)),
            ("paragraph", Table(AGAIN)),
            ("status", Table(MARKS)),
            ("no_law", Texts),
            ("skip", Texts),
        ]),
    ),
    (
        "list",
        Table(&[
            ("row", Table(PLACE)),
            ("work", Text),
            ("edition", Text),
            ("from", Text),
            ("until", Text),
            ("file", Text),
            ("address", Text),
            ("sha512", Text),
            ("size", Text),
            ("zip_members", Text),
            (
                "withdrawn",
                Table(&[("at", Text), ("yes", Texts), ("no", Texts)]),
            ),
            ("other", WordOr(PLACE)),
        ]),
    ),
];
const EDITION: Keys = &[
    ("edition", Text),
    ("publication_status", Text),
    ("in_force", Table(DAYS)),
    ("shown", Open(&Table(DAYS))),
    ("registered_at", Open(&Text)),
    ("held", Flag),
    (
        "withdrawn",
        Table(&[("how", Text), ("last_seen_generated_at", Open(&Text))]),
    ),
    (
        "file",
        Table(&[
            ("path", Text),
            ("publisher_sha512", Open(&Text)),
            ("rebuilt_zip", Text),
        ]),
    ),
    (
        "observations",
        Tables(&[
            ("observed_at", Text),
            ("origin", Text),
            ("url", Text),
            ("member", Open(&Text)),
            ("catalogue_item", Text),
            (
                "derived_address",
                Table(&[
                    ("address", Text),
                    ("pattern", Text),
                    ("identifier", Text),
                    ("date", Text),
                    ("edition", Text),
                    ("listed_in", Text),
                ]),
            ),
            ("verified", Flag),
            ("manifest", Text),
            (
                "file",
                Table(&[("path", Text), ("size", Whole), ("sha256", Text)]),
            ),
        ]),
    ),
];
const WORK: Keys = &[
    ("work", Text),
    ("title", Text),
    (
        "publisher_manifest",
        Table(&[
            ("path", Text),
            ("url", Text),
            ("generated_at", Text),
            ("generated_at_basis", Text),
            ("shown_in", Text),
            ("retrieved", Text),
            ("cursor", Table(&[("generated_at", Text), ("etag", Text)])),
        ]),
    ),
    ("digest_list", Table(&[("path", Text), ("url", Text)])),
    ("address_pattern", Text),
    ("coverage", Table(DAYS)),
    ("register_live_from", Text),
    ("register_live_from_basis", Text),
    ("open_end", Table(WORD)),
    (
        "stated_end",
        Table(&[
            ("day", Text),
            ("statement", Text),
            ("source", Text),
            ("checked_on", Text),
        ]),
    ),
    ("editions", Tables(EDITION)),
];
const DOCUMENT: Keys = &[
    ("id", Text),
    ("kind", Text),
    ("edition", Text),
    ("id_given_by", Text),
    (
        "application",
        Table(&[
            (
                "first_day",
                WordOr(&[("from", Text), ("as_written", Text), ("condition", Text)]),
            ),
            ("note", Text),
        ]),
    ),
    (
        "versions",
        Tables(&[
            ("language", Text),
            ("rendition", Text),
            ("snapshots", TextLists),
        ]),
    ),
];
const LINK_SET: Keys = &[
    ("id", Text),
    ("kind", Text),
    ("register", Text),
    ("snapshots", TextLists),
];
const SOURCE: Keys = &[
    ("generate_provenance", Flag),
    ("lists", Texts),
    ("package", Table(PACKAGE)),
    ("rights", Table(RIGHTS)),
    ("reader", Table(READER)),
    ("works", Tables(WORK)),
    ("documents", Tables(DOCUMENT)),
    ("link_sets", Tables(LINK_SET)),
];
const FILES: Keys = &[(
    "files",
    Tables(&[
        ("path", Text),
        ("url", Text),
        ("retrieved_at", Text),
        ("bytes", Whole),
        ("sha256", Text),
        ("redirected_from", Text),
        ("official_status", Text),
        ("official_status_in", Text),
        ("http_status", Whole),
        ("etag", Text),
        ("last_modified", Text),
    ]),
)];
const WORKSPACE: Keys = &[("workspace", Table(&[("members", Texts)]))];

/// Why a `Source.toml` is refused.
#[derive(Debug, PartialEq, Eq)]
pub struct Fault {
    pub code: &'static str,
    /// The byte in the file, when one place is wrong.
    pub at: Option<usize>,
    /// A name from the tables above, and never one from the file.
    pub field: Option<String>,
    /// For the maker, on one line. It can quote the file.
    pub says: String,
}

impl Fault {
    /// For the maker, with the line in this file.
    pub fn line(&self, name: &str, data: &[u8]) -> String {
        let name = one_line(name);
        match line_at(self.at, data) {
            Some(line) => format!("{}\t{name}, line {line}\t{}", self.code, self.says),
            None => format!("{}\t{name}\t{}", self.code, self.says),
        }
    }

    /// For a machine, without a word of the file.
    pub fn json(&self, data: &[u8]) -> Value {
        object([
            ("code", self.code.into()),
            ("line", line_at(self.at, data).into()),
            ("field", self.field.clone().into()),
        ])
    }
}

fn line_at(at: Option<usize>, data: &[u8]) -> Option<usize> {
    let before = &data[..at?.min(data.len())];
    Some(before.iter().filter(|b| **b == b'\n').count() + 1)
}

/// What a `Source.toml` stands for, with no key that this core doesn't know.
#[derive(Debug, Clone)]
pub struct Manifest {
    pub generate_provenance: bool,
    /// As `source.json` has it.
    pub facts: Value,
    /// `None` when the maker supplies a compiled reader.
    pub reader: Option<Value>,
}

/// The members of a workspace, `None` for the `Source.toml` of a package.
pub fn members(source: &Json) -> Result<Option<Vec<String>>, Vec<Fault>> {
    let Some(workspace) = source.get("workspace") else {
        return Ok(None);
    };
    let mut faults = Vec::new();
    check(source, WORKSPACE, "", &mut faults);
    // A package and a workspace in one file is one mistake, whatever number of tables it has.
    faults.truncate(1);
    let stated = workspace.get("members").map(Json::items);
    let members = stated.unwrap_or_default().iter().filter_map(Json::text);
    let members: Vec<String> = members.map(str::to_string).collect();
    match faults.is_empty() {
        true => Ok(Some(members)),
        false => Err(faults),
    }
}

/// The rows of `inputs/retrieval.toml`.
pub fn rows(source: Json, name: &str) -> Result<Vec<Value>, String> {
    let mut faults = Vec::new();
    check(&source, FILES, "", &mut faults);
    match faults.first() {
        Some(fault) => Err(format!("{name}: {}", fault.says)),
        None => {
            let files = Value::from(source).get("files").cloned();
            let files = files.ok_or(format!("{name} has no [[files]]"))?;
            Ok(files.array().unwrap_or_default().to_vec())
        }
    }
}

impl Manifest {
    pub fn new(source: Json) -> Result<Self, Vec<Fault>> {
        let mut faults = Vec::new();
        check(&source, SOURCE, "", &mut faults);
        if !faults.is_empty() {
            return Err(faults);
        }
        Self::from_checked(source.into())
    }

    fn from_checked(source: Value) -> Result<Self, Vec<Fault>> {
        let mut source = arranged(source, &Table(SOURCE));
        let mut take = |key| match &mut source {
            Value::Object(members) => {
                let at = members.iter().position(|(own, _)| own == key)?;
                Some(members.remove(at).1)
            }
            _ => None,
        };
        let mut facts = object([]);
        let mut package = object([]);
        if let Some(Value::Object(stated)) = take("package") {
            let (own, header): (Vec<_>, Vec<_>) = stated
                .into_iter()
                .partition(|(key, _)| key == "name" || key == "version");
            package = Value::Object(own);
            facts.set("package", package.clone());
            header
                .into_iter()
                .for_each(|(key, own)| facts.set(&key, own));
        }
        let reader = take("reader");
        for key in ["rights", "lists", "works", "documents", "link_sets"] {
            if let Some(own) = take(key) {
                facts.set(key, own);
            }
        }
        if package.object().is_none_or(<[_]>::is_empty) {
            let says = "there is no [package] with a name and a version".into();
            return Err(vec![fault("wrong_package", None, "", says)]);
        }
        let generate_provenance = take("generate_provenance") == Some(Value::Bool(true));
        Ok(Manifest {
            facts,
            reader,
            generate_provenance,
        })
    }

    /// Described law readers and external programs share the same settings.
    pub fn settings(&self) -> Result<Option<Settings>, String> {
        let law = self
            .facts
            .get("profile")
            .is_none_or(|own| own.text() == Some("law"));
        match (&self.reader, law) {
            (Some(own), _) if own.get("relation").is_some() => {
                if self.facts.get("profile").and_then(Value::text) != Some("relation")
                    || own.object().unwrap().len() != 1
                {
                    return Err(
                        "[reader.relation] requires profile relation and no other reader".into(),
                    );
                }
                crate::relation::check(own.get("relation").unwrap())?;
                Ok(None)
            }
            (Some(own), _) if own.get("document").is_some() => {
                if self.facts.get("profile").and_then(Value::text) != Some("document")
                    || own.object().unwrap().len() != 1
                {
                    return Err(
                        "[reader.document] requires profile document and no other reader".into(),
                    );
                }
                crate::document::check(own.get("document").unwrap())?;
                Ok(None)
            }
            (Some(own), false) if own.get("programs").is_some() => {
                let settings = Settings::new(own)?;
                if own.object().unwrap().len() != 1
                    || settings.records.is_none()
                    || settings.programs[..4].iter().any(Option::is_some)
                {
                    return Err("expected programs.records with optional inputs".into());
                }
                Ok(Some(settings))
            }
            (Some(own), true)
                if own
                    .get("programs")
                    .is_some_and(|p| p.get("records").is_some()) =>
            {
                Err("records is not a law reader".into())
            }
            (Some(own), true) => Settings::new(own)
                .map(Some)
                .map_err(|problem| one_line(&problem)),
            (None, true) => Err("a law needs [reader], which says how to read its files".into()),
            (Some(_), false) => Err("expected [reader.programs] with records, or leave [reader] out for a built-in Rust reader".into()),
            (None, false) => Ok(None),
        }
    }

    /// Everything that the file alone can show.
    pub fn check(&self) -> Result<(), Fault> {
        let wrong = |code| move |says| fault(code, None, "", says);
        check_package(&self.facts).map_err(wrong("wrong_package"))?;
        check_rights(&self.facts).map_err(wrong("wrong_rights"))?;
        self.settings().map_err(wrong("wrong_reader"))?;
        check_contents(&self.facts).map_err(wrong("wrong_contents"))
    }

    /// The preview that the CLI, the Registry and Add Source read.
    pub fn preview(&self, path: &str) -> Value {
        let fact = |key| self.facts.get(key).cloned().unwrap_or(Value::Null);
        let of = |table: &str, key| {
            let own = self.facts.get(table).and_then(|own| own.get(key));
            own.cloned().unwrap_or(Value::Null)
        };
        let evidence = self.facts.get("rights").and_then(|own| own.get("evidence"));
        let mut texts = evidence.and_then(Value::array).unwrap_or_default().iter();
        let text = texts.find_map(|item| item.get("attribution").cloned());
        let programs = self.reader.as_ref().and_then(|own| own.get("programs"));
        let programs = programs.and_then(Value::object).unwrap_or_default().iter();
        let programs = programs.map(|(name, command)| {
            object([("use", name.as_str().into()), ("command", command.clone())])
        });
        let programs: Vec<Value> = programs.collect();
        let reader = match (&self.reader, programs.is_empty()) {
            (None, _) => "own_build",
            (_, true) => "described",
            (_, false) => "programs",
        };
        object([
            ("path", path.into()),
            ("jurisdiction", fact("jurisdiction")),
            ("name", of("package", "name")),
            ("version", of("package", "version")),
            (
                "profile",
                self.facts.get("profile").cloned().unwrap_or("law".into()),
            ),
            ("language", fact("language")),
            ("register", fact("register")),
            (
                "rights",
                object([
                    ("retain", of("rights", "retain")),
                    ("redistribute", of("rights", "redistribute")),
                    ("attribution", of("rights", "attribution")),
                    ("evidence", evidence_state(&self.facts).into()),
                    ("attribution_text", text.unwrap_or(Value::Null)),
                ]),
            ),
            ("reader", reader.into()),
            ("programs", Value::Array(programs)),
        ])
    }
}

const NAME: &str = "Source.toml";

/// What the `Source.toml` in this folder says, with that of each member when it's a workspace.
/// Reads no other file.
pub fn preview(root: &Path) -> Result<Value, String> {
    only_new_files(root)?;
    if root.join(NAME).symlink_metadata().is_err() {
        return Err(format!("missing_file\t{NAME}\tisn't in this folder"));
    }
    let data = read_file(root, NAME)?;
    let all = |faults: Vec<Fault>| lines(&faults, NAME, &data);
    let source = parse(&data).map_err(|own| all(vec![own]))?;
    if source.get("datasets").is_some() {
        return datasets::preview(root, source, &data);
    }
    let Some(members) = members(&source).map_err(all)? else {
        let own = one_package(source, ".").map_err(all)?;
        return Ok(answer(false, vec![own]));
    };
    if members.is_empty() {
        let says = "[workspace] needs 'members', a list with the folder of each package".into();
        return Err(all(vec![fault("wrong_member", None, "", says)]));
    }
    let mut packages: Vec<Value> = Vec::new();
    for (at, member) in members.iter().enumerate() {
        let shown = one_line(member);
        if members[..at].contains(member) {
            return Err(format!("wrong_member\t{shown}\tis in 'members' twice"));
        }
        let inside = |one: &str, other: &str| Path::new(one).starts_with(other);
        let mut earlier = members[..at].iter();
        if let Some(other) = earlier.find(|own| inside(own, member) || inside(member, own)) {
            return Err(format!(
                "wrong_member\t{shown}\tone of it and {} lies inside the other, so a file could belong to both",
                one_line(other)
            ));
        }
        let own = member_package(root, member)?;
        let same = |other: &Value| {
            let alike = |key| other.get(key) == own.get(key);
            alike("jurisdiction") && alike("name")
        };
        if let Some(at) = packages.iter().position(same) {
            return Err(format!(
                "wrong_member\t{shown}\thas the name of {} in the same jurisdiction, so nobody could tell the two packages apart",
                one_line(&members[at])
            ));
        }
        packages.push(own);
    }
    Ok(answer(true, packages))
}

fn member_package(root: &Path, member: &str) -> Result<Value, String> {
    let shown = one_line(member);
    let wrong = |says: &str| format!("wrong_member\t{shown}\t{says}");
    let parts: Vec<Component> = Path::new(member).components().collect();
    let names = parts.iter().map(|part| match part {
        Component::Normal(name) => name.to_str(),
        _ => None,
    });
    let plain: Option<Vec<&str>> = names.collect();
    if plain.is_none_or(|names| names.is_empty() || names.join("/") != member) {
        return Err(wrong(
            "isn't a folder below this one, written such as packages/nl",
        ));
    }
    let folder = root.join(member);
    let whole = |path: &Path| {
        path.canonicalize()
            .map_err(|error| wrong(&error.to_string()))
    };
    // Also another spelling on a disk that ignores capitals.
    if whole(&folder)? != whole(root)?.join(member) {
        return Err(wrong("is a link, or its folder is spelled in another way"));
    }
    if !folder.is_dir() {
        return Err(wrong("isn't a folder"));
    }
    only_new_files(&folder).map_err(|problem| wrong(&problem.replace('\t', ": ")))?;
    let data = read_file(&folder, NAME).map_err(|problem| wrong(&problem.replace('\t', ": ")))?;
    let all = |faults: Vec<Fault>| lines(&faults, &format!("{member}/{NAME}"), &data);
    let source = parse(&data).map_err(|own| all(vec![own]))?;
    if source.get("workspace").is_some() {
        return Err(wrong(
            "is a workspace itself, and a member has to be a package",
        ));
    }
    one_package(source, member).map_err(all)
}

pub(crate) const MAX_MESSAGE: usize = 16 << 20;

/// Read only the supplied declarations. Never quote their contents in errors.
pub fn preview_of(data: &[u8]) -> Result<Value, Value> {
    if data.trim_ascii_start().starts_with(b"{") {
        return datasets::message(data);
    }
    let refused = |faults: Vec<Fault>| {
        let errors: Vec<Value> = faults.iter().map(|own| own.json(data)).collect();
        object([("format", 1.into()), ("errors", errors.into())])
    };
    let source = parse(data).map_err(|own| refused(vec![own]))?;
    if members(&source).map_err(refused)?.is_some() {
        return Err(refused(vec![fault(
            "workspace_root",
            None,
            "",
            String::new(),
        )]));
    }
    let own = one_package(source, ".").map_err(refused)?;
    Ok(answer(false, vec![own]))
}

fn one_package(source: Json, path: &str) -> Result<Value, Vec<Fault>> {
    let own = Manifest::new(source)?;
    own.check().map_err(|fault| vec![fault])?;
    Ok(own.preview(path))
}

fn answer(workspace: bool, packages: Vec<Value>) -> Value {
    object([
        ("format", 1.into()),
        ("workspace", workspace.into()),
        ("packages", packages.into()),
    ])
}

/// Each fault on a line of its own.
pub fn lines(faults: &[Fault], name: &str, data: &[u8]) -> String {
    let lines = faults.iter().map(|own| own.line(name, data));
    lines.collect::<Vec<_>>().join("\n")
}

fn fault(code: &'static str, at: Option<usize>, field: &str, says: String) -> Fault {
    let field = (!field.is_empty()).then(|| field.into());
    Fault {
        code,
        at,
        field,
        says,
    }
}

/// A maker repairs the first ones and runs it again. Each has to be looked up in the file, so without
/// an end a small file full of mistakes from a stranger takes minutes.
const MOST: usize = 100;

/// Every key that isn't in `keys` and every value of another kind. A typo would otherwise read as
/// something that was left out.
fn check(own: &Json, keys: Keys, place: &str, faults: &mut Vec<Fault>) {
    let JsonKind::Object(members) = &own.kind else {
        return;
    };
    for (name, value) in members {
        if faults.len() >= MOST {
            return;
        }
        let Some((known, shape)) = keys.iter().find(|(known, _)| known == name) else {
            let name = one_line(name);
            let says = match place {
                "" => format!("'{name}' isn't a key outside a table"),
                place => format!("[{place}] has no key '{name}'"),
            };
            faults.push(fault("unknown_key", Some(value.start), place, says));
            continue;
        };
        let field = match place {
            "" => known.to_string(),
            place => format!("{place}.{known}"),
        };
        fits(value, shape, &field, faults);
    }
}

fn fits(own: &Json, shape: &Shape, field: &str, faults: &mut Vec<Fault>) {
    let texts = |own: &Json| match &own.kind {
        JsonKind::Array(items) => items.iter().all(|item| item.text().is_some()),
        _ => false,
    };
    let tables = |own: &Json| match &own.kind {
        JsonKind::Array(items) => items
            .iter()
            .all(|item| matches!(item.kind, JsonKind::Object(_))),
        _ => false,
    };
    let (right, kind) = match shape {
        Shape::Open(shape) => return fits(own, shape, field, faults),
        Shape::Text => (own.text().is_some(), "a text"),
        Shape::Flag => (matches!(own.kind, JsonKind::Bool(_)), "true or false"),
        Shape::Whole => {
            let whole = matches!(&own.kind, JsonKind::Number(own) if own.parse::<u64>().is_ok());
            (whole, "a whole number")
        }
        Shape::Texts => (texts(own), "a list of texts"),
        Shape::TextLists => {
            let lists = matches!(own.kind, JsonKind::Array(_)) && own.items().iter().all(texts);
            (lists, "a list of lists of texts")
        }
        Shape::Table(_) => (matches!(own.kind, JsonKind::Object(_)), "a table"),
        Shape::Tables(_) => (tables(own), "a list of tables"),
        Shape::WordOr(_) => (
            own.text().is_some() || tables(own),
            "a word or a list of tables",
        ),
    };
    if !right {
        let says = format!("'{field}' isn't {kind}");
        faults.push(fault("wrong_type", Some(own.start), field, says));
        return;
    }
    match shape {
        Shape::Table(keys) => check(own, keys, field, faults),
        Shape::Tables(keys) | Shape::WordOr(keys) => {
            let field = format!("{field}[]");
            for item in own.items() {
                check(item, keys, &field, faults);
            }
        }
        _ => {}
    }
}

/// The same value with its keys in the order of the tables above, so that the order in the file
/// never changes a package.
fn arranged(own: Value, shape: &Shape) -> Value {
    match (own, shape) {
        (own, Shape::Open(shape)) => arranged(own, shape),
        (Value::Object(mut members), Shape::Table(keys)) => {
            let each = keys.iter().filter_map(|(key, shape)| {
                match members.iter().position(|(own, _)| own == key) {
                    Some(at) => Some((key.to_string(), arranged(members.swap_remove(at).1, shape))),
                    None => matches!(shape, Shape::Open(_)).then(|| (key.to_string(), Value::Null)),
                }
            });
            Value::Object(each.collect())
        }
        (Value::Array(items), Shape::Tables(keys) | Shape::WordOr(keys)) => {
            let each = items.into_iter().map(|item| arranged(item, &Table(keys)));
            Value::Array(each.collect())
        }
        (own, _) => own,
    }
}

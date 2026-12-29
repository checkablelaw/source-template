//! An invented Source made on the spot, so these tests hold whatever this repository's own Source is.

use crate::Part;
use crate::command::{Failure, command};
use crate::conf::Settings;
use crate::digest::{sha256, sha512};
use crate::inputs::Inputs;
use crate::json::Value;
use crate::source::Source;
use crate::{Basis, Extent, Json, Link, MadeBy, Passage, Place, Record, Region, Stated, Text};
use crate::{Digest, Listed, Readers, Reading, Status};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

mod attribution;
mod cited_address;
mod complete;
mod document;
mod edition_address;
mod law_format;
mod makers_word;
mod manifest;
mod more;
mod own_check;
mod raised_number;
mod status;
mod withdrawn;

fn advice(root: &Path, own: impl FnOnce(&mut Readers)) -> Vec<(String, String)> {
    let diagnostics = crate::diagnostics::Diagnostics::enabled();
    let answer = crate::command::execute(root, &["check-inputs".into()], own, diagnostics.clone())
        .unwrap_or_else(|failure| match failure {
            Failure::Usage(problem) | Failure::Source(problem) => panic!("{problem}"),
        });
    let path = root.join("report.json");
    diagnostics
        .write(&path, None, root.join("Dataset.toml").is_file())
        .unwrap();
    let report = Json::parse(&fs::read(&path).unwrap()).unwrap();
    fs::remove_file(path).unwrap();
    report
        .get("diagnostics")
        .unwrap()
        .items()
        .iter()
        .map(|row| {
            let field = |key| row.get(key).unwrap().text().unwrap();
            assert_eq!(field("severity"), "warning");
            assert!(answer.lines().any(|line| line == field("message")));
            (field("code").to_string(), field("message").to_string())
        })
        .collect()
}

const CONF: &str = r#"
[reader]
article_looks_like = ["9a"]

[reader.edition]
format = "tide_xml"
root = "act"
work = "@id"
edition = "@edition"
article = { element = "article", in = ["act"], number = ["@number"] }
paragraph = { element = "para", in = ["article"], number = ["@number"] }
status = { attribute = "@status", current = ["valid"], not_yet_in_force = ["planned"], repealed = ["gone"] }
other = [
  { element = "title", in = ["act"] },
  { element = "annex", in = ["act"] },
  { element = "p", in = ["annex", "article", "para"] },
  { element = "i", in = ["p"] },
]

[reader.second]
article = { element = "article", number = ["@number"] }
paragraph = { element = "para", number = ["@number"] }
status = { attribute = "@status", current = ["valid"], not_yet_in_force = ["planned"], repealed = ["gone"] }
no_law = ["title"]

[reader.list]
row = { element = "edition", in = ["editions"] }
work = "@work"
edition = "@label"
from = "@from"
until = "@until"
file = "@file"
address = "@address"
withdrawn = { at = "@gone", yes = ["yes"], no = ["no"] }
"#;

/// The reader that `[reader]` in this TOML describes.
fn settings(conf: &str) -> Result<Settings, String> {
    let source = crate::tree::parse(conf.as_bytes()).map_err(|fault| fault.says)?;
    Settings::new(Value::from(source).get("reader").unwrap())
}

#[test]
fn article_span_keeps_only_the_declared_whole_children() {
    let conf = CONF.replace("[reader]", r#"[reader]
unit = "sibling_elements"
article_span = { content = ["head", "p"], metadata = "record" }"#)
        .replace("other = [", "other = [\n  { element = \"head\", in = [\"article\"] },\n  { element = \"record\", in = [\"article\"] },");
    let settings = settings(&conf).unwrap();
    let first = settings.edition.unwrap();
    let second = settings.second.unwrap();
    let words = "<head>1</head>\n  <p>Été <i>chaud</i>.</p>";
    let xml = format!(
        "<act id='TIDE' edition='A'><article number='1' status='valid'>\n {words} <record>2025</record></article></act>"
    );
    let file = xml.as_bytes();
    let read = first.read(file).unwrap();
    let parts = crate::absence::ordered(second.parts(file).unwrap(), file.len()).unwrap();
    let unit = &read.units[0];
    assert_eq!(&file[unit.start..unit.end], words.as_bytes());
    assert_eq!(unit.status, Status::Current);
    assert!(crate::absence::compare(file, &read.units, &parts, &[]).is_empty());
    assert!(
        parts
            .iter()
            .any(|p| p.no_law && &file[p.start..p.end] == b"<record>2025</record>")
    );
    for (old, new) in [
        ("<head>", "lost<head>"),
        ("<p>", "<extra/><p>"),
        ("</p>", "<record>x</record></p>"),
        ("</i>", "<record/></i>"),
        ("</head>", "<nr><record/></nr></head>"),
        ("<record>", "<![CDATA[lost]]><record>"),
        ("<record>", "lost<record>"),
        ("</article>", "lost</article>"),
        ("</article>", "<record/></article>"),
        ("<head>1</head>", ""),
        ("<record>2025</record>", ""),
        ("<record>2025</record>", "<p>More</p>"),
    ] {
        let bad = xml.replace(old, new);
        assert!(first.read(bad.as_bytes()).is_err(), "{bad}");
        assert!(second.parts(bad.as_bytes()).is_err(), "{bad}");
    }
}

/// What `inputs/retrieval.toml` says about these bytes.
fn fact(data: &[u8]) -> String {
    format!("bytes = {}\nsha256 = \"{}\"\n", data.len(), sha256(data))
}

/// One file in `inputs/retrieval.toml`, with `more` lines.
fn row(path: &str, data: &[u8], more: &str) -> String {
    let path = quoted(path);
    format!("[[files]]\npath = \"{path}\"\n{}{more}\n", fact(data))
}

const ARTICLES: &str = "<article number='1' status='valid'><para number='1'>Dry.</para><para number='2'>Wet.</para></article>\n\
                        <article number='2' status='gone'><p>An <i>old</i> tide.</p></article>";
const LIST: &str = "<editions work='TIDE'><edition label='A' from='2024-01-01' until='2024-12-31' file='A.xml'/></editions>";

type Change = Box<dyn FnOnce(&mut Reading)>;

struct Tide {
    law: String,
    conf: String,
    register: &'static str,
    shown: &'static str,
    /// The article and paragraph stated absent, with these mentions.
    absent: (&'static str, Option<&'static str>),
    mentions: String,
    loose: Option<&'static str>,
    damage: bool,
}

impl Default for Tide {
    fn default() -> Self {
        Tide {
            law: format!("<act id='TIDE' edition='A'><title>Tides</title>\n{ARTICLES}</act>"),
            conf: CONF.into(),
            register: "TIDES",
            shown: r#"{from = "2024-01-01"}"#,
            absent: ("7", None),
            mentions: String::new(),
            loose: None,
            damage: false,
        }
    }
}

struct Built {
    problem: String,
    /// What `check-inputs` says.
    lines: String,
    /// What `build-package` prints.
    printed: String,
    outcome: String,
    index: Option<Value>,
}

impl Tide {
    fn with(add: &str) -> Self {
        let whole = Tide::default();
        let law = whole.law.replace("</act>", &format!("{add}</act>"));
        Tide { law, ..whole }
    }

    fn mention(mut self, place: &str, reason: &str) -> Self {
        let start = self.law.find(place).unwrap();
        let end = start + place.len();
        let digest = sha256(place.as_bytes());
        self.mentions = format!(
            r#", "mentions": [{{"at": [{start}, {end}], "sha256": "{digest}", "reason": "{reason}"}}]"#
        );
        self
    }

    fn build(self) -> Built {
        self.build_with(None)
    }

    /// Checks, asks for what is stated absent and builds, with a reader that makes this mistake.
    fn build_with(self, change: Option<Change>) -> Built {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("checkable-source-{}-{number}", std::process::id());
        let root: PathBuf = std::env::temp_dir().join(name);
        fs::create_dir_all(root.join("inputs")).unwrap();
        fs::create_dir_all(root.join("tests")).unwrap();
        let mut record = String::new();
        let mut files = vec![
            ("inputs/A.xml", self.law.as_str()),
            ("inputs/list.xml", LIST),
        ];
        files.extend(self.loose.map(|text| ("inputs/annex.xml", text)));
        for (path, text) in files {
            record += &row(path, text.as_bytes(), "");
            fs::write(root.join(path), text).unwrap();
        }
        fs::write(root.join("inputs/retrieval.toml"), record).unwrap();
        if self.damage {
            fs::write(root.join("inputs/A.xml"), self.law.replace("Dry", "Wet")).unwrap();
        }
        let (register, shown) = (self.register, self.shown);
        let facts = format!(
            r#"package = {{name = "tide", version = "1.0.0", jurisdiction = "xx", language = "en", register = "{register}"}}
rights = {{retain = "unknown", redistribute = "unknown", attribution = "unknown"}}
works = [{{
            work = "TIDE", publisher_manifest = {{path = "inputs/list.xml", generated_at = "2025-01-01T00:00:00+00:00"}},
            coverage = {{from = "2024-01-01", until = "2024-12-31"}}, editions = [{{edition = "A", publication_status = "consolidation",
            in_force = {{from = "2024-01-01", until = "2024-12-31"}}, shown = {shown},
            registered_at = "2024-01-01T00:00:00+00:00", held = true,
            file = {{path = "inputs/A.xml"}}}}]}}]"#
        );
        fs::write(root.join("Source.toml"), facts + &self.conf).unwrap();
        let end = self.law.find(">Dry.</para>").unwrap() + ">Dry.</para>".len();
        let start = self.law[..end].rfind("<para ").unwrap();
        let text = &self.law[start..end];
        let marked = self.law.contains("<article number='1' status='valid'>");
        let status = match marked && self.conf.contains("\nstatus =") {
            true => "current",
            false => "unknown",
        };
        let case = format!(
            r#"cases = [{{title = "dry", work = "TIDE", article = "1", paragraph = "1", as_of = "2024-05-01", outcome = "found",
            edition = "A", text = "{text}", start = {start}, end = {end}, status = "{status}"}}]"#
        );
        fs::write(root.join("tests/cases.toml"), case).unwrap();
        fs::write(root.join("outline.json"), "{}").unwrap();

        let source = || {
            let mut described = settings(&self.conf).unwrap();
            let shapes = std::mem::take(&mut described.numbers);
            Source::load(
                &Inputs::settings(&root).unwrap(),
                Readers::new(described, true),
                shapes,
            )
            .unwrap()
        };
        // The outline comes from the reader, so nothing but the second reading can show a mistake.
        let (article, paragraph) = self.absent;
        if let Ok(answer) = source().lookup("TIDE", article, paragraph, "2024-05-01", None)
            && let Some(outline) = answer.get("outline")
        {
            let lines = outline.get("lines").unwrap().line();
            let absent = format!(
                "[{}{}}}]",
                stated(self.absent).trim_end_matches('}'),
                self.mentions
            );
            let outline =
                format!(r#"{{"TIDE": {{"A": {{"absent": {absent}, "lines": {lines}}}}}}}"#);
            fs::write(root.join("outline.json"), outline).unwrap();
        }
        let mut source = source();
        if let Some(change) = change {
            fs::write(root.join("outline.json"), "{}").unwrap();
            let mut reading = settings(&self.conf)
                .unwrap()
                .edition
                .unwrap()
                .read(self.law.as_bytes())
                .unwrap();
            change(&mut reading);
            let mut readers = Readers::new(settings(&self.conf).unwrap(), true);
            readers.edition = Box::new(move |_| Ok(Ok(reading.clone())));
            source = Source::load(
                &Inputs::settings(&root).unwrap(),
                readers,
                vec!["9a".into()],
            )
            .unwrap();
        }
        let out = root.join("package");
        let problem = source.build_package(&out).err().unwrap_or_default();
        let clean = source.require_clean_inputs().is_ok();
        let answer = clean.then(|| {
            source
                .lookup("TIDE", article, paragraph, "2024-05-01", None)
                .unwrap()
        });
        let index = fs::read(out.join("editions/TIDE/A.index.json"));
        let run = |arguments: &[&str]| {
            let arguments: Vec<String> = arguments.iter().map(|a| a.to_string()).collect();
            command(&root, &arguments, |_| {}).unwrap_or_default()
        };
        let again = root.join("again");
        let built = Built {
            problem,
            lines: run(&["check-inputs"]),
            printed: run(&["build-package", again.to_str().unwrap()]),
            outcome: answer.map_or("refused".into(), |answer| {
                answer.get("outcome").unwrap().text().unwrap().into()
            }),
            index: index.ok().map(|bytes| Value::parse(&bytes).unwrap()),
        };
        fs::remove_dir_all(&root).unwrap();
        built
    }
}

fn stated((article, paragraph): (&str, Option<&str>)) -> String {
    let paragraph = Value::from(paragraph.map(str::to_string)).line();
    format!(r#"{{"article": "{article}", "paragraph": {paragraph}}}"#)
}

impl Built {
    fn absent(&self) -> String {
        self.index.as_ref().map_or("no package".into(), |index| {
            index.get("absent").unwrap().line()
        })
    }
}

#[test]
fn an_absence_counts_only_when_nothing_is_left_where_the_article_could_be() {
    let stated = r#"[{"article": "7", "paragraph": null}]"#;
    let old = "<p>An <i>old</i> tide.</p>";
    let plain = Tide::with("")
        .law
        .replace(old, "<para number='1'>Old.</para>");
    let sure = || Tide {
        law: plain.clone(),
        ..Tide::default()
    };
    let and = |add: &str| Tide {
        law: plain.replace("</act>", &format!("{add}</act>")),
        ..Tide::default()
    };
    let control = sure().build();
    assert_eq!(
        (control.outcome.as_str(), control.absent().as_str()),
        ("absent_in_edition", stated)
    );

    let annex = "<annex>Article seven. Seals.</annex>";
    for (name, tide) in [
        ("an annex in the file", and(annex)),
        (
            "an annex in a file of its own",
            Tide {
                loose: Some(annex),
                ..sure()
            },
        ),
        (
            "a label for two articles",
            and("<article number='7 and 8'>Lapsed.</article>"),
        ),
        (
            "a label for a range",
            and("<article number='5-9'>Lapsed.</article>"),
        ),
        ("a range in a title", and("<title>Articles 5-9</title>")),
        (
            "a label without an end",
            and("<article number='5-'>Lapsed.</article>"),
        ),
        (
            "a label and what follows",
            and("<article number='5 ff.'>Lapsed.</article>"),
        ),
        (
            "a label and what follows, as one word",
            and("<article number='5ff'>Lapsed.</article>"),
        ),
        (
            "a title without an end",
            and("<title>Articles 5 ff.</title>"),
        ),
        ("words nobody divided", Tide::default()),
    ] {
        let built = tide.build();
        assert_eq!(built.problem, "", "{name}");
        assert_eq!(
            (built.outcome.as_str(), built.absent().as_str()),
            ("not_indexed", "[]"),
            "{name}"
        );
        assert!(
            built.lines.contains("absence not proven"),
            "{name}: {}",
            built.lines
        );
    }
    let read = and(annex)
        .mention(annex, "the annex is about seals only")
        .build();
    assert_eq!(
        (read.outcome.as_str(), read.absent().as_str()),
        ("absent_in_edition", stated)
    );
    assert!(
        read.lines.contains("absence rests on your reasons"),
        "{}",
        read.lines
    );
}

#[test]
fn every_place_an_absence_rests_on_is_named_however_many_there_are() {
    let titles: String = (1..=6)
        .map(|n| format!("<title>Tide {n}0</title>"))
        .collect();
    let line = |annex: &str| {
        let tide = Tide::with(&format!("{titles}{annex}"));
        let law = tide
            .law
            .replace("<p>An <i>old</i> tide.</p>", "<para number='1'>Old.</para>");
        let start = law.find(annex).unwrap();
        let place = format!("{start} to {}", start + annex.len());
        let built = Tide {
            law,
            conf: CONF.replace(r#"no_law = ["title"]"#, r#"no_law = ["title", "annex"]"#),
            ..tide
        }
        .build();
        assert_eq!(built.problem, "");
        let find = |text: &str| {
            let code = "absence rests on parts without law";
            let mut lines = text.lines().filter(|line| line.starts_with(code));
            lines.next().unwrap_or_default().to_string()
        };
        let checked = find(&built.lines);
        assert_eq!(checked, find(&built.printed));
        (checked, place)
    };
    for annex in [
        "<annex>Article seven: seals sleep here.</annex>",
        "<annex><![CDATA[Article seven: seals sleep here.]]></annex>",
    ] {
        let (rests, place) = line(annex);
        assert!(rests.contains("\t8 part(s) with words: bytes "), "{rests}");
        assert!(rests.ends_with(&format!(", {place}")), "{rests}");
    }
    for annex in [
        "<annex text='Article seven: seals sleep here.'/>",
        "<annex><p text='Article seven: seals sleep here.'></p></annex>",
    ] {
        let (rests, place) = line(annex);
        assert!(rests.ends_with(&format!(", {place}")), "{rests}");
    }
    for empty in ["<annex><!-- seals --></annex>", "<annex/>"] {
        let (rests, place) = line(empty);
        assert!(rests.contains("\t7 part(s) with words: bytes "), "{rests}");
        assert!(!rests.contains(&place), "{rests}");
    }

    let annexes: String = (1..=6)
        .map(|n| format!("<annex>Seal {n}0.</annex>"))
        .collect();
    let last = "<annex>Seal 60.</annex>";
    let built = Tide {
        law: Tide::with(&annexes)
            .law
            .replace("<p>An <i>old</i> tide.</p>", "<para number='1'>Old.</para>"),
        ..Tide::default()
    };
    let start = built.law.find(last).unwrap();
    let place = format!(", {start} to {}", start + last.len());
    let built = built.build();
    for text in [&built.lines, &built.printed] {
        let open = text
            .lines()
            .find(|line| line.starts_with("absence not proven"));
        let open = open.unwrap_or_default();
        assert!(
            open.contains("6 place(s) where it could be: bytes "),
            "{open}"
        );
        assert!(open.ends_with(&place), "{open}");
    }
}

#[test]
fn a_package_needs_a_second_reading_that_agrees_on_every_place() {
    let start = CONF.find("[reader.second]").unwrap();
    let end = CONF.find("[reader.list]").unwrap();
    let once = Tide {
        conf: [&CONF[..start], &CONF[end..]].concat(),
        ..Tide::default()
    }
    .build();
    assert!(
        once.problem.starts_with("no_second_reading"),
        "{}",
        once.problem
    );
    assert_eq!(once.outcome, "not_indexed");

    type Mistake = fn(&mut Reading);
    let changes: [(&str, Mistake); 5] = [
        ("an end one byte early", |reading| reading.units[1].end -= 1),
        ("a start one byte late", |reading| {
            reading.units[0].start += 1
        }),
        ("the place of the next paragraph", |reading| {
            (reading.units[1].start, reading.units[1].end) =
                (reading.units[2].start, reading.units[2].end);
        }),
        ("a neighbour included", |reading| {
            reading.units[0].end = reading.units[3].end
        }),
        ("another number", |reading| {
            reading.units[2].paragraph = Some("3".into())
        }),
    ];
    for (name, change) in changes {
        let built = Tide::default().build_with(Some(Box::new(change)));
        assert_ne!(built.problem, "", "{name}");
        // A CI log can be public.
        for law in ["Dry.", "Wet.", "An <i>old</i>"] {
            assert!(!built.problem.contains(law), "{name}: {}", built.problem);
        }
        assert_eq!(
            (built.outcome.as_str(), built.absent().as_str()),
            ("refused", "no package"),
            "{name}"
        );
    }
}

#[test]
fn text_that_cannot_be_a_name_is_refused() {
    let no_law = r#"no_law = ["title"]"#;
    let marks = r#"repealed = ["gone"]"#;
    let list_end = r#"until = "@until""#;
    for (right, wrong) in [
        (no_law, r#"no_law = ["title // annex"]"#),
        (no_law, r#"no_law = ["title annex"]"#),
        (no_law, r#"no_law = ["title, annex"]"#),
        (no_law, r#"no_law = ["title", ""]"#),
        (r#"root = "act""#, r#"root = "act;""#),
        (
            r#"root = "act""#,
            "root = \"act\"\nskip = [\"quote; note\"]",
        ),
        (r#"root = "act""#, "root = \"act\"\npath = \"@path,\""),
        (r#"in = ["act"], number"#, r#"in = ["act // part"], number"#),
        (list_end, r#"until = "@until;""#),
        (r#"number = ["@number"]"#, r#"number = ["@number;"]"#),
        (r#"attribute = "@status""#, r#"attribute = "@status:""#),
        (r#"attribute = "@status""#, r#"attribute = "@status gone""#),
        (r#"attribute = "@status""#, r#"attribute = "status""#),
        (r#"attribute = "@status""#, r#"attribute = "head/@status""#),
        (marks, r#"repealed = ["gone", ""]"#),
        (marks, r#"repealed = ["gone", "valid"]"#),
    ] {
        assert!(CONF.contains(right), "{right}");
        let conf = CONF.replacen(right, wrong, 1);
        assert!(settings(&conf).is_err(), "{wrong}");
    }
    for (right, other) in [
        (
            no_law,
            r#"no_law = ["meta-data", "x.y", "dc:title", "_h1", "Kop"]"#,
        ),
        (r#"root = "act""#, r#"root = "dc:act""#),
        (
            r#"number = ["@number"]"#,
            r#"number = ["kop/nr", "kop/@dc:label", "@n"]"#,
        ),
        (list_end, r#"until = "metadata/eind_datum""#),
        (r#"attribute = "@status""#, r#"attribute = "@dc:status""#),
        (
            marks,
            r#"repealed = ["gone-2024", "gone, in part", "no longer in force"]"#,
        ),
        (r#"["9a"]"#, r#"["9,9"]"#),
    ] {
        assert!(CONF.contains(right), "{right}");
        let conf = CONF.replacen(right, other, 1);
        assert_eq!(settings(&conf).err(), None, "{other}");
    }
}

#[test]
fn loose_words_behind_a_name_never_make_an_article_absent() {
    let annex = "<annex>Article seven: seals sleep here.</annex>";
    let with = |names: &str| {
        let tide = Tide::with(annex);
        let paragraph = "<para number='1'>Old.</para>";
        Tide {
            law: tide.law.replace("<p>An <i>old</i> tide.</p>", paragraph),
            conf: CONF.replace(r#"no_law = ["title"]"#, &format!("no_law = [{names}]")),
            ..tide
        }
        .build()
    };
    let right = with(r#""title""#);
    assert_eq!((&*right.problem, &*right.outcome), ("", "not_indexed"));
    let loose = with(r#""title", "the", "annex", "stays", "open""#);
    assert_eq!(
        (&*loose.outcome, &*loose.absent()),
        ("refused", "no package")
    );
    for word in ["the", "stays", "open"] {
        let named = format!("no_law_name_in_no_file\tSource.toml\t'{word}'");
        assert!(loose.problem.contains(&named), "{}", loose.problem);
    }
    assert!(!loose.problem.contains("'annex'") && !loose.problem.contains("'title'"));
}

#[test]
fn a_mistake_in_a_mark_never_makes_repealed_law_current() {
    let with = |rule: &str, status: &str| {
        let law = Tide::default().law;
        Tide {
            law: law.replace("status='gone'", &format!("status='{status}'")),
            conf: CONF.replace(r#"repealed = ["gone"]"#, &format!("repealed = [{rule}]")),
            ..Tide::default()
        }
        .build()
    };
    for rule in [
        r#""gone // lapsed law""#,
        r#""gone lapsed""#,
        r#""gone;""#,
        r#"" gone""#,
        r#""Gone""#,
    ] {
        let built = with(rule, "gone");
        assert_eq!(built.outcome, "unsupported_format", "{rule}");
        assert!(built.index.is_none(), "{rule}");
    }
    for value in ["gone", "gone, in part", "no longer in force"] {
        let built = with(&format!(r#""lapsed", "{value}""#), value);
        assert_eq!(built.problem, "", "{value}");
        let line = "status\tTIDE A\t3 current; 0 not_yet_in_force; 1 repealed: 2; 0 unknown";
        assert!(built.lines.contains(line), "{}", built.lines);
        assert!(built.printed.contains(line), "{}", built.printed);
    }
    let misspelt = Tide {
        conf: CONF.replace("@status", "@staus"),
        ..Tide::default()
    }
    .build();
    let line = "status\tTIDE A\t0 current; 0 not_yet_in_force; 0 repealed; all 4 unknown";
    assert!(misspelt.lines.contains(line), "{}", misspelt.lines);
}

#[test]
fn a_damaged_file_is_named_and_never_read() {
    let built = Tide {
        damage: true,
        ..Tide::default()
    }
    .build();
    assert_eq!(built.problem, "own_digest_mismatch\tinputs/A.xml");
    assert_eq!(built.outcome, "refused");
}

/// A reader that drops the raised 1 of article 3¹ finds article 3 twice.
#[test]
fn an_article_found_twice_can_be_the_longer_number_that_is_asked_for() {
    let one = "<article number='3'><para number='1'>Low.</para></article>";
    let two = format!("{one}<article number='03'><para number='1'>High.</para></article>");
    for (add, asked, outcome) in [
        (one, "3a", "absent_in_edition"),
        (&two, "3a", "not_indexed"),
        (&two, "31", "not_indexed"),
        (&two, "7", "absent_in_edition"),
        (&two, "13", "absent_in_edition"),
    ] {
        let (dry, _) = ARTICLES.split_once('\n').unwrap();
        let tide = Tide {
            law: format!("<act id='TIDE' edition='A'><title>Tides</title>{dry}{add}</act>"),
            absent: (asked, None),
            ..Tide::default()
        };
        assert_eq!(tide.build().outcome, outcome, "{asked} beside {add}");
    }
}

#[test]
fn a_paragraph_is_absent_only_when_no_label_can_stand_for_it() {
    let law = |label: &str| {
        let law = format!("<act id='TIDE' edition='A'><title>Tides</title>{ARTICLES}</act>");
        law.replace("<para number='2'>", &format!("<para number='{label}'>"))
    };
    for (label, asked, outcome) in [
        ("2", "3", "absent_in_edition"),
        ("2.", "3", "absent_in_edition"),
        ("(2)", "3", "absent_in_edition"),
        ("2a", "3", "absent_in_edition"),
        ("2f", "3", "absent_in_edition"),
        ("b", "3", "absent_in_edition"),
        ("ii", "3", "absent_in_edition"),
        ("2-", "3", "not_indexed"),
        ("2 -", "3", "not_indexed"),
        ("2\u{2013}", "3", "not_indexed"),
        ("2...", "3", "not_indexed"),
        ("2 ff.", "3", "not_indexed"),
        ("2ff", "3", "not_indexed"),
        ("2 f.", "3", "not_indexed"),
        ("2 e.v.", "3", "not_indexed"),
        ("2 E.V.", "3", "not_indexed"),
        ("2 en volgende", "3", "not_indexed"),
        ("2 usw.", "3", "not_indexed"),
        ("2usw", "3", "not_indexed"),
        ("2 A", "3", "absent_in_edition"),
        ("1.2", "3", "absent_in_edition"),
        ("2a ff.", "3", "not_indexed"),
        ("2-4", "3", "not_indexed"),
        ("2 and 3", "3", "not_indexed"),
        ("iii", "3", "not_indexed"),
        ("ii", "2", "not_indexed"),
        ("IV", "4", "not_indexed"),
        ("1(a)", "3", "absent_in_edition"),
        ("1 (a)", "3", "absent_in_edition"),
        ("1. a", "3", "absent_in_edition"),
        ("(1)(a)", "3", "absent_in_edition"),
        ("2bis", "3", "absent_in_edition"),
        ("2 bis", "3", "absent_in_edition"),
        ("2\u{b0}", "3", "absent_in_edition"),
        ("\u{a7} 2", "3", "absent_in_edition"),
        ("1.1a", "3", "absent_in_edition"),
        ("(2)(3)", "3", "not_indexed"),
        ("2)(3", "3", "not_indexed"),
        ("2 3", "3", "not_indexed"),
        ("2 bis 3", "3", "not_indexed"),
        ("2(a)-4(b)", "3", "not_indexed"),
        ("1.2-1.4", "3", "not_indexed"),
        ("\u{a7}\u{a7} 2", "3", "not_indexed"),
        ("-4", "3", "not_indexed"),
        ("2 onwards", "3", "not_indexed"),
        ("2 (or 3)", "3", "not_indexed"),
        ("2 or", "3", "not_indexed"),
        ("three", "3", "not_indexed"),
        ("a-c", "3", "not_indexed"),
        ("2..4", "3", "not_indexed"),
        ("2t4", "3", "not_indexed"),
        ("2ss", "3", "not_indexed"),
        ("2vlg", "3", "not_indexed"),
        ("2 e.a.", "3", "not_indexed"),
        ("2 f.f.", "3", "not_indexed"),
        ("\u{663}", "3", "not_indexed"),
        // The same number in another spelling, or only a piece of it.
        ("3\u{b0}", "3", "not_indexed"),
        ("3rd", "3", "not_indexed"),
        ("3de", "3", "not_indexed"),
        ("3e", "3", "not_indexed"),
        ("3(a)", "3", "not_indexed"),
        ("3.1", "3", "not_indexed"),
        ("3 (a)", "3a", "not_indexed"),
        ("3.a", "3a", "not_indexed"),
        ("3a", "3", "absent_in_edition"),
        ("3 bis", "3", "absent_in_edition"),
        // Another script can write 3 too.
        ("\u{4e09}", "3", "not_indexed"),
        ("\u{7b2c}\u{4e09}", "3", "not_indexed"),
        ("\u{2162}", "3", "not_indexed"),
        ("\u{2172}", "3", "not_indexed"),
        ("\u{3b3}", "3", "not_indexed"),
        ("\u{5d2}", "3", "not_indexed"),
        ("3\u{aa}", "3", "not_indexed"),
        ("2\u{aa}", "3", "absent_in_edition"),
        ("3me", "3", "not_indexed"),
        ("3o", "3", "not_indexed"),
        ("2o", "3", "absent_in_edition"),
        ("2:4", "3", "not_indexed"),
        ("2 v.", "3", "not_indexed"),
        ("2 s.", "3", "not_indexed"),
        ("2 f", "3", "not_indexed"),
        ("2v", "3", "absent_in_edition"),
        ("3(b)", "3(a)", "absent_in_edition"),
        ("3.1", "3.2", "absent_in_edition"),
    ] {
        let absent = ("1", Some(asked));
        let built = Tide {
            law: law(label),
            absent,
            ..Tide::default()
        }
        .build();
        assert_eq!(built.problem, "", "{label}");
        let listed = if outcome == "not_indexed" {
            "[]".into()
        } else {
            format!("[{}]", stated(absent))
        };
        assert_eq!(
            (built.outcome.as_str(), built.absent()),
            (outcome, listed),
            "{label}, asked {asked}"
        );
    }
}

#[test]
fn an_article_is_absent_only_when_no_label_can_stand_for_it() {
    for (labels, asked, outcome) in [
        (&["8 bis"][..], "7", "absent_in_edition"),
        (&["7bis"], "7", "absent_in_edition"),
        (&["7f"], "7", "absent_in_edition"),
        (&["8 A."], "7", "absent_in_edition"),
        // The tag itself says 7.
        (&["7 bis"], "7", "not_indexed"),
        (&["8."], "7", "absent_in_edition"),
        (&["(8)"], "7", "absent_in_edition"),
        (&["8 A"], "7", "absent_in_edition"),
        (&["-9"], "7", "not_indexed"),
        (&["5 onwards"], "7", "not_indexed"),
        (&["5 bis 9"], "7", "not_indexed"),
        (&["(5)-(9)"], "7", "not_indexed"),
        (&["Final article"], "7", "not_indexed"),
        // The file's own numbering says whether ff is a pair of letters or 'and following'.
        (&["5ff"], "7", "not_indexed"),
        (&["5ee", "5ff"], "7", "absent_in_edition"),
        (&["5fe", "5ff"], "7", "absent_in_edition"),
        (&["5ee", "5ff", "5gg"], "7", "absent_in_edition"),
        (&["5ff", "5gg"], "7", "not_indexed"),
        (&["5ee", "6", "5ff"], "7", "not_indexed"),
        (&["4ee", "5ff"], "7", "not_indexed"),
        (&["5dd", "5ff"], "7", "not_indexed"),
        (&["5ee", "5 ff."], "7", "not_indexed"),
        (&["5ee", "5ff."], "7", "not_indexed"),
        (&["5ee", "5 ff"], "7", "not_indexed"),
        (&["5ss"], "7", "not_indexed"),
        (&["5vlg"], "7", "not_indexed"),
        (&["5aff"], "7", "not_indexed"),
        (&["5fff"], "7", "not_indexed"),
        (&["5eee", "5fff"], "7", "absent_in_edition"),
        (&["5rr", "5ss"], "7", "absent_in_edition"),
        (&["5eu", "5ev"], "7", "absent_in_edition"),
        (&["5ev"], "7", "not_indexed"),
        (&["5 v."], "7", "not_indexed"),
        (&["5 s."], "7", "not_indexed"),
        (&["5 f"], "7", "not_indexed"),
    ] {
        let articles = labels.iter().map(|label| {
            format!("<article number='{label}'><title>Article {label}</title><para number='1'>Lapsed.</para></article>")
        });
        let conf = CONF.replace(
            r#""title", in = ["act"]"#,
            r#""title", in = ["act", "article"]"#,
        );
        let law =
            "<act id='TIDE' edition='A'><article number='1'><para number='1'>Dry.</para></article>";
        let law = format!("{law}{}</act>", articles.collect::<String>());
        let built = Tide {
            law,
            conf,
            absent: (asked, None),
            ..Tide::default()
        }
        .build();
        assert_eq!(built.problem, "", "{labels:?}");
        assert_eq!(built.outcome, outcome, "{labels:?}, asked {asked}");
        assert_eq!(
            built.absent() == "[]",
            outcome == "not_indexed",
            "{labels:?}"
        );
    }
}

#[test]
fn a_heading_elsewhere_with_ff_stays_open_beside_an_article_that_ends_in_ff() {
    let law = |title: &str| {
        format!(
            "<act id='TIDE' edition='A'><title>{title}</title><article number='1'><para number='1'>Dry.</para></article>\
             <article number='5ee'><para number='1'>a</para></article><article number='5ff'><para number='1'>b</para></article></act>"
        )
    };
    for (title, outcome) in [
        ("Tides", "absent_in_edition"),
        ("Articles 5ff", "not_indexed"),
        ("Articles 5 ff.", "not_indexed"),
    ] {
        let built = Tide {
            law: law(title),
            ..Tide::default()
        }
        .build();
        assert_eq!(
            (built.problem.as_str(), built.outcome.as_str()),
            ("", outcome),
            "{title}"
        );
    }
}

#[test]
fn a_file_of_no_edition_needs_one_mention_of_the_whole_file() {
    let annex = "<annex>Article seven. Seals.</annex>";
    let digest = sha256(annex.as_bytes());
    let none = "0".repeat(64);
    let reason = "the annex only tells where seals sleep";
    let whole =
        format!(r#"{{"file": "inputs/annex.xml", "sha256": "{digest}", "reason": "{reason}"}}"#);
    for (name, mentions, outcome) in [
        ("none", String::new(), "not_indexed"),
        ("the whole file", whole.clone(), "absent_in_edition"),
        (
            "another digest",
            whole.replace(&digest, &none),
            "not_indexed",
        ),
        (
            "another file",
            whole.replace("annex.xml", "A.xml"),
            "not_indexed",
        ),
        (
            "the file twice",
            format!("{whole}, {}", whole.replace("only", "just")),
            "not_indexed",
        ),
        (
            "bytes of a file",
            whole.replace(r#""sha256""#, r#""at": [0, 5], "sha256""#),
            "refused",
        ),
        (
            "an empty path",
            whole.replace("inputs/annex.xml", " "),
            "refused",
        ),
    ] {
        let built = Tide {
            law: format!(
                "<act id='TIDE' edition='A'><title>Tides</title>{}</act>",
                ARTICLES.replace("<p>An <i>old</i> tide.</p>", "<para number='1'>Old.</para>")
            ),
            loose: Some(annex),
            mentions: format!(r#", "mentions": [{mentions}]"#),
            ..Tide::default()
        }
        .build();
        let asks = built.lines.contains("needs a mention of the whole file");
        assert_eq!(asks, outcome != "refused", "{name}");
        assert_eq!(built.outcome, outcome, "{name}");
    }
}

/// Builds a law from the publisher's list, as (label, from, until), and the editions `Source.toml`
/// takes from it, as (label, shown). Each case is (as_of, as_known_on, the edition it expects).
#[derive(Clone)]
struct Dated {
    list: Vec<(&'static str, &'static str, Option<&'static str>)>,
    editions: Vec<(&'static str, &'static str)>,
    coverage: (&'static str, &'static str),
    open_end: &'static str,
    cases: Vec<(&'static str, Option<&'static str>, &'static str)>,
}

const SINCE: &str = r#"{from = "2011-01-01"}"#;
const STATED: &str = r#"open_end = {statement = "The register states the end of every edition that has ended.",
    source = "the register's manual", checked_on = "2024-12-31"},"#;

impl Dated {
    /// The problem that stops the package, or what `check-inputs` says about its days.
    fn build(&self) -> Result<String, String> {
        self.build_with(&[])
    }

    /// The same, after each (from, to) in `Source.toml`.
    fn build_with(&self, swaps: &[(&str, &str)]) -> Result<String, String> {
        self.build_marked(swaps, "", "")
    }

    /// The same, with `mark` in the row of one edition.
    fn build_marked(
        &self,
        swaps: &[(&str, &str)],
        edition: &str,
        mark: &str,
    ) -> Result<String, String> {
        let root = self.write("");
        if !mark.is_empty() {
            let path = root.join("inputs/list.xml");
            let old = fs::read(&path).unwrap();
            let row = format!("<edition label='{edition}'");
            swap(&root, "inputs/list.xml", &row, &format!("{row} {mark}"));
            let new = fs::read(&path).unwrap();
            swap(&root, "inputs/retrieval.toml", &fact(&old), &fact(&new));
        }
        for (from, to) in swaps {
            swap(&root, "Source.toml", from, to);
        }
        let mut described = settings(CONF).unwrap();
        let shapes = std::mem::take(&mut described.numbers);
        let built = Source::load(
            &Inputs::settings(&root).unwrap(),
            Readers::new(described, true),
            shapes,
        )
        .and_then(|source| {
            source.build_package(&root.join("package"))?;
            Ok(source.days()?.join("\n"))
        });
        fs::remove_dir_all(&root).unwrap();
        built
    }

    /// Makes the Source's folder, with `more` behind the article of each file. `EDITION` in it
    /// stands for the edition's label.
    fn write(&self, more: &str) -> PathBuf {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("checkable-source-dated-{}-{number}", std::process::id());
        let root: PathBuf = std::env::temp_dir().join(name);
        fs::create_dir_all(root.join("inputs")).unwrap();
        fs::create_dir_all(root.join("tests")).unwrap();
        let paragraph = |label: &str| format!("<para number='1'>Tide {label}.</para>");
        let end = |until: Option<&str>, before: &str, after: &str| {
            until.map_or(String::new(), |day| format!("{before}{day}{after}"))
        };
        let rows = self.list.iter().map(|(label, from, until)| {
            let until = end(*until, " until='", "'");
            format!("<edition label='{label}' from='{from}'{until} file='{label}.xml'/>")
        });
        let rows: String = rows.collect();
        let mut files = vec![(
            "inputs/list.xml".to_string(),
            format!("<editions work='TIDE'>{rows}</editions>"),
        )];
        let mut editions = Vec::new();
        for (label, shown) in &self.editions {
            let (_, from, until) = self.list.iter().find(|row| row.0 == *label).unwrap();
            let until = end(*until, r#", until = ""#, "\"");
            let paragraph = paragraph(label);
            let more = more.replace("EDITION", label);
            files.push((
                format!("inputs/{label}.xml"),
                format!("<act id='TIDE' edition='{label}'><title>Tides</title><article number='1' status='valid'>{paragraph}</article>{more}</act>"),
            ));
            editions.push(format!(
                r#"{{edition = "{label}", publication_status = "consolidation", in_force = {{from = "{from}"{until}}}, shown = {shown},
                registered_at = "2011-01-01T00:00:00+00:00", held = true,
                file = {{path = "inputs/{label}.xml"}}}}"#
            ));
        }
        let mut record = String::new();
        for (path, text) in &files {
            record += &row(path, text.as_bytes(), "");
            fs::write(root.join(path), text).unwrap();
        }
        fs::write(root.join("inputs/retrieval.toml"), record).unwrap();
        let ((from, until), open_end) = (self.coverage, self.open_end);
        let facts = format!(
            r#"package = {{name = "tide", version = "1.0.0", jurisdiction = "xx", language = "en", register = "TIDES"}}
rights = {{retain = "unknown", redistribute = "unknown", attribution = "unknown"}}
works = [{{work = "TIDE", {open_end}
            publisher_manifest = {{path = "inputs/list.xml", generated_at = "2025-01-01T12:00:00+01:00"}},
            coverage = {{from = "{from}", until = "{until}"}}, editions = [{}]}}]"#,
            editions.join(", ")
        );
        fs::write(root.join("Source.toml"), facts + CONF).unwrap();
        let cases = self.cases.iter().map(|(as_of, as_known_on, label)| {
            let text = paragraph(label);
            let law = &files.iter().find(|(path, _)| *path == format!("inputs/{label}.xml")).unwrap().1;
            let start = law.find(&text).unwrap();
            let known = end(*as_known_on, r#"as_known_on = ""#, "\",");
            format!(
                r#"{{title = "{as_of} {as_known_on:?}", work = "TIDE", article = "1", paragraph = "1", as_of = "{as_of}",
                {known} outcome = "found", edition = "{label}", text = "{text}", start = {start}, end = {}, status = "current"}}"#,
                start + text.len()
            )
            .replace("Some(\"", "")
            .replace("\")", "")
        });
        let cases: Vec<String> = cases.collect();
        fs::write(
            root.join("tests/cases.toml"),
            format!("cases = [{}]", cases.join(", ")),
        )
        .unwrap();
        fs::write(root.join("outline.json"), "{}").unwrap();
        root
    }

    fn code(&self) -> String {
        self.code_with(&[])
    }

    fn code_with(&self, swaps: &[(&str, &str)]) -> String {
        match self.build_with(swaps) {
            Ok(_) => "built".into(),
            Err(problem) => problem.split('\t').next().unwrap().into(),
        }
    }
}

#[test]
fn a_case_is_asked_as_known_on_its_own_day() {
    let year = |label| (label, "2024-01-01", Some("2024-12-31"));
    let law = Dated {
        list: vec![year("A"), year("B")],
        editions: vec![
            ("A", r#"{from = "2024-01-01", until = "2024-06-30"}"#),
            ("B", r#"{from = "2024-07-01"}"#),
        ],
        coverage: ("2024-01-01", "2024-12-31"),
        open_end: "",
        cases: vec![
            ("2024-05-01", Some("2024-06-30"), "A"),
            ("2024-05-01", None, "B"),
            ("2024-05-01", Some("2024-07-01"), "B"),
            ("2024-05-01", Some("2024-03-01"), "A"),
        ],
    };
    let zone = |zone, more| {
        let own = format!("2025-01-01T12:00:00{zone}\"{more}");
        law.build_with(&[("2025-01-01T12:00:00+01:00\"", &own)])
    };
    assert_eq!(zone("+01:00", ""), Ok(String::new()));
    // On the days the clock changes, the hour of the list decides and not midnight.
    for (time, fits) in [
        ("2025-03-30T01:30:00+01:00", true),
        ("2025-03-30T12:00:00+02:00", true),
        ("2025-03-30T12:00:00+01:00", false),
        ("2025-10-26T01:30:00+02:00", true),
        ("2025-10-26T12:00:00+01:00", true),
        ("2025-10-26T12:00:00+02:00", false),
    ] {
        let made = law.build_with(&[("2025-01-01T12:00:00+01:00", time)]);
        let expected = if fits {
            ""
        } else {
            "shown_clock_not_stated\tTIDE\t"
        };
        let (Ok(answer) | Err(answer)) = &made;
        assert!(
            made.is_ok() == fits && answer.starts_with(expected),
            "{time}: {made:?}"
        );
    }
    let converted = r#", shown_in = "Europe/Amsterdam""#;
    for (other, more, says) in [
        ("+09:00", "", "shown_clock_not_stated\tTIDE\t"),
        ("+00:00", "", "shown_clock_not_stated\tTIDE\t"),
        (
            "+09:00",
            r#", shown_in = "Asia/Tokyo""#,
            "Source.toml, TIDE: 'shown_in'",
        ),
        (
            "+09:00",
            converted,
            "shown days rest on your conversion\tTIDE\t",
        ),
    ] {
        let (Ok(answer) | Err(answer)) = zone(other, more);
        assert!(answer.starts_with(says), "{other}{more}: {answer}");
    }
    let swapped = Dated {
        cases: vec![
            ("2024-05-01", Some("2024-06-30"), "B"),
            ("2024-05-01", None, "A"),
        ],
        ..law
    };
    let problem = swapped.build().unwrap_err();
    assert_eq!(problem.matches("edition: ").count(), 2, "{problem}");
}

#[test]
fn each_edition_says_what_is_not_current_in_it() {
    let law = Dated {
        list: vec![
            ("gone", "2024-01-01", Some("2024-06-30")),
            ("planned", "2024-07-01", Some("2024-12-31")),
        ],
        editions: vec![("gone", SINCE), ("planned", SINCE)],
        coverage: ("2024-01-01", "2024-12-31"),
        open_end: "",
        cases: vec![
            ("2024-05-01", None, "gone"),
            ("2024-08-01", None, "planned"),
        ],
    };
    let says = |status: &str| {
        let root = law.write(&format!(
            "<article number='2' status='{status}'><para number='1'>Old.</para></article>"
        ));
        let package = root.join("package");
        let run = |arguments: &[&str]| {
            let arguments: Vec<String> = arguments.iter().map(|a| a.to_string()).collect();
            let answer = command(&root, &arguments, |_| {});
            let answer = answer.unwrap_or_else(|_| panic!("{arguments:?} refused"));
            let lines = answer.lines().filter(|line| line.starts_with("status\t"));
            lines
                .map(|line| line.replace('\t', " "))
                .collect::<Vec<_>>()
        };
        let checked = run(&["check-inputs"]);
        assert_eq!(checked, run(&["build-package", package.to_str().unwrap()]));
        fs::remove_dir_all(&root).unwrap();
        checked
    };
    let gone = "2 current; 0 not_yet_in_force; 2 repealed: 2, 2(1); 0 unknown";
    let planned = "2 current; 2 not_yet_in_force: 2, 2(1); 0 repealed; 0 unknown";
    let valid = "4 current; 0 not_yet_in_force; 0 repealed; 0 unknown";
    for (status, first, second) in [
        ("EDITION", gone, planned),
        ("gone", gone, gone),
        ("valid", valid, valid),
    ] {
        let expected = [
            format!("status TIDE gone {first}"),
            format!("status TIDE planned {second}"),
        ];
        assert_eq!(says(status), expected);
    }
}

#[test]
fn a_repealed_number_never_starts_a_line_of_its_own() {
    let with = |number: &str| {
        let own = format!("<article status='gone'><nr>{number}</nr>");
        let tide = Tide::default();
        Tide {
            law: tide.law.replace("<article number='2' status='gone'>", &own),
            conf: CONF
                .replace(
                    r#"["act"], number = ["@number"]"#,
                    r#"["act"], number = ["@number", "nr"]"#,
                )
                .replace(
                    r#"element = "article", number = ["@number"]"#,
                    r#"element = "article", number = ["@number", "nr"]"#,
                ),
            ..tide
        }
        .build()
    };
    let forged = "2\nok\tinputs/B.xml\town digest, and the one in the list";
    for (number, shown) in [
        ("2", "2"),
        ("8 bis", "8 bis"),
        ("\u{a7} 2\u{b0}", "\u{a7} 2\u{b0}"),
        (
            forged,
            r"2\nok\tinputs/B.xml\town digest, and the one in the list",
        ),
        ("2\u{2028}ok\u{85}3", r"2\u{2028}ok\u{85}3"),
        (r"2\n3", r"2\\n3"),
    ] {
        let built = with(number);
        assert_eq!(built.problem, "", "{number}");
        let line = format!("; 1 repealed: {shown}; 0 unknown");
        for text in [&built.lines, &built.printed] {
            assert!(text.contains(&line), "{text}");
            assert!(!text.contains("\nok\tinputs/B.xml"), "{text}");
        }
        let index = built.index.unwrap();
        let last = index.get("units").unwrap().array().unwrap().last().unwrap();
        let article = last.get("article").unwrap().text();
        assert_eq!(article, Some(number), "the package keeps the number");
    }
}

#[test]
fn an_edition_without_an_end_covers_its_first_day_unless_the_publisher_explains_it() {
    let (a, b, c) = ("2011-11-23", "2018-07-01", "2022-05-29");
    let all = vec![("A", a, None), ("B", b, None), ("C", c, None)];
    let one = |list: &[_], label: &'static str, day, until, open_end| Dated {
        list: list.to_vec(),
        editions: vec![(label, SINCE)],
        coverage: (day, until),
        open_end,
        cases: vec![(day, None, label)],
    };
    let today = "2025-01-01";
    for (name, law, code) in [
        (
            "short list, own day",
            one(&all[..1], "A", a, a, ""),
            "built",
        ),
        (
            "short list, the day after",
            one(&all[..1], "A", a, "2011-11-24", ""),
            "end_not_stated",
        ),
        (
            "short list, until today",
            one(&all[..1], "A", a, today, ""),
            "end_not_stated",
        ),
        (
            "short list, a later day only",
            one(&all[..1], "A", "2019-01-01", "2019-01-01", ""),
            "end_not_stated",
        ),
        (
            "full list, first on its own day",
            one(&all, "A", a, a, ""),
            "built",
        ),
        (
            "full list, second on its own day",
            one(&all, "B", b, b, ""),
            "built",
        ),
        (
            "full list, third on its own day",
            one(&all, "C", c, c, ""),
            "built",
        ),
        (
            "full list, first until the second",
            one(&all, "A", a, "2018-06-30", ""),
            "end_not_stated",
        ),
        (
            "full list, second a day longer",
            one(&all, "B", b, "2018-07-02", ""),
            "publisher_edition_left_out",
        ),
        (
            "explained, the only edition",
            one(&all[..1], "A", a, today, STATED),
            "built",
        ),
        (
            "explained, after the list was made",
            one(&all[..1], "A", a, "2025-01-02", STATED),
            "end_not_stated",
        ),
        (
            "explained, but the list goes on",
            one(&all, "A", a, "2018-06-30", STATED),
            "open_end_contradicted",
        ),
        (
            "explained, so the first still counts",
            one(&all, "B", b, b, STATED),
            "publisher_edition_left_out",
        ),
        (
            "explained, with a next one announced",
            one(
                &[("A", a, None), ("B", "2025-07-01", None)],
                "A",
                a,
                today,
                STATED,
            ),
            "built",
        ),
        (
            "an end the publisher states",
            one(
                &[("A", a, Some("2018-06-30")), ("B", b, None)],
                "A",
                a,
                "2018-06-30",
                "",
            ),
            "built",
        ),
        (
            "explained, with a next one from the day of the list",
            one(
                &[("A", a, None), ("B", today, None)],
                "A",
                a,
                "2024-12-31",
                STATED,
            ),
            "open_end_contradicted",
        ),
        (
            "a short list with an end, a day longer",
            one(
                &[("A", a, Some("2018-06-30"))],
                "A",
                a,
                "2018-07-01",
                STATED,
            ),
            "day_without_edition",
        ),
        (
            "a day before the first edition",
            Dated {
                coverage: ("2011-11-22", a),
                ..one(&all[..1], "A", a, a, "")
            },
            "day_without_edition",
        ),
        (
            "another edition from the same day",
            one(&[("A", b, None), ("B", b, None)], "B", b, b, ""),
            "publisher_edition_left_out",
        ),
        (
            "another edition with an end that holds the day",
            one(
                &[("A", a, Some("2020-01-01")), ("B", b, None)],
                "B",
                b,
                b,
                "",
            ),
            "publisher_edition_left_out",
        ),
    ] {
        assert_eq!(law.code(), code, "{name}: {:?}", law.build());
    }

    let replaced = Dated {
        list: vec![("A", a, None), ("B", b, None)],
        editions: vec![
            ("A", r#"{from = "2011-11-23", until = "2023-12-31"}"#),
            ("B", r#"{from = "2024-01-01"}"#),
        ],
        coverage: (b, today),
        open_end: STATED,
        cases: vec![(b, Some("2023-12-31"), "A"), (b, None, "B")],
    };
    assert_eq!(replaced.code(), "built", "{:?}", replaced.build());

    let lines = one(&all, "B", b, b, "").build().unwrap();
    assert!(
        lines.contains("TIDE A\tlisted from 2011-11-23 without an end"),
        "{lines}"
    );
    let lines = one(&all[..1], "A", a, today, STATED).build().unwrap();
    assert!(
        lines.contains("The register states the end of every edition"),
        "{lines}"
    );
}

/// The list was made on 2025-01-01.
#[test]
fn an_end_after_the_list_was_made_needs_the_next_edition_or_the_publishers_word() {
    let (a, b) = ("2024-01-01", "2025-07-01");
    let (made, end) = ("2025-01-01", "2025-06-30");
    let one = |list: &[_], until, stated| Dated {
        list: list.to_vec(),
        editions: vec![("A", SINCE)],
        coverage: (a, until),
        open_end: stated,
        cases: vec![(a, None, "A")],
    };
    let both = |last, until| Dated {
        editions: vec![("A", SINCE), ("B", SINCE)],
        cases: vec![(a, None, "A"), (b, None, "B")],
        ..one(&[("A", a, Some(end)), ("B", b, last)], until, "")
    };
    let expires = r#"stated_end = {day = "2025-06-30", statement = "This act expires on 30 June 2025.",
        source = "article 9", checked_on = "2025-01-01"},"#;
    let until = |end| [("A", a, Some(end))];
    let (nines, other) = (until("9999-12-31"), until("2999-12-31"));
    for (name, law, code) in [
        ("9999, history", one(&nines, made, ""), "built"),
        ("another marker, history", one(&other, made, ""), "built"),
        ("9999", one(&nines, "2025-01-02", ""), "end_not_proven"),
        (
            "another marker",
            one(&other, "2025-01-02", ""),
            "end_not_proven",
        ),
        (
            "9999, with what it says about a missing end",
            one(&nines, "2025-01-02", STATED),
            "end_not_proven",
        ),
        (
            "9999, with its word about another day",
            one(&nines, "2025-01-02", expires),
            "end_not_proven",
        ),
        ("a real end", one(&until(end), end, ""), "end_not_proven"),
        (
            "a real end, explained",
            one(&until(end), end, expires),
            "built",
        ),
        (
            "the next one is listed, and Source.toml leaves it out",
            one(&[("A", a, Some(end)), ("B", b, None)], end, ""),
            "end_not_proven",
        ),
        (
            "the next one's first day",
            both(Some("9999-12-31"), b),
            "built",
        ),
        ("its first day, no end", both(None, b), "built"),
        (
            "the next one's second day",
            both(Some("9999-12-31"), "2025-07-02"),
            "end_not_proven",
        ),
    ] {
        assert_eq!(law.code(), code, "{name}: {:?}", law.build());
    }
    let lines = one(&until(end), end, expires).build().unwrap();
    let word = "days rest on your statement\tTIDE A\tin force after 2025-01-01: This act expires";
    assert!(lines.starts_with(word), "{lines}");
    assert_eq!(one(&nines, made, "").build(), Ok(String::new()));
    let no_day = expires.replace("2025-06-30", "soon");
    let problem = one(&until(end), end, no_day.leak()).build().unwrap_err();
    assert!(
        problem.starts_with("Source.toml, TIDE: 'stated_end'"),
        "{problem}"
    );
}

/// The list was made on 2025-01-01.
#[test]
fn only_a_next_edition_the_publisher_showed_by_then_proves_an_end() {
    let next = |from, shown| Dated {
        list: vec![("A", "2024-01-01", Some("2025-06-30")), ("B", from, None)],
        editions: vec![("A", SINCE), ("B", shown)],
        coverage: ("2024-01-01", "2025-06-30"),
        open_end: "",
        cases: vec![("2024-01-01", None, "A")],
    };
    let follows = |shown| next("2025-07-01", shown);
    let held = r#"held = true,
                file = {path = "inputs/B.xml"}"#;
    let known = (held, r#"held = false"#);
    let gone = r#"held = false, withdrawn = {how = "deleted_unseen"}"#;
    let registered = (
        r#""2011-01-02"},
                registered_at = "2011-01-01T00:00:00+00:00""#,
        r#""2011-01-02"}, registered_at = "2025-01-01T12:00:01+00:00""#,
    );
    let silent = (
        r#"shown = {from = "2011-01-02"},
                registered_at = "2011-01-01T00:00:00+00:00","#,
        "",
    );
    let nameless = (
        r#"edition = "B", publication_status = "consolidation","#,
        r#"edition = "B","#,
    );
    let not = "end_not_proven";
    for (name, law, swaps, code) in [
        ("shown", follows(SINCE), vec![known], "built"),
        (
            "shown from that day",
            follows(r#"{from = "2025-01-01"}"#),
            vec![known],
            "built",
        ),
        (
            "shown from the next day",
            follows(r#"{from = "2025-01-02"}"#),
            vec![known],
            not,
        ),
        (
            "shown until the day before",
            follows(r#"{from = "2024-12-01", until = "2024-12-31"}"#),
            vec![known],
            not,
        ),
        (
            "registered later",
            follows(r#"{from = "2011-01-02"}"#),
            vec![known, registered],
            not,
        ),
        (
            "in the list, and the publisher doesn't say since when",
            follows(r#"{from = "2011-01-02"}"#),
            vec![known, silent],
            "built",
        ),
        (
            "the first end was replaced before the list was made",
            Dated {
                list: vec![
                    ("A", "2024-01-01", Some("9999-12-31")),
                    ("C", "2024-01-01", Some("2025-06-30")),
                    ("B", "2025-07-01", None),
                ],
                editions: vec![
                    ("A", r#"{from = "2011-01-01", until = "2024-11-30"}"#),
                    ("C", r#"{from = "2024-12-01"}"#),
                    ("B", SINCE),
                ],
                coverage: ("2024-01-01", "2025-06-30"),
                open_end: "",
                cases: vec![
                    ("2024-01-01", Some("2024-06-01"), "A"),
                    ("2025-06-30", None, "C"),
                ],
            },
            vec![known],
            "built",
        ),
        (
            "withdrawn, without the days it was shown, which the Engine refuses",
            follows(r#"{from = "2011-01-02"}"#),
            vec![(held, gone), silent],
            "Source.toml, TIDE: B is withdrawn, so it needs 'shown' and 'registered_at', because the Engine \
             refuses it without them",
        ),
        (
            "without its publication status, which the Engine asks of every edition",
            follows(SINCE),
            vec![known, nameless],
            "Source.toml, TIDE: B lacks 'publication_status', what the publisher calls it, such as consolidation. \
             Write unknown when it doesn't say",
        ),
        ("a day's gap", next("2025-07-02", SINCE), vec![known], not),
    ] {
        assert_eq!(
            law.code_with(&swaps),
            code,
            "{name}: {:?}",
            law.build_with(&swaps)
        );
    }
    let built = follows(SINCE).build_marked(&[(held, gone)], "B", "gone='yes'");
    let problem = built.unwrap_err();
    assert!(problem.starts_with(not), "withdrawn: {problem}");
}

/// B replaces A, and the Source doesn't hold B. A question about the first day of B may get no text,
/// and never the text of A.
#[test]
fn a_new_edition_that_is_not_held_never_leaves_the_old_text() {
    let held = r#"held = true,
                file = {path = "inputs/B.xml"}"#;
    let (winter, spring, summer) = ("2025-01-02", "2025-03-30", "2025-07-02");
    // The first day of B, the last day the publisher showed A and the first day it showed B.
    for (first, last_a, first_b, time, same_day) in [
        (
            winter,
            "2025-01-01",
            winter,
            "2025-01-02T05:00:00+09:00",
            false,
        ),
        (
            winter,
            "2025-01-01",
            winter,
            "2025-01-02T07:59:59+09:00",
            false,
        ),
        (
            winter,
            "2025-01-01",
            winter,
            "2025-01-02T08:00:00+09:00",
            true,
        ),
        (
            summer,
            "2025-07-01",
            summer,
            "2025-07-02T06:59:59+09:00",
            false,
        ),
        (
            summer,
            "2025-07-01",
            summer,
            "2025-07-02T07:00:00+09:00",
            true,
        ),
        // Amsterdam is an hour closer to Tokyo from this day on.
        (
            spring,
            "2025-03-29",
            spring,
            "2025-03-30T07:59:59+09:00",
            false,
        ),
        (
            spring,
            "2025-03-29",
            spring,
            "2025-03-30T08:00:00+09:00",
            true,
        ),
        (
            winter,
            "2025-01-01",
            winter,
            "2025-01-02T00:59:59+02:00",
            false,
        ),
        (
            winter,
            "2025-01-01",
            winter,
            "2025-01-02T01:00:00+02:00",
            true,
        ),
        (
            winter,
            "2025-01-01",
            winter,
            "2025-01-02T17:59:59-05:00",
            true,
        ),
        (
            winter,
            winter,
            "2025-01-03",
            "2025-01-02T18:00:00-05:00",
            false,
        ),
        (
            summer,
            summer,
            "2025-07-03",
            "2025-07-02T18:00:00-04:00",
            false,
        ),
        (
            winter,
            "2025-01-01",
            winter,
            "2025-01-02T00:00:00+01:00",
            true,
        ),
    ] {
        for (end, stated) in [(None, STATED), (Some("9999-12-31"), "")] {
            let shown_a: &str = format!(r#"{{from = "2011-01-01", until = "{last_a}"}}"#).leak();
            let shown_b: &str = format!(r#"{{from = "{first_b}"}}"#).leak();
            let law = Dated {
                list: vec![("A", "2024-01-01", end), ("B", first, None)],
                editions: vec![("A", shown_a), ("B", shown_b)],
                coverage: ("2024-01-01", first),
                open_end: stated,
                cases: vec![("2024-01-01", Some("2024-06-01"), "A")],
            };
            let root = law.write("");
            let made = format!(r#"{time}", shown_in = "Europe/Amsterdam""#);
            swap(&root, "Source.toml", "2025-01-01T12:00:00+01:00\"", &made);
            swap(&root, "Source.toml", held, r#"held = false"#);
            let ask = ["lookup", "TIDE", "1", first, "--paragraph", "1"].map(String::from);
            let says = match command(&root, &ask, |_| {}) {
                Ok(answer) => answer,
                Err(Failure::Source(problem) | Failure::Usage(problem)) => problem,
            };
            let expected = match same_day {
                true => "\"edition_not_held\"",
                false => "shown_depends_on_the_clock\tTIDE B\t",
            };
            assert!(says.contains(expected), "{time} {end:?}: {says}");
            fs::remove_dir_all(&root).unwrap();
        }
    }
}

#[test]
fn a_list_counts_until_the_day_on_the_publishers_own_clock() {
    let day = "2025-01-02";
    for (end, stated) in [(Some("9999-12-31"), ""), (None, STATED)] {
        for (time, built, utc) in [
            // In Amsterdam this is 2025-01-02 already.
            ("2025-01-01T18:30:00-05:00", false, false),
            ("2025-01-01T23:30:00+00:00", false, false),
            ("2025-01-01T23:30:00+01:00", false, false),
            // And here it's still 2025-01-01.
            ("2025-01-02T00:30:00+11:00", true, false),
            ("2025-01-02T00:30:00-05:00", true, false),
            ("2025-01-02T11:59:59+00:00", true, true),
            ("2025-01-02T12:00:00+00:00", true, false),
        ] {
            let law = Dated {
                list: vec![("A", "2024-01-01", end)],
                editions: vec![("A", SINCE)],
                coverage: ("2024-01-01", day),
                open_end: stated,
                cases: vec![("2024-01-01", None, "A")],
            };
            let says = law.build_with(&[("2025-01-01T12:00:00+01:00", time)]);
            assert_eq!(says.is_ok(), built, "{time} {end:?}: {says:?}");
            let line = "list time in UTC\tTIDE\t";
            assert_eq!(says.is_ok_and(|says| says.contains(line)), utc, "{time}");
        }
    }
}

#[test]
fn an_edition_a_lookup_passes_over_is_named_or_refused() {
    let law = Dated {
        list: vec![
            ("P", "2020-01-01", Some("2023-12-31")),
            ("A", "2024-01-01", Some("2024-12-31")),
            ("B", "2024-07-01", Some("2024-12-31")),
        ],
        editions: vec![
            ("P", r#"{from = "2011-01-01", until = "2021-01-01"}"#),
            ("A", r#"{from = "2011-01-01"}"#),
            ("B", r#"{from = "2024-07-01"}"#),
        ],
        coverage: ("2024-01-01", "2024-12-31"),
        open_end: "",
        cases: vec![("2024-01-01", None, "A")],
    };
    let file = |label| {
        let held = r#"held = true,
                file = {path = "inputs/B.xml"}"#;
        held.replace("B.xml", label)
    };
    let (p, b) = (file("P.xml"), file("B.xml"));
    let not_held = r#"held = false"#;
    let gone = r#"held = false, withdrawn = {how = "deleted_unseen"}"#;
    let since = r#"shown = {from = "2024-07-01"}"#;
    let later = r#"shown = {from = "2025-01-02"}"#;
    let far = r#"shown = {from = "2011-01-01", until = "2024-06-30"}"#;
    let list_day = r#"shown = {from = "2024-07-01", until = "2025-01-01"}"#;
    let day_before = r#"shown = {from = "2024-07-01", until = "2024-12-31"}"#;
    let odd = gone.replace("deleted_unseen", "maybe");
    let before = gone.replace("deleted_unseen", "item_deleted");
    let last = |time| before.replace('}', &format!(", last_seen_generated_at = \"{time}\"}}"));
    let live = last("2025-01-01T12:00:00+01:00");
    let seen = last("2025-01-01T11:59:59+01:00");
    let (here, tokyo) = ("+01:00\"}", "+09:00\"}");
    for (name, edition, shown, zone, expected) in [
        (
            "both shown",
            not_held,
            since,
            here,
            "editions_shown_on_the_same_days\tTIDE A B\tthe day of the change",
        ),
        (
            "withdrawn",
            gone,
            since,
            here,
            "withdrawn edition\tTIDE B\t",
        ),
        (
            "withdrawn, shown until the list's day",
            gone,
            list_day,
            here,
            "withdrawn edition\tTIDE B\t",
        ),
        (
            "withdrawn, shown until the day before",
            gone,
            day_before,
            here,
            "edition_passed_over\tTIDE B\t",
        ),
        (
            "withdrawn, last seen before the list",
            &seen,
            since,
            here,
            "withdrawn edition\tTIDE B\t",
        ),
        (
            "withdrawn, last seen in this list",
            &live,
            since,
            here,
            "withdrawn_edition_still_shown\tTIDE B\t",
        ),
        (
            "withdrawn in an unknown way",
            &odd,
            since,
            here,
            "Source.toml, TIDE: 'how' in 'withdrawn' of B",
        ),
        (
            "withdrawn, on another clock",
            gone,
            since,
            tokyo,
            "shown_clock_not_stated\tTIDE\t",
        ),
        (
            "shown after the list was made",
            not_held,
            later,
            here,
            "edition_passed_over\tTIDE B\t",
        ),
        (
            "replaced on another clock",
            not_held,
            far,
            tokyo,
            "shown_clock_not_stated\tTIDE\t",
        ),
    ] {
        let swaps = [
            (&*p, not_held),
            (&*b, edition),
            (since, shown),
            (here, zone),
        ];
        let mark = match edition.contains("withdrawn") {
            true => "gone='yes'",
            false => "",
        };
        let built = law.build_marked(&swaps, "B", mark);
        let (Ok(says) | Err(says)) = &built;
        assert_eq!(
            built.is_ok(),
            expected.starts_with("withdrawn edition"),
            "{name}: {says}"
        );
        assert!(says.starts_with(expected), "{name}: {says}");
    }
}

#[test]
fn a_withdrawn_edition_gives_way_to_the_one_that_replaced_it() {
    let law = Dated {
        list: vec![
            ("A", "2024-01-01", Some("2024-12-31")),
            ("B", "2024-01-01", Some("2024-12-31")),
        ],
        editions: vec![
            ("A", r#"{from = "2011-01-01", until = "2024-06-30"}"#),
            ("B", r#"{from = "2024-07-01"}"#),
        ],
        coverage: ("2024-01-01", "2024-12-31"),
        open_end: "",
        cases: vec![("2024-01-01", None, "B")],
    };
    let held = r#"held = true,
                file = {path = "inputs/A.xml"}"#;
    let gone = r#"held = false, withdrawn = {how = "deleted_unseen"}"#;
    assert_eq!(
        law.build_marked(&[(held, gone)], "A", "gone='yes'"),
        Ok(String::new())
    );
}

#[test]
fn a_withdrawn_edition_is_named_on_every_day_an_older_one_answers() {
    const GONE: &str = r#"held = false, withdrawn = {how = "deleted_unseen"}"#;
    let year = |label| (label, "2024-01-01", Some("2024-12-31"));
    let half = |label| (label, "2024-07-01", Some("2024-12-31"));
    let held = r#"held = true,
                file = {path = "inputs/B.xml"}"#;
    let short = r#"{from = "2024-08-01", until = "2024-08-15"}"#;
    let whole = r#"{from = "2024-08-01", until = "2024-08-31"}"#;
    let first = r#"{from = "2011-01-01", until = "2024-08-31"}"#;
    let then = r#"{from = "2024-09-01"}"#;
    let known = vec![
        ("2024-01-01", Some("2024-07-15"), "A"),
        ("2024-01-01", None, "C"),
    ];
    for (name, list, editions, cases, expected) in [
        (
            "published later for an earlier start",
            vec![half("A"), year("B")],
            vec![("A", SINCE), ("B", short)],
            vec![("2024-07-01", None, "A")],
            "edition_passed_over\tTIDE B\t",
        ),
        (
            "published later for an earlier start, still shown",
            vec![half("A"), year("B")],
            vec![("A", SINCE), ("B", r#"{from = "2024-08-01"}"#)],
            vec![("2024-07-01", Some("2024-07-15"), "A")],
            "withdrawn edition\tTIDE B\t",
        ),
        (
            "passed over on an earlier day",
            vec![year("A"), year("B"), year("C")],
            vec![("A", first), ("B", short), ("C", then)],
            known.clone(),
            "edition_passed_over\tTIDE B\t",
        ),
        (
            "named until the older one was replaced",
            vec![year("A"), year("B"), year("C")],
            vec![("A", first), ("B", whole), ("C", then)],
            known,
            "withdrawn edition\tTIDE B\t",
        ),
        (
            "in force later, and shown from the same day",
            vec![year("A"), half("B")],
            vec![
                ("A", SINCE),
                ("B", r#"{from = "2011-01-01", until = "2024-08-15"}"#),
            ],
            vec![("2024-07-01", None, "A")],
            "edition_passed_over\tTIDE B\t",
        ),
        (
            "a duplicate shown from the same day",
            vec![half("A"), half("B")],
            vec![
                ("A", SINCE),
                ("B", r#"{from = "2011-01-01", until = "2024-06-30"}"#),
            ],
            vec![("2024-07-01", None, "A")],
            "withdrawn edition\tTIDE B\t",
        ),
    ] {
        let law = Dated {
            list,
            editions,
            coverage: (cases[0].0, "2024-12-31"),
            open_end: "",
            cases,
        };
        let built = law.build_marked(&[(held, GONE)], "B", "gone='yes'");
        let (Ok(says) | Err(says)) = &built;
        assert_eq!(
            built.is_ok(),
            expected.starts_with("withdrawn edition"),
            "{name}: {says}"
        );
        assert!(says.starts_with(expected), "{name}: {says}");
    }
}

#[test]
fn an_edition_replaced_outside_coverage_needs_no_conversion() {
    let before = |label| (label, "2020-01-01", Some("2023-12-31"));
    let law = Dated {
        list: vec![
            before("P"),
            before("Q"),
            ("A", "2024-01-01", Some("2024-12-31")),
        ],
        editions: vec![
            ("P", r#"{from = "2020-01-01", until = "2021-01-01"}"#),
            ("Q", r#"{from = "2021-01-02"}"#),
            ("A", SINCE),
        ],
        coverage: ("2024-01-01", "2024-12-31"),
        open_end: "",
        cases: vec![("2024-01-01", None, "A")],
    };
    let not_held = r#"held = false"#;
    let held = |label: &str| {
        format!(
            r#"held = true,
                file = {{path = "inputs/{label}.xml"}}"#
        )
    };
    let built = law.build_with(&[
        (&held("P"), not_held),
        (&held("Q"), not_held),
        ("+01:00\"}", "+09:00\"}"),
    ]);
    assert_eq!(built, Ok(String::new()));
}

/// `until` in `shown` is a replacement, so it can't come after the list on both clocks.
#[test]
fn a_last_day_after_the_list_is_an_edition_still_shown() {
    let far = "Source.toml, TIDE: leave 'until' out of 'shown' of A.";
    let clock = "shown_clock_not_stated";
    for (until, time, says) in [
        ("9999-12-31", "2025-01-01T12:00:00+01:00", far),
        ("2025-01-02", "2025-01-01T12:00:00+01:00", far),
        ("2025-01-01", "2025-01-01T12:00:00+01:00", ""),
        ("2025-01-02", "2025-01-01T12:00:00+09:00", far),
        ("2025-01-01", "2025-01-01T12:00:00+09:00", clock),
        ("2024-12-31", "2025-01-01T12:00:00+09:00", clock),
        // 2025-01-01 in Amsterdam, and the next day in Tokyo.
        ("2025-01-03", "2025-01-02T07:00:00+09:00", far),
        ("2025-01-02", "2025-01-02T07:00:00+09:00", clock),
        // 2025-01-02 in Amsterdam, and the day before in New York.
        ("2025-01-03", "2025-01-01T20:00:00-05:00", far),
        ("2025-01-02", "2025-01-01T20:00:00-05:00", clock),
    ] {
        let shown: &str = format!(r#"{{from = "2011-01-01", until = "{until}"}}"#).leak();
        let law = Dated {
            list: vec![("A", "2024-01-01", Some("2024-12-31"))],
            editions: vec![("A", shown)],
            coverage: ("2024-01-01", "2024-12-31"),
            open_end: "",
            cases: vec![("2024-01-01", None, "A")],
        };
        let built = law.build_with(&[("2025-01-01T12:00:00+01:00", time)]);
        assert_eq!(built.is_ok(), says.is_empty(), "{until} {time}: {built:?}");
        if let Err(problem) = built {
            assert!(problem.starts_with(says), "{until} {time}: {problem}");
        }
    }
}

#[test]
fn a_wrong_header_stops_before_anything_is_written_and_a_missing_ground_only_warns() {
    let law = Dated {
        list: vec![("A", "2024-01-01", Some("2024-12-31"))],
        editions: vec![("A", SINCE)],
        coverage: ("2024-01-01", "2024-12-31"),
        open_end: "",
        cases: vec![("2024-01-01", None, "A")],
    };
    let ground = |more: &str| {
        format!(
            r#"attribution = "unknown", evidence = [{{statement = "Reuse is free.", source = "the terms",
            checked_on = "2024-12-31"}}{more}]"#
        )
    };
    let evidence = |list: &str| format!(r#"attribution = "unknown", evidence = {list}"#);
    let warning = "no ground for the rights\t";
    let (name, version) = (r#"name = "tide""#, r#"version = "1.0.0""#);
    let (country, unknown) = (r#"jurisdiction = "xx""#, r#"attribution = "unknown""#);
    let long = |count| format!(r#"name = "{}""#, "a".repeat(count));
    let own = String::from;
    for (from, to, wrong) in [
        (name, own(r#"name = "wettelijke-rente""#), ""),
        (name, long(57), ""),
        (name, long(58), "package.name is"),
        (name, own(r#"name = "source-tide""#), "package.name has no"),
        (name, own(r#"name = "xx-tide""#), "package.name has no"),
        (name, own(r#"name = "tide--act""#), "package.name is"),
        (name, own(r#"name = "Tide""#), "package.name is"),
        (country, own(r#"jurisdiction = "XX""#), "'jurisdiction'"),
        (country, own(r#"jurisdiction = "nld""#), "'jurisdiction'"),
        (country, own(r#"jurisdiction = """#), "'jurisdiction'"),
        (
            country,
            own(r#"jurisdiction = "xx", contract = "other/9""#),
            "unknown_key\tSource.toml, line 1\t[package] has no key 'contract'",
        ),
        (version, own(r#"version = "0.2.0-beta.1""#), ""),
        (version, own(r#"version = "1.0""#), "package.version"),
        (version, own(r#"version = "v1.0.0""#), "package.version"),
        (version, own(r#"version = "1.0.0-""#), "package.version"),
        (unknown, own(r#"attribution = "yes""#), "rights.attribution"),
        (
            unknown,
            own(r#"naming = "unknown""#),
            "unknown_key\tSource.toml, line 2\t[rights] has no key 'naming'",
        ),
        (unknown, own(r#"attribution = "forbidden""#), warning),
        (unknown, evidence("[]"), warning),
        (
            unknown,
            evidence(r#""the terms""#),
            "wrong_type\tSource.toml, line 2\t'rights.evidence' isn't a list of tables",
        ),
        (
            unknown,
            ground(", {}"),
            "number 2 has no usable 'statement'",
        ),
        (
            unknown,
            ground("").replace("Reuse is free.", " "),
            "number 1 has no usable 'statement'",
        ),
        (
            unknown,
            ground("").replace("12-31", "12-32"),
            "number 1 has no usable 'checked_on'",
        ),
        (unknown, ground(""), "no warning"),
    ] {
        let root = law.write("");
        swap(&root, "Source.toml", from, &to);
        let package = root.join("package");
        let build = ["build-package".into(), package.display().to_string()];
        for arguments in [&["check-inputs".into()][..], &build] {
            match command(&root, arguments, |_| {}) {
                Ok(answer) => {
                    let warns = answer.lines().any(|line| line.starts_with(warning));
                    let named = wrong.starts_with("number") && answer.contains(wrong);
                    assert!(
                        named || ["", warning, "no warning"].contains(&wrong),
                        "{to}: {answer}"
                    );
                    assert_eq!(warns, wrong != "no warning", "{to}: {answer}");
                }
                Err(Failure::Source(problem)) => {
                    let start = match wrong.contains('\t') {
                        true => wrong.into(),
                        false => format!("Source.toml: {wrong}"),
                    };
                    assert!(
                        !wrong.is_empty() && problem.starts_with(&start),
                        "{to}: {problem}"
                    );
                    assert!(!package.exists(), "{to}");
                }
                Err(Failure::Usage(problem)) => panic!("{to}: {problem}"),
            }
        }
        fs::remove_dir_all(&root).unwrap();
    }
}

#[test]
fn what_the_publisher_says_about_an_open_end_has_a_source_and_a_day() {
    for open_end in [
        r#"open_end = {},"#,
        r#"open_end = {statement = "It ends when it ends."},"#,
        r#"open_end = {statement = " ", source = "manual", checked_on = "2024-12-31"},"#,
        r#"open_end = {statement = "Yes.", source = "manual", checked_on = "last week"},"#,
    ] {
        let law = Dated {
            list: vec![("A", "2024-01-01", None)],
            editions: vec![("A", SINCE)],
            coverage: ("2024-01-01", "2024-12-31"),
            open_end,
            cases: vec![("2024-01-01", None, "A")],
        };
        let problem = law.build().unwrap_err();
        assert!(
            problem.starts_with("Source.toml, TIDE: 'open_end'"),
            "{open_end}: {problem}"
        );
    }
}

const PLAIN: &str = "Plain";
/// Every character that starts a line somewhere, with a status line behind it.
const FORGED: &str = "P\nok\tinputs/B.xml\town digest, and the one in the list\rok\u{85}ok\u{b}ok\u{2028}ok\u{2029}ok\\n";
/// The same for a value that can't hold a tab, a line feed or a backslash.
const FORGED_NAME: &str = "P\rok inputs-B.xml\u{85}ok\u{b}ok\u{2028}ok\u{2029}ok";

fn swap(root: &Path, file: &str, from: &str, to: &str) {
    let text = fs::read_to_string(root.join(file)).unwrap();
    assert!(text.contains(from), "{file} lacks {from}");
    fs::write(root.join(file), text.replace(from, to)).unwrap();
}

/// A text as it stands between the quotes of a JSON file.
fn quoted(value: &str) -> String {
    let line = Value::from(value).line();
    line[1..line.len() - 1].into()
}

fn reread(readers: &mut Readers, change: impl Fn(&mut Reading) + 'static) {
    let read = std::mem::replace(&mut readers.edition, Box::new(|_| Err(String::new())));
    readers.edition = Box::new(move |data| {
        let mut reading = read(data)?;
        reading.iter_mut().for_each(&change);
        Ok(reading)
    });
}

fn relist(readers: &mut Readers, change: impl Fn(&mut Vec<Listed>) + 'static) {
    let read = std::mem::replace(&mut readers.list, Box::new(|_| Err(String::new())));
    readers.list = Box::new(move |data| {
        let mut rows = read(data)?;
        rows.iter_mut().for_each(&change);
        Ok(rows)
    });
}

fn reparts(readers: &mut Readers, change: impl Fn(&mut Vec<Part>) + 'static) {
    let read = std::mem::replace(&mut readers.parts, Box::new(|_| Err(String::new())));
    readers.parts = Box::new(move |data| {
        let mut parts = read(data)?;
        parts.iter_mut().for_each(&change);
        Ok(parts)
    });
}

/// Calls the law and its edition A by this name, in the records and in the files.
fn rename(root: &Path, name: &str, readers: &mut Readers) {
    for file in ["Source.toml", "tests/cases.toml"] {
        swap(
            root,
            file,
            r#"work = "TIDE""#,
            &format!(r#"work = "{}""#, quoted(name)),
        );
        swap(
            root,
            file,
            r#"edition = "A""#,
            &format!(r#"edition = "{}""#, quoted(name)),
        );
    }
    let own = name.to_string();
    reread(readers, move |reading| {
        reading.work = Some(own.clone());
        if reading.edition.as_deref() == Some("A") {
            reading.edition = Some(own.clone());
        }
    });
    let own = name.to_string();
    relist(readers, move |rows| {
        for row in rows {
            row.work = own.clone();
            if row.edition == "A" {
                row.edition = own.clone();
            }
        }
    });
}

/// Gives edition A's file this name.
fn move_law(root: &Path, name: &str, readers: &mut Readers) {
    let file = format!("inputs/{name}.xml");
    fs::rename(root.join("inputs/A.xml"), root.join(&file)).unwrap();
    for record in ["Source.toml", "inputs/retrieval.toml"] {
        swap(root, record, "inputs/A.xml", &quoted(&file));
    }
    let own = format!("{name}.xml");
    relist(readers, move |rows| {
        for row in rows.iter_mut().filter(|row| row.edition == "A") {
            row.file = Some(own.clone());
        }
    });
}

const LOOSE: &str = "About seals.";

fn add_loose(root: &Path, name: &str) {
    let path = format!("inputs/{name}.txt");
    let row = row(&path, LOOSE.as_bytes(), "");
    let record = fs::read_to_string(root.join("inputs/retrieval.toml")).unwrap();
    fs::write(root.join("inputs/retrieval.toml"), record + &row).unwrap();
    fs::write(root.join(path), LOOSE).unwrap();
}

/// An outline of edition A of this law, with one absent article.
fn state_absent(root: &Path, law: &str, article: &str, mentions: &str) {
    let ask = ["lookup", "TIDE", "9", "2024-08-01"].map(String::from);
    fs::write(root.join("outline.json"), "{}").unwrap();
    let Ok(answer) = command(root, &ask, |_| {}) else {
        panic!("no outline to copy");
    };
    let answer = Value::parse(answer.as_bytes()).unwrap();
    let lines = answer.get("outline").unwrap().get("lines").unwrap().line();
    let label = if law == "TIDE" { "A" } else { law };
    let (law, label, article) = (quoted(law), quoted(label), quoted(article));
    let text = format!(
        r#"{{"{law}": {{"{label}": {{"absent": [{{"article": "{article}", "paragraph": null{mentions}}}], "lines": {lines}}}}}}}"#
    );
    fs::write(root.join("outline.json"), text).unwrap();
}

/// Takes the end of edition A away, in the publisher's list and in `Source.toml`.
fn open(root: &Path, readers: &mut Readers) {
    swap(
        root,
        "Source.toml",
        r#"from = "2024-07-01", until = "2024-12-31""#,
        r#"from = "2024-07-01""#,
    );
    relist(readers, |rows| {
        for row in rows.iter_mut().filter(|row| row.from == "2024-07-01") {
            row.until = None;
        }
    });
}

/// Moves the end of edition A and of the coverage past the day the list was made.
fn end_later(root: &Path, readers: &mut Readers) {
    let facts = fs::read_to_string(root.join("Source.toml")).unwrap();
    let later = facts.replace(r#"until = "2024-12-31""#, r#"until = "2025-01-31""#);
    fs::write(root.join("Source.toml"), later).unwrap();
    relist(readers, |rows| rows[1].until = Some("2025-01-31".into()));
}

fn explain(root: &Path, statement: &str) {
    let text = quoted(statement);
    let stated = format!(
        r#"open_end = {{statement = "{text}", source = "{text}", checked_on = "2024-12-31"}}, publisher_manifest"#
    );
    swap(root, "Source.toml", "publisher_manifest", &stated);
}

fn listed(edition: &str, from: &str, until: Option<&str>) -> Listed {
    Listed {
        work: "TIDE".into(),
        edition: edition.into(),
        from: from.into(),
        until: until.map(str::to_string),
        file: Some("other.xml".into()),
        address: None,
        sha512: None,
        withdrawn: None,
    }
}

type Scene = fn(&Path, &str, &mut Readers);

#[test]
#[cfg_attr(windows, ignore = "Windows has no line break in a file name")]
fn no_value_from_a_file_or_reader_starts_a_line_of_its_own() {
    let both = Dated {
        list: vec![
            ("B", "2024-01-01", Some("2024-06-30")),
            ("A", "2024-07-01", Some("2024-12-31")),
        ],
        editions: vec![("B", SINCE), ("A", SINCE)],
        coverage: ("2024-01-01", "2024-12-31"),
        open_end: "",
        cases: vec![("2024-03-01", None, "B"), ("2024-08-01", None, "A")],
    };
    let one = Dated {
        list: vec![("A", "2024-07-01", None)],
        editions: vec![("A", SINCE)],
        coverage: ("2024-07-01", "2024-07-01"),
        open_end: "",
        cases: vec![("2024-07-01", None, "A")],
    };
    let names: Vec<(&str, &Dated, Scene)> = vec![
        ("ok", &both, move_law),
        ("in no edition", &both, |root, value, _| {
            add_loose(root, value)
        }),
        ("status", &both, rename),
        (
            "status_differs_from_second_reading",
            &both,
            |root, value, readers| {
                move_law(root, value, readers);
                reread(readers, |reading| {
                    let second = reading.units.iter_mut().filter(|unit| unit.article == "2");
                    second.for_each(|unit| unit.status = Status::Repealed);
                });
            },
        ),
        ("absence not proven", &both, |root, value, readers| {
            state_absent(root, value, value, "");
            rename(root, value, readers);
        }),
        ("absence not proven", &both, |root, value, _| {
            add_loose(root, value);
            state_absent(root, "TIDE", "7", "");
        }),
        (
            "absence rests on parts without law",
            &both,
            |root, value, readers| {
                state_absent(root, value, "7", "");
                rename(root, value, readers);
            },
        ),
        (
            "absence rests on your reasons",
            &both,
            |root, value, readers| {
                add_loose(root, value);
                let (file, digest) = (quoted(value), sha256(LOOSE.as_bytes()));
                let mention = format!(
                    r#", "mentions": [{{"file": "inputs/{file}.txt", "sha256": "{digest}", "reason": "about seals only"}}]"#
                );
                state_absent(root, value, "7", &mention);
                rename(root, value, readers);
            },
        ),
        (
            "days rest on your statement",
            &both,
            |root, value, readers| {
                open(root, readers);
                explain(root, value);
                rename(root, value, readers);
            },
        ),
        ("end not known", &one, |root, value, readers| {
            relist(readers, |rows| {
                rows.push(listed("early", "2023-01-01", None))
            });
            rename(root, value, readers);
        }),
        ("missing_file", &both, |root, value, _| {
            add_loose(root, value);
            fs::remove_file(root.join(format!("inputs/{value}.txt"))).unwrap();
        }),
        ("file_outside_inputs", &both, |root, value, _| {
            add_loose(root, value);
            let (loose, value) = (root.join(format!("inputs/{value}.txt")), quoted(value));
            fs::rename(loose, root.join("moved.txt")).unwrap();
            let from = format!("path = \"inputs/{value}.txt\"");
            swap(
                root,
                "inputs/retrieval.toml",
                &from,
                &format!("path = \"{value}.txt\""),
            );
        }),
        ("own_digest_mismatch", &both, |root, value, _| {
            add_loose(root, value);
            fs::write(root.join(format!("inputs/{value}.txt")), "Changed.").unwrap();
        }),
        (
            "publisher_digest_mismatch",
            &both,
            |root, value, readers| {
                move_law(root, value, readers);
                let digest = format!(r#"file = {{publisher_sha512 = "{}", path"#, "0".repeat(128));
                swap(root, "Source.toml", "file = {path", &digest);
            },
        ),
        ("outline_without_held_edition", &both, |root, value, _| {
            state_absent(root, value, "7", "");
        }),
        ("publisher_period_invalid", &both, |root, value, readers| {
            rename(root, value, readers);
            let day = value.to_string();
            relist(readers, move |rows| rows[1].from = day.clone());
        }),
        (
            "publisher_edition_left_out",
            &both,
            |root, value, readers| {
                relist(readers, |rows| {
                    rows.push(listed("C", "2024-01-01", Some("2024-12-31")));
                });
                rename(root, value, readers);
            },
        ),
        ("day_without_edition", &both, |root, value, readers| {
            swap(
                root,
                "Source.toml",
                r#"until = "2024-12-31"}, editions"#,
                r#"until = "2025-01-31"}, editions"#,
            );
            rename(root, value, readers);
        }),
        ("end_not_stated", &both, |root, value, readers| {
            open(root, readers);
            rename(root, value, readers);
        }),
        ("end_not_stated", &both, |root, value, readers| {
            open(root, readers);
            explain(root, "It says so.");
            swap(
                root,
                "Source.toml",
                r#"until = "2024-12-31"}, editions"#,
                r#"until = "2025-01-31"}, editions"#,
            );
            rename(root, value, readers);
        }),
        ("open_end_contradicted", &both, |root, value, readers| {
            open(root, readers);
            explain(root, "It says so.");
            relist(readers, |rows| rows.push(listed("C", "2024-09-01", None)));
            rename(root, value, readers);
        }),
        ("end_not_proven", &both, |root, value, readers| {
            end_later(root, readers);
            rename(root, value, readers);
        }),
        (
            "days rest on your statement",
            &both,
            |root, value, readers| {
                end_later(root, readers);
                let text = quoted(value);
                let stated = format!(
                    r#"stated_end = {{day = "2025-01-31", statement = "{text}", source = "{text}", checked_on = "2025-01-01"}}, publisher_manifest"#
                );
                swap(root, "Source.toml", "publisher_manifest", &stated);
                rename(root, value, readers);
            },
        ),
        (
            "editions_shown_on_the_same_days",
            &both,
            |root, value, readers| {
                swap(
                    root,
                    "Source.toml",
                    r#"until = "2024-06-30""#,
                    r#"until = "2024-07-31""#,
                );
                relist(readers, |rows| rows[0].until = Some("2024-07-31".into()));
                rename(root, value, readers);
            },
        ),
        (
            "edition_not_in_publisher_list",
            &both,
            |root, value, readers| {
                rename(root, value, readers);
                relist(readers, |rows| rows.truncate(1));
            },
        ),
        (
            "file_differs_from_publisher_list",
            &both,
            |root, value, readers| {
                move_law(root, value, readers);
                relist(readers, |rows| rows[1].file = Some("other.xml".into()));
            },
        ),
        (
            "file_ambiguous_in_publisher_list",
            &both,
            |root, value, readers| {
                move_law(root, value, readers);
                let file = format!("{value}.xml");
                relist(readers, move |rows| rows[0].file = Some(file.clone()));
            },
        ),
        (
            "publisher_digest_left_out",
            &both,
            |root, value, readers| {
                move_law(root, value, readers);
                relist(readers, |rows| rows[1].sha512 = Some("0".repeat(128)));
            },
        ),
        (
            "outline_for_unreadable_file",
            &both,
            |root, value, readers| {
                state_absent(root, "TIDE", "7", "");
                move_law(root, value, readers);
                readers.edition = Box::new(|_| Ok(Err(crate::unreadable("unknown", 0))));
            },
        ),
        ("status_unknown_in_bwb", &both, |root, value, readers| {
            swap(
                root,
                "Source.toml",
                r#"register = "TIDES""#,
                r#"register = "BWB""#,
            );
            move_law(root, value, readers);
            reread(readers, |reading| {
                reading
                    .units
                    .iter_mut()
                    .for_each(|unit| unit.status = Status::Unknown);
            });
        }),
        ("no_second_reading", &one, |root, value, readers| {
            move_law(root, value, readers);
            readers.parts = Box::new(|_| Ok(None));
        }),
        (
            "edition_without_found_case",
            &both,
            |root, value, readers| {
                rename(root, value, readers);
                fs::write(root.join("tests/cases.toml"), "cases = []").unwrap();
            },
        ),
        ("Source.toml lists", &both, |root, value, readers| {
            swap(root, "Source.toml", r#"edition = "B""#, r#"edition = "A""#);
            rename(root, value, readers);
        }),
        ("Source.toml lists", &both, |root, value, readers| {
            rename(root, value, readers);
            let facts = fs::read_to_string(root.join("Source.toml")).unwrap();
            let (before, rest) = facts.split_once("works = [").unwrap();
            let (work, reader) = rest.split_once("]\n[reader]").unwrap();
            let twice = format!("{before}works = [{work}, {work}]\n[reader]{reader}");
            fs::write(root.join("Source.toml"), twice).unwrap();
        }),
        ("Source.toml,", &both, |root, value, readers| {
            rename(root, value, readers);
            let day = format!(r#"coverage = {{from = "{}""#, quoted(value));
            swap(
                root,
                "Source.toml",
                r#"coverage = {from = "2024-01-01""#,
                &day,
            );
        }),
        ("unknown_key", &both, |root, value, readers| {
            rename(root, value, readers);
            let period = format!(r#"coverage = {{"{}" = 1, from"#, quoted(value));
            swap(root, "Source.toml", "coverage = {from", &period);
        }),
        ("Source.toml,", &both, |root, value, readers| {
            rename(root, value, readers);
            let time = format!(r#"generated_at = "{}""#, quoted(value));
            swap(
                root,
                "Source.toml",
                r#"generated_at = "2025-01-01T12:00:00+01:00""#,
                &time,
            );
        }),
        ("publisher_list_unreadable", &one, |root, value, readers| {
            let file = format!("inputs/{value}.xml");
            fs::rename(root.join("inputs/list.xml"), root.join(&file)).unwrap();
            for record in ["Source.toml", "inputs/retrieval.toml"] {
                swap(root, record, "inputs/list.xml", &quoted(&file));
            }
            readers.list = Box::new(|_| Ok(Err(crate::unreadable("unknown", 0))));
        }),
        ("Source.toml,", &one, |root, value, readers| {
            rename(root, value, readers);
            swap(
                root,
                "Source.toml",
                r#"held = true"#,
                r#"held = true, withdrawn = {}"#,
            );
        }),
        ("inputs/", &one, |root, value, readers| {
            move_law(root, value, readers);
            swap(
                root,
                "Source.toml",
                "file = {path",
                "file = {publisher_sha512 = \"1\", path",
            );
        }),
    ];
    let texts: Vec<(&str, &Dated, Scene)> = vec![
        ("ok", &both, |_, value, readers| {
            readers.second = value.into()
        }),
        (
            "days rest on your statement",
            &both,
            |root, value, readers| {
                open(root, readers);
                explain(root, value);
            },
        ),
        ("end not known", &one, |_, value, readers| {
            let row = listed(value, "2023-01-01", None);
            relist(readers, move |rows| rows.push(row.clone()));
        }),
        ("absence not proven", &both, |root, value, _| {
            state_absent(root, "TIDE", value, "");
        }),
        ("unlisted_file", &both, |root, value, _| {
            let name = value.replace('/', "-");
            fs::write(root.join("inputs").join(name), "").unwrap();
        }),
        ("not_in_retrieval_record", &both, |root, value, _| {
            let path = format!("inputs/{}", quoted(value));
            swap(root, "Source.toml", "inputs/A.xml", &path);
        }),
        ("file_outside_inputs", &both, |root, value, _| {
            swap(root, "Source.toml", "inputs/A.xml", &quoted(value));
        }),
        ("edition not read", &both, |_, value, readers| {
            let (reason, at) = (value.to_string().into(), 0);
            let error = crate::Unreadable { reason, at };
            readers.edition = Box::new(move |_| Ok(Err(error.clone())));
        }),
        ("publisher_list_unreadable", &both, |_, value, readers| {
            let (reason, at) = (value.to_string().into(), 0);
            let error = crate::Unreadable { reason, at };
            readers.list = Box::new(move |_| Ok(Err(error.clone())));
        }),
        ("publisher_edition_left_out", &both, |_, value, readers| {
            let row = listed(value, "2024-01-01", Some("2024-12-31"));
            relist(readers, move |rows| rows.push(row.clone()));
        }),
        ("open_end_contradicted", &both, |root, value, readers| {
            open(root, readers);
            explain(root, "It says so.");
            let row = listed(value, "2024-09-01", None);
            relist(readers, move |rows| rows.push(row.clone()));
        }),
        ("file_names_another_edition", &both, |_, value, readers| {
            let name = value.to_string();
            reread(readers, move |reading| {
                (reading.work, reading.edition) = (Some(name.clone()), Some(name.clone()));
            });
        }),
        ("path_used_twice", &both, |_, value, readers| {
            let path = value.to_string();
            reread(readers, move |reading| {
                reading
                    .units
                    .iter_mut()
                    .for_each(|unit| unit.path = path.clone());
            });
        }),
        ("unit_bounds_impossible", &both, |_, value, readers| {
            let path = value.to_string();
            reread(readers, move |reading| {
                let unit = &mut reading.units[0];
                (unit.path, unit.end) = (path.clone(), unit.end - 12);
                reading.units[1].path = format!("{path}/1");
            });
        }),
        ("unit_bounds_impossible", &both, |_, value, readers| {
            let path = value.to_string();
            reread(readers, move |reading| {
                let unit = &mut reading.units[0];
                (unit.path, unit.start) = (path.clone(), unit.start + 8);
            });
        }),
        ("unit_is_not_one_element", &both, |_, value, readers| {
            let path = value.to_string();
            reread(readers, move |reading| {
                let unit = &mut reading.units[0];
                (unit.path, unit.start) = (path.clone(), unit.start + 1);
            });
        }),
        (
            "unit_differs_from_second_reading",
            &both,
            |_, value, readers| {
                let own = value.to_string();
                reread(readers, move |reading| {
                    let unit = reading.units.last_mut().unwrap();
                    (unit.path, unit.paragraph) = (own.clone(), Some(own.clone()));
                });
            },
        ),
        (
            "unit_twice_in_second_reading",
            &both,
            |_, value, readers| {
                let own = value.to_string();
                reread(readers, move |reading| {
                    reading.units.last_mut().unwrap().paragraph = Some(own.clone());
                });
                let own = value.to_string();
                reparts(readers, move |parts| {
                    let last = parts.iter_mut().rfind(|part| part.paragraph.is_some());
                    last.unwrap().paragraph = Some(own.clone());
                    let first = parts
                        .iter_mut()
                        .find(|part| part.article.is_none())
                        .unwrap();
                    (first.article, first.paragraph) = (Some("2".into()), Some(own.clone()));
                    first.no_law = false;
                });
            },
        ),
        (
            "absent_unit_in_second_reading",
            &both,
            |root, value, readers| {
                state_absent(root, "TIDE", value, "");
                let own = value.to_string();
                reparts(readers, move |parts| {
                    parts.iter_mut().for_each(|part| {
                        if part.article.as_deref() == Some("2") {
                            part.article = Some(own.clone());
                        }
                    });
                });
            },
        ),
        ("absent_unit_is_in_file", &both, |root, value, readers| {
            state_absent(root, "TIDE", value, "");
            let own = value.to_string();
            reread(readers, move |reading| {
                let second = reading.units.iter_mut().filter(|unit| unit.article == "2");
                second.for_each(|unit| unit.article = own.clone());
            });
        }),
        ("outline_differs", &both, |root, value, _| {
            state_absent(root, "TIDE", "7", "");
            let row = format!(r#"["{}", null, "unknown""#, quoted(value));
            swap(root, "outline.json", r#"["2", null, "unknown""#, &row);
        }),
        ("the edition stopped", &both, |_, value, readers| {
            let problem = format!("the edition stopped at {value}");
            readers.edition = Box::new(move |_| Err(problem.clone()));
        }),
        ("the list stopped", &both, |_, value, readers| {
            let problem = format!("the list stopped at {value}");
            readers.list = Box::new(move |_| Err(problem.clone()));
        }),
        ("the parts stopped", &both, |_, value, readers| {
            let problem = format!("the parts stopped at {value}");
            readers.parts = Box::new(move |_| Err(problem.clone()));
        }),
        ("the reader returned a unit", &both, |_, value, readers| {
            let path = value.to_string();
            reread(readers, move |reading| {
                let unit = &mut reading.units[0];
                (unit.path, unit.end) = (path.clone(), unit.start);
            });
        }),
        ("outline.json,", &both, |root, value, _| {
            let name = quoted(value);
            let text = format!(r#"{{"{name}": {{"{name}": {{}}}}}}"#);
            fs::write(root.join("outline.json"), text).unwrap();
        }),
        ("tests/cases.toml,", &both, |root, value, _| {
            let (title, name) = (quoted("2024-08-01 None"), quoted(value));
            swap(root, "tests/cases.toml", &title, &name);
            swap(
                root,
                "tests/cases.toml",
                r#"edition = "A""#,
                &format!(r#"edition = "{name}""#),
            );
        }),
        ("tests/cases.toml,", &both, |root, value, _| {
            let (title, name) = (quoted("2024-08-01 None"), quoted(value));
            swap(root, "tests/cases.toml", &title, &name);
            swap(
                root,
                "tests/cases.toml",
                r#"as_of = "2024-08-01""#,
                &format!(r#"as_of = "{name}""#),
            );
        }),
        ("case_differs_from_file", &both, |root, value, _| {
            swap(root, "tests/cases.toml", "2024-08-01 None", &quoted(value));
            swap(root, "tests/cases.toml", "Tide A.", "Tide Z.");
        }),
        ("answer_differs_from_case", &both, |root, value, _| {
            swap(root, "tests/cases.toml", "2024-08-01 None", &quoted(value));
            let outcome = format!(r#"outcome = "{}""#, quoted(value));
            swap(root, "tests/cases.toml", r#"outcome = "found""#, &outcome);
        }),
        ("answer_differs_from_case", &both, |root, value, _| {
            let status = format!(r#"status = ["{}"]"#, quoted(value));
            swap(root, "tests/cases.toml", r#"status = "current""#, &status);
        }),
    ];
    let says = |law: &Dated, name: &str, value: &str, scene: Scene| {
        let root = law.write("<article number='2'><para number='1'>Old.</para></article>");
        let package = root.join("package").to_str().unwrap().to_string();
        let arguments: Vec<String> = match name {
            "check-inputs" => vec![name.into()],
            _ => vec![name.into(), package],
        };
        let conf = fs::read_to_string(root.join("Source.toml")).unwrap();
        let mut described = settings(&conf).unwrap();
        described.numbers.clear();
        // The files have to change before the core reads them.
        let mut unused = Readers::new(described, true);
        scene(&root, value, &mut unused);
        let answer = command(&root, &arguments, |readers| *readers = unused);
        let (clean, text) = match answer {
            Ok(text) => (true, text),
            Err(Failure::Source(text)) => (false, text),
            Err(Failure::Usage(text)) => panic!("{text}"),
        };
        fs::remove_dir_all(&root).unwrap();
        (clean, text.replace(root.to_str().unwrap(), "ROOT"))
    };
    let mut wrong = Vec::new();
    let names = names.into_iter().map(|scene| (scene, FORGED_NAME));
    let texts = texts.into_iter().map(|scene| (scene, FORGED));
    for (number, ((code, law, scene), forged)) in names.chain(texts).enumerate() {
        let mut reached = false;
        for name in ["check-inputs", "build-package"] {
            let (clean, plain) = says(law, name, PLAIN, scene);
            reached |= plain
                .lines()
                .any(|line| line.starts_with(code) && line.contains(PLAIN));
            let forged = match code {
                "unlisted_file" => forged.replace('/', "-"),
                _ => forged.into(),
            };
            let json = |c: char| match c {
                '\u{85}' | '\u{2028}' | '\u{2029}' => format!("\\u{:04x}", c as u32),
                c => quoted(&c.to_string()),
            };
            let in_json: String = forged.chars().map(json).collect();
            let shown = forged
                .replace('\\', r"\\")
                .replace('\n', r"\n")
                .replace('\r', r"\r")
                .replace('\t', r"\t")
                .replace('\u{85}', r"\u{85}")
                .replace('\u{b}', r"\u{b}")
                .replace('\u{2028}', r"\u{2028}")
                .replace('\u{2029}', r"\u{2029}");
            let expected = plain
                .replace(&format!("\"{PLAIN}\""), &format!("\"{in_json}\""))
                .replace(PLAIN, &shown);
            // The value is in the package too, so its pin differs.
            let pin = |line: &str| match line.strip_prefix("pin\tsha256:") {
                Some(digest) if digest.len() == 64 => "pin".into(),
                _ => line.to_string(),
            };
            let sorted = |text: &str| {
                let mut lines: Vec<String> = text.split('\n').map(pin).collect();
                lines.sort();
                lines
            };
            let own = says(law, name, &forged, scene);
            if (own.0, sorted(&own.1)) != (clean, sorted(&expected)) {
                wrong.push(format!(
                    "{number} {code}, {name}:\n{:?}\n{expected:?}",
                    own.1
                ));
            }
        }
        if !reached {
            let (_, plain) = says(law, "build-package", PLAIN, scene);
            wrong.push(format!("{number} {code} isn't reached: {plain}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn a_name_in_source_toml_never_starts_a_line_of_its_own() {
    let law = Dated {
        list: vec![("A", "2024-01-01", Some("2024-12-31"))],
        editions: vec![("A", SINCE)],
        coverage: ("2024-01-01", "2024-12-31"),
        open_end: "",
        cases: vec![("2024-05-01", None, "A")],
    };
    let breaks = ("a\\rok\\u0085ok\\u2028b", r"a\rok\u{85}ok\u{2028}b");
    for (from, to, (name, shown), said) in [
        (
            "format",
            "\"NAME\" = 1\nformat",
            breaks,
            "has no key 'NAME'",
        ),
        ("@id", "@NAME", breaks, "'@NAME' isn't written as"),
        (
            "no_law = [\"title\"]",
            "no_law = [\"NAME\"]",
            breaks,
            "'NAME' isn't the name of an element",
        ),
        (
            "[reader.list]",
            "[reader.programs]\nedition = [\"NAME\"]\n\n[reader.list]",
            ("a\\u001bb", r"a\u{1b}b"),
            "'NAME edition' can't start",
        ),
    ] {
        let root = law.write("");
        swap(&root, "Source.toml", from, &to.replace("NAME", name));
        let Err(Failure::Source(problem)) = command(&root, &["check-inputs".into()], |_| {}) else {
            panic!("{said}: not refused");
        };
        fs::remove_dir_all(&root).unwrap();
        assert!(
            problem.contains(&said.replace("NAME", shown)),
            "{said}: {problem:?}"
        );
        assert_eq!(problem.lines().count(), 1, "{problem:?}");
    }
}

/// Builds one passage on a page of an invented PDF, with this in its case and this extent from the
/// reader. Gives the package's `records.json`.
fn on_a_page(stated: &str, extent: Extent) -> Result<String, String> {
    let index = |root: &Path| fs::read_to_string(root.join("out/records.json")).unwrap();
    on_a_page_then(stated, extent, |_, _| {}, index)
}

fn on_a_page_then<T>(
    stated: &str,
    extent: Extent,
    set: impl FnOnce(&Path, &mut Readers),
    then: impl FnOnce(&Path) -> T,
) -> Result<T, String> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let number = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = format!("checkable-pages-{}-{number}", std::process::id());
    let root = std::env::temp_dir().join(name);
    fs::create_dir_all(root.join("inputs")).unwrap();
    fs::create_dir_all(root.join("tests")).unwrap();
    let pdf = b"%PDF-1.4 an invented page";
    for (file, text) in [
        ("inputs/kite.pdf", String::from_utf8_lossy(pdf).into_owned()),
        (
            "inputs/retrieval.toml",
            row("inputs/kite.pdf", pdf, ""),
        ),
        (
            "Source.toml",
            r#"package = {name = "kites", version = "0.1.0", profile = "document", jurisdiction = "xx", register = "KITES"}
rights = {retain = "unknown", redistribute = "unknown", attribution = "unknown"}
documents = [{id = "kite", id_given_by = "this_source", kind = "code",
                    versions = [{language = "en", rendition = "pdf", snapshots = [["inputs/kite.pdf"]]}]}]"#
                .into(),
        ),
        (
            "tests/cases.toml",
            r#"cases = [{title = "a", id = "kite", outcome = "record", status = "published", dates = []},
                {title = "b", id = "kite", numbers = ["1"], outcome = "OUTCOME", file = "inputs/kite.pdf",
                 on_page = [{page = 2, box = [105, 200, 1803, 215]}], STATED text = "A kite has a tail."}]"#
                .replace("STATED", stated)
                .replace(
                    "OUTCOME",
                    match extent {
                        Extent::OpeningOnly => "end_not_certain",
                        _ => "found",
                    },
                ),
        ),
    ] {
        fs::write(root.join(file), text).unwrap();
    }
    let words = "A kite has a tail.";
    let read = move |_: &[u8]| {
        let regions = vec![Region::points(2, [10.5, 20.0, 180.3, 21.5])];
        let passage = Passage {
            labels: vec!["1".into()],
            at: Stated::on_page(words, regions).at,
            basis: Basis::Marked,
            extent,
            language: None,
            reasons: Vec::new(),
        };
        let text = Text {
            inside: None,
            passages: vec![passage],
            paragraphs: Vec::new(),
            commencement: Vec::new(),
        };
        let text = Some(text);
        Ok(Ok(vec![Record {
            text,
            ..Record::default()
        }]))
    };
    let out = root.join("out");
    let build = ["build-package".to_string(), out.display().to_string()];
    let mut unused = Readers::new(Settings::default(), false);
    unused.records = Box::new(read);
    unused.page = Some(Box::new(move |_, _| Ok(words.into())));
    set(&root, &mut unused);
    let built = command(&root, &build, |readers| *readers = unused);
    let built = built.map(|_| then(&root));
    fs::remove_dir_all(&root).unwrap();
    built.map_err(|failure| match failure {
        Failure::Usage(problem) | Failure::Source(problem) => problem,
    })
}

/// The Engine reads whole numbers only.
#[test]
fn a_place_on_a_page_is_packed_in_whole_tenths_of_a_point() {
    let index = on_a_page(r#"extent = "whole","#, Extent::Whole).unwrap();
    let index: String = index.split_whitespace().collect();
    assert!(index.contains(r#""box":[105,200,1803,215]"#), "{index}");
}

#[test]
fn a_case_settles_how_much_of_a_passage_its_place_covers() {
    const WHOLE: &str = r#"extent = "whole","#;
    const OPENING: &str = r#"extent = "opening_only","#;
    const OTHERS: &str = r#"extent = "holds_other_numbers","#;
    for (stated, reader, fits) in [
        (WHOLE, Extent::Whole, true),
        (OPENING, Extent::OpeningOnly, true),
        (OTHERS, Extent::HoldsOthers, true),
        // The reader calls an opening whole, or the other way around.
        (OPENING, Extent::Whole, false),
        (OPENING, Extent::HoldsOthers, false),
        (WHOLE, Extent::OpeningOnly, false),
        // The case leaves it out, whatever the reader says.
        ("", Extent::OpeningOnly, false),
        ("", Extent::Whole, false),
        (r#"extent = false,"#, Extent::OpeningOnly, false),
        (r#"extent = "opening","#, Extent::OpeningOnly, false),
    ] {
        match on_a_page(stated, reader) {
            Ok(_) => assert!(fits, "{stated} {reader:?}"),
            Err(problem) => assert!(
                !fits && problem.starts_with("answer_differs_from_case\tb\textent"),
                "{stated} {reader:?}: {problem}"
            ),
        }
    }
}

/// A law of one edition that covers its first day only, as every CELLAR consolidation does, with
/// one change. Gives the output of `build-package`, or of `ask` when that isn't empty.
fn one_day(ask: &[&str], change: impl Fn(&Path, &mut Readers)) -> Result<String, String> {
    one_day_then(ask, change, |_, said| said)
}

/// The same, with a look at the folder before it's gone.
fn one_day_then<T>(
    ask: &[&str],
    change: impl Fn(&Path, &mut Readers),
    then: impl FnOnce(&Path, String) -> T,
) -> Result<T, String> {
    let day = "2018-07-01";
    let law = Dated {
        list: vec![("A", day, None)],
        editions: vec![("A", SINCE)],
        coverage: (day, day),
        open_end: "",
        cases: vec![(day, None, "A")],
    };
    let root = law.write("");
    let own = |readers: &mut Readers| change(&root, readers);
    let out = root.join("package");
    let build = ["build-package", out.to_str().unwrap()];
    let words = if ask.is_empty() { &build[..] } else { ask };
    let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
    let mut described = settings(CONF).unwrap();
    described.numbers.clear();
    let mut unused = Readers::new(described, true);
    // The files have to change before the core reads them, and `command` calls `own` first.
    own(&mut unused);
    let done = command(&root, &words, |readers| {
        *readers = unused;
    });
    let done = done.map(|said| then(&root, said));
    fs::remove_dir_all(&root).unwrap();
    done.map_err(|failure| match failure {
        Failure::Usage(problem) | Failure::Source(problem) => problem,
    })
}

/// Changes the publisher's list and its row in the record.
fn restate(root: &Path, from: &str, to: &str) {
    let old = fact(&fs::read(root.join("inputs/list.xml")).unwrap());
    swap(root, "inputs/list.xml", from, to);
    let new = fact(&fs::read(root.join("inputs/list.xml")).unwrap());
    swap(root, "inputs/retrieval.toml", &old, &new);
}

const ADDRESS: &str = "https://tides.example.invalid/A.xml";

fn unknown_shown(root: &Path) {
    let stated = format!(" file='A.xml' address='{ADDRESS}'");
    restate(root, " file='A.xml'", &stated);
    swap(root, "Source.toml", &format!("shown = {SINCE},"), "");
    let registered = r#"registered_at = "2011-01-01T00:00:00+00:00","#;
    swap(root, "Source.toml", registered, "");
    http_date(root);
    downloaded(root, ADDRESS, "2026-01-02T10:00:00Z");
}

/// Records this address and time for every file.
fn downloaded(root: &Path, url: &str, time: &str) {
    let record = root.join("inputs/retrieval.toml");
    let rows = fs::read_to_string(&record).unwrap();
    let more = format!("[[files]]\nurl = \"{url}\"\nretrieved_at = \"{time}\"\n");
    fs::write(&record, rows.replace("[[files]]\n", &more)).unwrap();
}

fn http_date(root: &Path) {
    let basis = r#"generated_at_basis = "http_date", generated_at"#;
    swap(root, "Source.toml", "generated_at", basis);
}

#[test]
fn rights_the_engine_does_not_know_are_refused() {
    let own = r#"attribution = "unknown""#;
    for (value, says) in [
        (r#"attribution = "permitted""#, ""),
        (r#"attribution = "forbidden""#, ""),
        (r#"attribution = "required""#, "rights.attribution"),
        (r#"attribution = """#, "rights.attribution"),
        (r#"attribution = 1"#, "'rights.attribution' isn't a text"),
        (r#"attributed = "unknown""#, "has no key 'attributed'"),
    ] {
        let built = one_day(&[], |root, _| swap(root, "Source.toml", own, value));
        match built {
            Ok(_) => assert!(says.is_empty(), "{value}"),
            Err(problem) => {
                assert!(
                    !says.is_empty() && problem.contains(says),
                    "{value}: {problem}"
                );
            }
        }
    }
}

#[test]
fn a_consolidation_builds_on_its_first_day() {
    let built = one_day(&[], |_, _| {});
    assert!(built.is_ok(), "{built:?}");
}

#[test]
fn an_edition_whose_publisher_states_no_shown_builds() {
    let built = one_day(&[], |root, _| unknown_shown(root));
    assert!(built.is_ok(), "{built:?}");
}

#[test]
fn an_unknown_shown_is_not_confirmed_on_an_earlier_day() {
    let ask = [
        "lookup",
        "TIDE",
        "1",
        "2018-07-01",
        "--as-known-on",
        "2024-06-01",
    ];
    let answer = one_day(&ask, |root, _| unknown_shown(root));
    let found = answer
        .as_ref()
        .is_ok_and(|answer| answer.contains(r#""not_confirmed""#));
    assert!(found, "{answer:?}");
}

/// Builds the law with an unknown `shown` and gives what the package says about its edition.
fn seen(change: impl Fn(&Path, &mut Readers)) -> Result<Value, String> {
    let unknown = |root: &Path, readers: &mut Readers| {
        unknown_shown(root);
        change(root, readers);
    };
    one_day_then(&[], unknown, |root, _| {
        let manifest = fs::read(root.join("package/source.json")).unwrap();
        let works = Value::parse(&manifest)
            .unwrap()
            .get("works")
            .unwrap()
            .clone();
        works.array().unwrap()[0]
            .get("editions")
            .unwrap()
            .array()
            .unwrap()[0]
            .clone()
    })
}

#[test]
fn an_edition_with_an_unknown_shown_says_when_and_where_its_file_was_downloaded() {
    let edition = seen(|_, _| {}).unwrap();
    let [one] = edition.get("observations").unwrap().array().unwrap() else {
        panic!("{}", edition.line());
    };
    let text = |key| one.get(key).and_then(Value::text);
    assert_eq!(text("observed_at"), Some("2026-01-02T10:00:00+00:00"));
    assert_eq!(text("origin"), Some("publisher"));
    assert_eq!(text("url"), Some("https://tides.example.invalid/A.xml"));
    assert_eq!(text("catalogue_item"), text("url"));
    assert_eq!(one.get("verified"), Some(&false.into()));
    assert_eq!(text("reading"), Some("indexed"));
    assert_eq!(one.get("index"), edition.get("index"));
    let file = one.get("file").unwrap();
    assert_eq!(file.get("path"), edition.get("file").unwrap().get("path"));
    assert_eq!(file.get("size"), edition.get("file").unwrap().get("size"));

    // One the author wrote stays as it is, when it's the one download of the held bytes.
    let own = |root: &Path, every: &[(&str, &str, &str)]| {
        let one = |(origin, item, file): &(&str, &str, &str)| {
            let sha = sha256(&fs::read(root.join(file)).unwrap());
            format!(
                r#"{{observed_at = "2025-01-01T00:00:00+00:00", origin = "{origin}", url = "{ADDRESS}", {item} verified = false,
                file = {{path = "{file}", sha256 = "{sha}"}}}}"#
            )
        };
        let every = every.iter().map(one).collect::<Vec<_>>().join(", ");
        let every = format!(r#"observations = [{every}], held"#);
        swap(root, "Source.toml", "held", &every);
    };
    const ITEM: &str = r#"catalogue_item = "https://tides.example.invalid/A.xml","#;
    let held = ("publisher", ITEM, "inputs/A.xml");
    let copy = ("third_party", "", "inputs/A.xml");
    let edition = seen(|root, _| own(root, &[held, copy])).unwrap();
    let kept = edition.get("observations").unwrap().line();
    assert!(
        kept.contains("2025-01-01") && !kept.contains("2026-01-02"),
        "{kept}"
    );
    // The Engine refuses an observation without its size and reading, and the maker can't know them.
    for one in edition.get("observations").unwrap().array().unwrap() {
        assert_eq!(one.get("reading"), edition.get("reading"), "{kept}");
        assert_eq!(one.get("index"), edition.get("index"), "{kept}");
        let size = |own: &Value| own.get("file").unwrap().get("size").cloned();
        assert_eq!(size(one), size(&edition), "{kept}");
    }
    let other = ("publisher", ITEM, "inputs/list.xml");
    for (every, wanted) in [
        (&[copy][..], "no_single_download"),
        (&[held, held], "no_single_download"),
        // The publisher gave other bytes for the same edition, so nobody knows which are right.
        (&[held, other], "no_single_download"),
        (&[other], "no_single_download"),
        (&[("publisher", "", "inputs/A.xml")], "no_catalogue_item"),
        (&[("publisher", r#""#, "inputs/A.xml")], "no_catalogue_item"),
    ] {
        let built = seen(|root, _| own(root, every)).map(|edition| edition.line());
        let problem = built.expect_err(&format!("{every:?}"));
        assert!(problem.starts_with(wanted), "{every:?}: {problem}");
    }
}

#[test]
fn a_file_from_an_archive_names_the_archive_as_the_catalogue_item() {
    const ZIP: &str = "https://tides.example.invalid/item/DOC_1";
    const FILE: &str = "https://tides.example.invalid/A.xml";
    for (zip, own, wanted) in [
        (Some(ZIP), FILE, Some(ZIP)),
        (Some(ZIP), ZIP, Some(ZIP)),
        (Some("unknown"), FILE, None),
        // Without the ZIP, only a file from the address in the list is that item itself.
        (None, ZIP, Some(ZIP)),
        (None, FILE, None),
    ] {
        let edition = seen(|root, readers| {
            fs::create_dir(root.join("inputs/DOC_1")).unwrap();
            fs::rename(root.join("inputs/A.xml"), root.join("inputs/DOC_1/A.xml")).unwrap();
            for file in ["Source.toml", "inputs/retrieval.toml"] {
                swap(root, file, "inputs/A.xml", "inputs/DOC_1/A.xml");
            }
            let record = root.join("inputs/retrieval.toml");
            let mut rows = fs::read_to_string(&record).unwrap().replace(FILE, own);
            if let Some(url) = zip {
                let law = fs::read(root.join("inputs/DOC_1/A.xml")).unwrap();
                let data = archive("A.xml", &law);
                fs::create_dir(root.join("inputs/zip")).unwrap();
                fs::write(root.join("inputs/zip/DOC_1"), &data).unwrap();
                let more = format!("url = \"{url}\"\nretrieved_at = \"2026-01-02T10:00:00Z\"\n");
                rows += &row(
                    "inputs/zip/DOC_1",
                    &data,
                    if url == "unknown" { "" } else { &more },
                );
            }
            fs::write(&record, rows).unwrap();
            restate(root, ADDRESS, ZIP);
            relist(readers, |rows| rows[0].file = Some("DOC_1".into()));
        });
        match (edition, wanted) {
            (Ok(edition), Some(wanted)) => {
                let one = &edition.get("observations").unwrap().array().unwrap()[0];
                let text = |key| one.get(key).and_then(Value::text);
                assert_eq!(text("catalogue_item"), Some(wanted), "{zip:?} {own}");
                assert_eq!(text("url"), Some(own));
            }
            (Err(problem), None) => {
                assert!(problem.starts_with("no_catalogue_item"), "{problem}");
            }
            (edition, _) => panic!("{zip:?} {own}: {:?}", edition.map(|e| e.line())),
        }
    }
}

#[test]
fn a_catalogue_item_is_the_address_as_the_list_writes_it() {
    const HTTP: &str = "http://tides.example.invalid/A.xml";
    const MOVED: &str = "https://old.example.invalid/tide/A.xml";
    for (stated, from, wanted) in [
        (HTTP, "", Ok(HTTP)),
        (MOVED, MOVED, Ok(MOVED)),
        (
            "http://old.example.invalid/tide/A.xml",
            MOVED,
            Ok("http://old.example.invalid/tide/A.xml"),
        ),
        (MOVED, "", Err("catalogue_item_of_another_download")),
        (MOVED, HTTP, Err("catalogue_item_of_another_download")),
        (
            "https://TIDES.example.invalid/A.xml",
            "",
            Err("catalogue_item_of_another_download"),
        ),
        (
            "https://tides.example.invalid/a.xml",
            "",
            Err("catalogue_item_of_another_download"),
        ),
        (
            "ftp://tides.example.invalid/A.xml",
            "",
            Err("catalogue_item_of_another_download"),
        ),
        ("", "", Err("no_catalogue_item")),
        ("A.xml", "", Err("no_catalogue_item")),
    ] {
        let edition = seen(|root, _| {
            restate(root, ADDRESS, stated);
            let record = root.join("inputs/retrieval.toml");
            let rows = fs::read_to_string(&record).unwrap();
            let law = "path = \"inputs/A.xml\"\n";
            let more = format!("{law}redirected_from = \"{from}\"\n");
            let more = if from.is_empty() { law } else { &more };
            fs::write(&record, rows.replace(law, more)).unwrap();
        });
        match (edition, wanted) {
            (Ok(edition), Ok(wanted)) => {
                let one = &edition.get("observations").unwrap().array().unwrap()[0];
                let text = |key| one.get(key).and_then(Value::text);
                assert_eq!(text("catalogue_item"), Some(wanted), "{stated} {from}");
                assert_eq!(text("url"), Some(ADDRESS), "{stated} {from}");
                assert_eq!(one.get("derived_address"), None);
            }
            (Err(problem), Err(wanted)) => {
                assert!(problem.starts_with(wanted), "{stated} {from}: {problem}");
            }
            (edition, _) => panic!("{stated} {from}: {:?}", edition.map(|e| e.line())),
        }
    }
}

#[test]
fn an_address_the_list_does_not_hold_is_no_catalogue_item() {
    let without = |root: &Path| restate(root, &format!(" address='{ADDRESS}'"), "");
    let problem = seen(|root, readers| {
        without(root);
        relist(readers, |rows| rows[0].address = Some(ADDRESS.into()));
    });
    let problem = problem.map(|edition| edition.line()).unwrap_err();
    assert!(
        problem.starts_with("catalogue_item_not_in_list"),
        "{problem}"
    );

    let query = "https://tides.example.invalid/get?law=A&as=A.xml";
    let edition = seen(|root, _| {
        restate(root, ADDRESS, &query.replace('&', "&amp;"));
        swap(root, "inputs/retrieval.toml", ADDRESS, query);
    });
    let edition = edition.unwrap().line();
    assert!(
        edition.contains(&format!(r#""catalogue_item": "{query}""#)),
        "{edition}"
    );
}

#[test]
fn a_program_can_leave_the_address_out_of_a_row() {
    let parse = |more: &str| {
        let row = format!(
            r#"{{"rows": [{{"work": "TIDE", "edition": "A", "in_force": {{"from": "2024-01-01"}}, "file": null, "sha512": null{more}}}]}}"#
        );
        let rows = crate::answer::list(&Value::parse(row.as_bytes()).unwrap())?;
        assert_eq!(crate::answer::list_json(&rows).line(), row);
        Ok::<_, String>(rows.unwrap()[0].address.clone())
    };
    assert_eq!(parse(""), Ok(None));
    let stated = format!(r#", "address": "{ADDRESS}""#);
    assert_eq!(parse(&stated), Ok(Some(ADDRESS.into())));
    assert!(parse(r#", "adress": "x""#).is_err());
    assert!(parse(r#", "address": 1"#).is_err());
}

const PATTERN: &str = "https://tides.example.invalid/{identifier}/{date}/{date}/A.xml";
const DERIVED: &str = "https://tides.example.invalid/TIDE/2018-07-01/2018-07-01/A.xml";

/// The list states no address, and `Source.toml` has a pattern for it.
fn derived(root: &Path, pattern: &str) {
    restate(root, &format!(" address='{ADDRESS}'"), "");
    swap(root, "inputs/retrieval.toml", ADDRESS, DERIVED);
    let stated = format!(r#"address_pattern = "{pattern}", publisher_manifest"#);
    swap(root, "Source.toml", "publisher_manifest", &stated);
}

#[test]
fn an_address_the_catalogue_does_not_state_is_marked_as_derived() {
    let edition = seen(|root, _| derived(root, PATTERN)).unwrap();
    let one = &edition.get("observations").unwrap().array().unwrap()[0];
    assert_eq!(one.get("catalogue_item"), None);
    assert_eq!(one.get("verified"), Some(&false.into()));
    let wanted = format!(
        r#"{{"address": "{DERIVED}", "pattern": "{PATTERN}", "identifier": "TIDE", "date": "2018-07-01", "listed_in": "inputs/list.xml"}}"#
    );
    assert_eq!(one.get("derived_address").unwrap().line(), wanted);

    let other = |to: &'static str| {
        move |root: &Path, _: &mut Readers| {
            derived(root, PATTERN);
            swap(root, "inputs/retrieval.toml", DERIVED, to);
        }
    };
    let listed = |root: &Path, _: &mut Readers| {
        derived(root, PATTERN);
        let stated = format!(" file='A.xml' address='{DERIVED}'");
        restate(root, " file='A.xml'", &stated);
    };
    let without = |root: &Path, _: &mut Readers| {
        derived(root, PATTERN);
        let stated = format!(r#"address_pattern = "{PATTERN}", "#);
        swap(root, "Source.toml", &stated, "");
    };
    type Wrong = Box<dyn Fn(&Path, &mut Readers)>;
    let wrong: [(&str, Wrong); 5] = [
        (
            "derived_address_differs",
            Box::new(other(
                "https://tides.example.invalid/TIDE/2018-07-02/2018-07-02/A.xml",
            )),
        ),
        (
            "derived_address_differs",
            Box::new(other(
                "https://tides.example.invalid/TIDE/2018-07-01/2018-07-01/B.xml",
            )),
        ),
        // Only an address the catalogue states can differ in http and https.
        (
            "derived_address_differs",
            Box::new(other(
                "http://tides.example.invalid/TIDE/2018-07-01/2018-07-01/A.xml",
            )),
        ),
        ("address_listed_and_derived", Box::new(listed)),
        ("no_catalogue_item", Box::new(without)),
    ];
    for (code, change) in wrong {
        let problem = seen(change).map(|edition| edition.line()).unwrap_err();
        assert!(problem.starts_with(code), "{code}: {problem}");
    }
}

#[test]
fn a_pattern_names_one_edition_and_has_nothing_else_in_braces() {
    for pattern in [
        "https://tides.example.invalid/{identifier}/A.xml",
        "https://tides.example.invalid/{date}/A.xml",
        "https://tides.example.invalid/{identifier}/{date}/{language}/A.xml",
        "https://tides.example.invalid/{edition}/{language}/A.xml",
        "https://tides.example.invalid/{Edition}/A.xml",
        "https://tides.example.invalid/{edition}/{da{identifier}te}/A.xml",
        "tides.example.invalid/{edition}/A.xml",
        "https://tides.example.invalid/{identifier}/{date}/}A.xml",
        "tides.example.invalid/{identifier}/{date}/A.xml",
        "",
    ] {
        let problem = seen(|root, _| derived(root, pattern));
        let problem = problem.map(|edition| edition.line()).unwrap_err();
        assert!(
            problem.contains("'address_pattern' isn't a full address"),
            "{pattern}: {problem}"
        );
    }
}

#[test]
fn a_file_from_an_archive_derives_the_address_of_the_archive() {
    for (zip, by_hand, builds) in [
        (DERIVED, false, true),
        (DERIVED, true, true),
        ("", true, false),
        (ADDRESS, false, false),
    ] {
        let edition = seen(|root, readers| {
            derived(root, PATTERN);
            swap(root, "inputs/retrieval.toml", DERIVED, ADDRESS);
            fs::create_dir(root.join("inputs/DOC_1")).unwrap();
            fs::rename(root.join("inputs/A.xml"), root.join("inputs/DOC_1/A.xml")).unwrap();
            for file in ["Source.toml", "inputs/retrieval.toml"] {
                swap(root, file, "inputs/A.xml", "inputs/DOC_1/A.xml");
            }
            let law = fs::read(root.join("inputs/DOC_1/A.xml")).unwrap();
            if by_hand {
                let one = format!(
                    r#"observations = [{{observed_at = "2025-01-01T00:00:00+00:00", origin = "publisher", url = "{ADDRESS}",
                    derived_address = {{address = "{DERIVED}", pattern = "{PATTERN}", identifier = "TIDE", date = "2018-07-01", listed_in = "inputs/list.xml"}},
                    verified = false, file = {{path = "inputs/DOC_1/A.xml", sha256 = "{}"}}}}], held"#,
                    sha256(&law)
                );
                swap(root, "Source.toml", "held", &one);
            }
            let data = archive("A.xml", &law);
            fs::create_dir(root.join("inputs/zip")).unwrap();
            fs::write(root.join("inputs/zip/DOC_1"), &data).unwrap();
            let record = root.join("inputs/retrieval.toml");
            let mut more = "retrieved_at = \"2026-01-02T10:00:00Z\"\n".to_string();
            if !zip.is_empty() {
                more += &format!("url = \"{zip}\"\n");
            }
            let rows = fs::read_to_string(&record).unwrap();
            fs::write(&record, rows + &row("inputs/zip/DOC_1", &data, &more)).unwrap();
            relist(readers, |rows| rows[0].file = Some("DOC_1".into()));
        });
        match edition {
            Ok(edition) => {
                assert!(builds, "{zip}");
                let one = &edition.get("observations").unwrap().array().unwrap()[0];
                assert_eq!(one.get("url").and_then(Value::text), Some(ADDRESS));
                let own = one.get("derived_address").unwrap().get("address");
                assert_eq!(own.and_then(Value::text), Some(DERIVED));
            }
            Err(problem) => {
                assert!(
                    !builds
                        && problem.starts_with(match zip {
                            ADDRESS => "derived_address_differs",
                            _ => "no_catalogue_item",
                        }),
                    "{problem}"
                );
            }
        }
    }
}

#[test]
fn an_observation_by_hand_names_the_same_address_as_the_core_would() {
    let item = format!(r#"catalogue_item = "{ADDRESS}","#);
    let object = |address: &str, date: &str, more: &str| {
        format!(
            r#"derived_address = {{address = "{address}", pattern = "{PATTERN}", identifier = "TIDE", date = "{date}", listed_in = "inputs/list.xml"{more}}},"#
        )
    };
    // The record of a loose file can leave out its address, because the observation has it.
    let own_with = |url: &str, named: &str, pattern: bool, (from, to): (&str, &str)| {
        seen(|root, _| {
            if pattern {
                derived(root, PATTERN);
            }
            if !from.is_empty() {
                swap(root, "inputs/retrieval.toml", from, to);
            }
            let sha = sha256(&fs::read(root.join("inputs/A.xml")).unwrap());
            let one = format!(
                r#"observations = [{{observed_at = "2025-01-01T00:00:00+00:00", origin = "publisher", url = "{url}", {named} verified = false,
                file = {{path = "inputs/A.xml", sha256 = "{sha}"}}}}], held"#
            );
            swap(root, "Source.toml", "held", &one);
        })
        .map(|edition| edition.get("observations").unwrap().line())
    };
    let own = |url: &str, named: &str, pattern: bool| own_with(url, named, pattern, ("", ""));
    let day = "2018-07-01";
    let good = object(DERIVED, day, "");
    let recorded = format!("url = \"{ADDRESS}\"\n");
    let kept = own_with(ADDRESS, &item, false, (&recorded, ""));
    assert!(kept.unwrap().contains("catalogue_item"));
    assert!(
        own(ADDRESS, &item, false)
            .unwrap()
            .contains("catalogue_item")
    );
    assert!(
        own(DERIVED, &good, true)
            .unwrap()
            .contains("derived_address")
    );
    for (url, named, pattern, code) in [
        (
            ADDRESS,
            item.replace("A.xml", "B.xml"),
            false,
            "observation_with_another_address",
        ),
        (ADDRESS, String::new(), false, "no_catalogue_item"),
        (
            "https://tides.example.invalid/B.xml",
            item.clone(),
            false,
            "catalogue_item_of_another_download",
        ),
        (
            DERIVED,
            item.replace(ADDRESS, DERIVED),
            true,
            "observation_with_another_address",
        ),
        (
            DERIVED,
            object(DERIVED, "2018-07-02", ""),
            true,
            "observation_with_another_address",
        ),
        (
            DERIVED,
            object(DERIVED, day, r#", note = "x""#),
            true,
            "unknown_key",
        ),
        (ADDRESS, good.clone(), true, "derived_address_differs"),
    ] {
        let problem = own(url, &named, pattern).unwrap_err();
        assert!(problem.starts_with(code), "{url} {named}: {problem}");
    }
    let both = format!("{item}{good}");
    let problem = own(DERIVED, &both, true).unwrap_err();
    assert!(
        problem.contains("both catalogue_item and derived_address"),
        "{problem}"
    );
}

#[test]
fn a_download_with_the_publishers_digest_is_verified_by_its_list() {
    let edition = seen(|root, readers| {
        let digest = sha512(&fs::read(root.join("inputs/A.xml")).unwrap());
        let stated = format!(r#"file = {{publisher_sha512 = "{digest}", path"#);
        swap(root, "Source.toml", "file = {path", &stated);
        relist(readers, move |rows| rows[0].sha512 = Some(digest.clone()));
    });
    let edition = edition.unwrap();
    let [one] = edition.get("observations").unwrap().array().unwrap() else {
        panic!("{}", edition.line());
    };
    assert_eq!(one.get("verified"), Some(&true.into()));
    assert_eq!(
        one.get("manifest").and_then(Value::text),
        Some("inputs/list.xml")
    );
}

#[test]
fn a_verified_observation_needs_the_list_that_vouches_for_its_bytes() {
    for (manifest, digest, size, accepted) in [
        ("inputs/list.xml", true, "", true),
        ("inputs/X/manifest.xml", true, "", false),
        ("inputs/A.xml", true, "", false),
        ("", true, "", false),
        ("inputs/list.xml", false, "", false),
        ("inputs/list.xml", true, "size = 1,", false),
    ] {
        let built = one_day(&[], |root, readers| {
            let bytes = fs::read(root.join("inputs/A.xml")).unwrap();
            if digest {
                let hash = sha512(&bytes);
                let stated = format!(r#"file = {{publisher_sha512 = "{hash}", path"#);
                swap(root, "Source.toml", "file = {path", &stated);
                relist(readers, move |rows| rows[0].sha512 = Some(hash.clone()));
            }
            let list = if manifest.is_empty() {
                String::new()
            } else {
                format!(r#"manifest = "{manifest}","#)
            };
            let seen = format!(
                r#"observations = [{{observed_at = "2025-01-01T00:00:00+00:00", origin = "publisher", url = "{ADDRESS}", verified = true, {list} file = {{{size} path = "inputs/A.xml", sha256 = "{}"}}}}], held"#,
                sha256(&bytes)
            );
            swap(root, "Source.toml", "held", &seen);
        });
        if accepted {
            built.unwrap();
        } else {
            assert!(
                built.unwrap_err().starts_with("unverified_observation\t"),
                "{manifest}"
            );
        }
    }
}

#[test]
fn a_second_list_cannot_take_credit_for_a_digest_only_in_the_first() {
    let built = seen(|root, readers| {
        let hash = sha512(&fs::read(root.join("inputs/A.xml")).unwrap());
        let stated = format!(r#"file = {{publisher_sha512 = "{hash}", path"#);
        swap(root, "Source.toml", "file = {path", &stated);
        relist(readers, move |rows| rows[0].sha512 = Some(hash.clone()));
        let text = "<digests/>";
        fs::write(root.join("inputs/digests.xml"), text).unwrap();
        let record = root.join("inputs/retrieval.toml");
        let rows = fs::read_to_string(&record).unwrap();
        fs::write(
            record,
            rows + &row("inputs/digests.xml", text.as_bytes(), ""),
        )
        .unwrap();
        let list = r#"digest_list = {path = "inputs/digests.xml"}, publisher_manifest"#;
        swap(root, "Source.toml", "publisher_manifest", list);
        readers.digests = Box::new(|_| Ok(Ok(vec![])));
    });
    assert_eq!(
        built.unwrap().get("observations").unwrap().array().unwrap()[0]
            .get("manifest")
            .and_then(Value::text),
        Some("inputs/list.xml")
    );
}

#[test]
fn a_download_nobody_recorded_is_refused_when_shown_is_unknown() {
    let time = "2026-01-02T10:00:00Z";
    let url = "https://tides.example.invalid/A.xml";
    let time_line = format!("retrieved_at = \"{time}\"\n");
    let url_line = format!("url = \"{url}\"\n");
    let not = "no_single_download";
    for (from, to, says) in [
        (time, "2026-01-02", not),
        (time, "2026-01-02T10:00:00", not),
        (&time_line, "", not),
        (&url_line, "", not),
        (time, "unknown", "leave 'retrieved_at' out"),
        (url, "unknown", "leave 'url' out"),
        (url, "", "leave 'url' out"),
        ("url =", "link =", "has no key 'link'"),
    ] {
        let problem = seen(|root, _| swap(root, "inputs/retrieval.toml", from, to));
        let problem = problem.map(|edition| edition.line()).unwrap_err();
        assert!(problem.contains(says), "{from} {to}: {problem}");
    }
    let stated = one_day(&[], |_, _| {});
    assert!(stated.is_ok(), "{stated:?}");
}

#[test]
fn an_edition_listed_with_a_second_file_builds() {
    let built = one_day(&[], |_, readers| {
        relist(readers, |rows| rows.push(listed("A", "2018-07-01", None)));
    });
    assert!(built.is_ok(), "{built:?}");
}

#[test]
fn a_file_inside_the_listed_archive_builds() {
    let built = one_day(&[], |root, readers| {
        fs::create_dir(root.join("inputs/DOC_1")).unwrap();
        fs::rename(root.join("inputs/A.xml"), root.join("inputs/DOC_1/A.xml")).unwrap();
        swap(root, "Source.toml", "inputs/A.xml", "inputs/DOC_1/A.xml");
        swap(
            root,
            "inputs/retrieval.toml",
            "inputs/A.xml",
            "inputs/DOC_1/A.xml",
        );
        relist(readers, |rows| rows[0].file = Some("DOC_1".into()));
    });
    assert!(built.is_ok(), "{built:?}");
}

/// The Engine refuses a package with any other word here.
#[test]
fn the_time_of_a_list_has_one_other_basis() {
    let problem = one_day(&["check-inputs"], |root, _| {
        http_date(root);
        swap(root, "Source.toml", "\"http_date\"", "\"guess\"");
    });
    let problem = problem.unwrap_err();
    assert!(
        problem.contains("'generated_at_basis' can only be"),
        "{problem}"
    );
}

#[test]
fn an_answers_date_beside_a_stated_shown_is_refused() {
    let built = one_day(&[], |root, _| http_date(root));
    assert!(built.is_err(), "{built:?}");
}

#[test]
fn an_observation_of_other_bytes_is_refused() {
    let built = one_day(&[], |root, _| {
        let seen = format!(
            r#"observations = [{{origin = "publisher", verified = false, file = {{path = "inputs/A.xml", sha256 = "{}"}}}}], held"#,
            sha256(b"other bytes")
        );
        swap(root, "Source.toml", "held", &seen);
    });
    assert!(built.is_err(), "{built:?}");
}

#[test]
fn an_unknown_key_in_a_case_is_refused() {
    for key in ["as_known_onn", "titel", "works", "text_sha256", "sha256"] {
        let built = one_day(&[], |root, _| {
            let more = format!(r#"{key} = "2024-01-01", outcome = "found""#);
            swap(root, "tests/cases.toml", r#"outcome = "found""#, &more);
        });
        let problem = built.unwrap_err();
        let said = format!("has no key '{key}'");
        assert!(
            problem.starts_with("unknown_key\ttests/cases.toml, ") && problem.contains(&said),
            "{problem}"
        );
    }
}

#[test]
fn found_fingerprint_checks_the_file_and_the_answer() {
    let full = "15933bfcc40c6bbaf3e30e44a9f6680ea5607568ce3640a8e2abe5995019a597";
    let short = "c4745233cecb569d0d64eabfcea4243dfa83d3dc37572a5c3b47d78f55a0ffc1";
    let run = |hash: &str, len, end, edition: &str, paragraph: &str| {
        one_day(&[], |root, _| {
            swap(
                root,
                "tests/cases.toml",
                r#"edition = "A", text = "<para number='1'>Tide A.</para>", start = 82, end = 113"#,
                &format!(
                    r#"edition = "{edition}", text_sha256 = "{hash}", text_bytes = {len}, start = 82, end = {end}"#
                ),
            );
            swap(
                root,
                "tests/cases.toml",
                r#"paragraph = "1""#,
                &format!(r#"paragraph = "{paragraph}""#),
            );
        })
    };
    run(full, 31, 113, "A", "1").unwrap();
    for (result, reason) in [
        (run(short, 31, 113, "A", "1"), "case_differs_from_file"),
        (run(full, 30, 113, "A", "1"), "case_differs_from_file"),
        (run(full, 31, 113, "B", "1"), "isn't held"),
        (run(full, 31, 113, "A", "2"), "answer_differs_from_case"),
        (run(short, 30, 112, "A", "1"), "answer_differs_from_case"),
    ] {
        let problem = result.unwrap_err();
        assert!(problem.contains(reason), "{problem}");
    }
}

#[test]
fn an_observation_of_another_file_than_the_one_held_is_refused() {
    for (path, refused) in [("inputs/A.xml", false), ("inputs/list.xml", true)] {
        let built = one_day(&[], |root, _| {
            let sha = sha256(&fs::read(root.join(path)).unwrap());
            let seen = format!(
                r#"observations = [{{observed_at = "2025-01-01T00:00:00+00:00", origin = "publisher", url = "{ADDRESS}", verified = false, file = {{path = "{path}", sha256 = "{sha}"}}}}], held"#
            );
            swap(root, "Source.toml", "held", &seen);
        });
        match built {
            Ok(_) => assert!(!refused, "{path}"),
            Err(problem) => assert!(
                refused && problem.starts_with("observation_of_another_file\tinputs/list.xml\t"),
                "{path}: {problem}"
            ),
        }
    }
}

#[test]
fn an_unknown_shown_answers_today_and_stands_beside_an_unknown_registration() {
    let ask = ["lookup", "TIDE", "1", "2018-07-01"];
    let answer = one_day(&ask, |root, _| unknown_shown(root)).unwrap();
    assert!(answer.contains(r#""outcome": "found""#), "{answer}");
    let half = one_day(&[], |root, _| {
        swap(root, "Source.toml", &format!("shown = {SINCE},"), "");
        http_date(root);
    });
    assert!(half.unwrap_err().contains("both stated or both left out"));
}

#[test]
fn an_edition_listed_twice_needs_one_row_with_its_file_and_the_same_days() {
    let row = |from: &str, file: &str| Listed {
        file: Some(file.into()),
        ..listed("A", from, None)
    };
    for (second, builds) in [
        (row("2018-07-01", "B.xml"), true),
        (row("2018-07-01", "A.xml"), false),
        (row("2018-07-02", "B.xml"), false),
    ] {
        let name = format!("{second:?}");
        let built = one_day(&[], |_, readers| {
            let second = second.clone();
            relist(readers, move |rows| rows.push(second.clone()));
        });
        match builds {
            true => assert!(built.is_ok(), "{name}: {built:?}"),
            false => assert!(built.unwrap_err().contains("edition_twice"), "{name}"),
        }
    }
}

#[test]
fn a_folder_named_by_another_edition_leaves_a_file_named_by_itself_alone() {
    for (own, other, fits) in [
        ("A.xml", "inputs", true),
        ("A.xml", "A.xml", false),
        ("inputs", "inputs", false),
        ("inputs", "A.xml", false),
    ] {
        let built = one_day(&[], |_, readers| {
            relist(readers, move |rows| {
                rows[0].file = Some(own.into());
                rows.push(Listed {
                    file: Some(other.into()),
                    ..listed("0", "2017-07-01", Some("2018-06-30"))
                });
            });
        });
        match built {
            Ok(_) => assert!(fits, "{own} {other}"),
            Err(problem) => assert!(
                !fits && problem.contains("file_ambiguous_in_publisher_list"),
                "{own} {other}: {problem}"
            ),
        }
    }
}

#[test]
fn an_official_status_needs_a_recorded_file_that_shows_it() {
    for (status, shown_in, fits) in [
        ("authorised", "inputs/list.xml", true),
        ("derived", "inputs/list.xml", true),
        ("unknown", "", true),
        ("", "", true),
        ("authorised", "", false),
        ("authorised", "inputs/A.xml", false),
        ("authorised", "inputs/none.xml", false),
        ("unknown", "inputs/list.xml", false),
        ("official", "inputs/list.xml", false),
    ] {
        let built = one_day(&[], |root, _| {
            let record = root.join("inputs/retrieval.toml");
            let rows = fs::read_to_string(&record).unwrap();
            let mut more = String::from("path = \"inputs/A.xml\"\n");
            for (key, value) in [
                ("official_status", status),
                ("official_status_in", shown_in),
            ] {
                if !value.is_empty() {
                    more += &format!("{key} = \"{value}\"\n");
                }
            }
            fs::write(&record, rows.replace("path = \"inputs/A.xml\"\n", &more)).unwrap();
        });
        assert_eq!(built.is_ok(), fits, "{status} {shown_in}: {built:?}");
    }
}

#[test]
fn a_digest_can_come_from_a_second_list_of_the_publisher() {
    let own = |root: &Path| sha512(&fs::read(root.join("inputs/A.xml")).unwrap());
    let other = || sha512(b"other bytes");
    // What the second list states, whether Source.toml has the right digest, whether the list of
    // editions gives A.xml to another edition too, and what the core says.
    type Stated = &'static [(&'static str, bool)];
    let cases: [(Stated, bool, bool, &str); 9] = [
        (&[("A.xml", true)], true, false, ""),
        (
            &[("2/xml/A.xml", true), ("2/html/A.html", false)],
            true,
            false,
            "",
        ),
        (&[("A.xml", true), ("A.xml", true)], true, false, ""),
        (
            &[("A.xml", true)],
            false,
            false,
            "publisher_digest_left_out",
        ),
        (
            &[("A.xml", false)],
            true,
            false,
            "publisher_digest_not_in_list",
        ),
        (
            &[("B.xml", true)],
            true,
            false,
            "publisher_digest_not_in_list",
        ),
        (
            &[("BA.xml", true)],
            true,
            false,
            "publisher_digest_not_in_list",
        ),
        (
            &[("A.xml", true), ("A.xml", false)],
            true,
            false,
            "file_ambiguous_in_digest_list",
        ),
        (
            &[("A.xml", true)],
            true,
            true,
            "file_ambiguous_in_publisher_list",
        ),
    ];
    for (stated, held, shared, wanted) in cases {
        let built = one_day(&["check-inputs"], |root, readers| {
            let text = "<digests/>";
            fs::write(root.join("inputs/digests.xml"), text).unwrap();
            let record = root.join("inputs/retrieval.toml");
            let rows = fs::read_to_string(&record).unwrap();
            let row = row("inputs/digests.xml", text.as_bytes(), "");
            fs::write(&record, rows + &row).unwrap();
            let list = r#"digest_list = {path = "inputs/digests.xml"}, publisher_manifest"#;
            swap(root, "Source.toml", "publisher_manifest", list);
            if held {
                let digest = format!(r#"file = {{publisher_sha512 = "{}", path"#, own(root));
                swap(root, "Source.toml", "file = {path", &digest);
            }
            let digest = |right| if right { own(root) } else { other() };
            let digests = stated.iter().map(|(file, right)| Digest {
                file: file.to_string(),
                sha512: digest(*right),
            });
            let digests = Vec::from_iter(digests);
            readers.digests = Box::new(move |_| Ok(Ok(digests.clone())));
            relist(readers, move |rows| {
                if shared {
                    rows.push(Listed {
                        file: Some("A.xml".into()),
                        ..listed("0", "2017-07-01", Some("2018-06-30"))
                    });
                }
            });
        });
        match built {
            Ok(said) => {
                assert_eq!(wanted, "", "{stated:?}: {said}");
                let source = "own digest, and the one in inputs/digests.xml";
                assert!(said.contains(source), "{said}");
                assert!(!said.contains("in no edition"), "{said}");
            }
            Err(problem) => assert!(
                !wanted.is_empty() && problem.starts_with(wanted),
                "{stated:?} {wanted}: {problem}"
            ),
        }
    }
}

#[test]
fn an_outline_without_its_edition_does_not_hide_what_the_list_shows() {
    let built = one_day(&["check-inputs"], |root, readers| {
        let outline = r#"{"TIDE": {"B": {"absent": [], "lines": []}}}"#;
        fs::write(root.join("outline.json"), outline).unwrap();
        relist(readers, |rows| rows[0].from = "2018-06-30".into());
    });
    let problem = built.unwrap_err();
    for code in [
        "outline_without_held_edition",
        "in_force_differs_from_publisher_list",
    ] {
        assert!(problem.contains(code), "{code}: {problem}");
    }
}

#[test]
fn two_lists_that_state_another_digest_for_a_file_are_refused() {
    let built = one_day(&[], |root, readers| {
        let list = r#"digest_list = {path = "inputs/list.xml"}, publisher_manifest"#;
        swap(root, "Source.toml", "publisher_manifest", list);
        let digest = |data: &[u8]| Digest {
            file: "A.xml".into(),
            sha512: sha512(data),
        };
        let stated = vec![digest(b"one")];
        readers.digests = Box::new(move |_| Ok(Ok(stated.clone())));
        relist(readers, |rows| rows[0].sha512 = Some(sha512(b"two")));
    });
    let problem = built.unwrap_err();
    assert!(
        problem.starts_with("digests_differ_between_lists"),
        "{problem}"
    );
}

#[test]
fn a_rebuilt_zip_proves_the_listed_members_and_the_separate_xml() {
    // Two copies of `i` (a single x), two seconds apart, then the one_day XML.
    let fixture = "504b03042d0000000800000021008316dc8cffffffffffffffff01001400690100100001000000000000000300000000000000ab0000\
        504b03042d0000000800010021008316dc8cffffffffffffffff01001400690100100001000000000000000300000000000000ab0000\
        504b03042d00000008000100210081745f76ffffffffffffffff05001400412e786d6c0100100081000000000000006400000000000000\
        4d8c390e85300c05afe2ce1d11bd1309098adf730193b8b0141625e69f9fb5a07b4fa319e268a0c9e3f8eb0704496aba2e1e3b0c646a59c2a8492ab9\
        e71017d39805967d9ea4786c11aab1edd5e39fb3a653dbb8f087df01e81a721708e4dec4b5a28503\
        504b010233002d0000000800000021008316dc8cffffffffffffffff010014000000000000000000000000000000690100100001000000000000000300000000000000\
        504b010233002d0000000800010021008316dc8cffffffffffffffff010014000000000000000000000036000000690100100001000000000000000300000000000000\
        504b010233002d00000008000100210081745f76ffffffffffffffff05001400000000000000000000006c000000412e786d6c0100100081000000000000006400000000000000\
        504b05060000000003000300cd000000070100000000";
    let bytes: Vec<_> = (0..fixture.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&fixture[i..i + 2], 16).unwrap())
        .collect();
    for (change, expected) in [
        ("valid", ""),
        ("size", "publisher_size_mismatch"),
        ("digest", "publisher_digest_mismatch"),
        ("missing hash", "rebuilt_zip_missing_evidence"),
        ("download", "rebuilt_zip_not_downloaded"),
        ("omitted member", "rebuilt_zip_contents_differ"),
        ("different repeat", "rebuilt_zip_contents_differ"),
        ("truncated", "rebuilt_zip_contents_differ"),
        ("wrong XML", "rebuilt_zip_contents_differ"),
        ("trailing bytes", "rebuilt_zip_contents_differ"),
        ("offset", "rebuilt_zip_contents_differ"),
        ("limit", "rebuilt_zip_contents_differ"),
        ("CRC", "rebuilt_zip_contents_differ"),
        ("missing ZIP", "not_in_retrieval_record"),
        ("both", "rebuilt_zip and publisher_sha512"),
    ] {
        let built = one_day(&[], |root, readers| {
            let mut zip = bytes.clone();
            match change {
                "different repeat" => {
                    // A valid stream for y with matching CRCs under the same name as x.
                    zip[54 + 52] = 4;
                    for at in [54 + 14, 263 + 67 + 16] {
                        zip[at..at + 4].copy_from_slice(&0xfbdb2615u32.to_le_bytes());
                    }
                }
                "truncated" => zip.truncate(263),
                "trailing bytes" => zip.push(0),
                "offset" => zip[263 + 42] = 1,
                "limit" => {
                    zip[35 + 3] = 5;
                    zip[263 + 51 + 3] = 5;
                }
                "CRC" => {
                    zip[14] ^= 1;
                    zip[263 + 16] ^= 1;
                }
                "wrong XML" => {
                    let path = root.join("inputs/A.xml");
                    let old = fact(&fs::read(&path).unwrap());
                    swap(root, "inputs/A.xml", "Tide A.", "Tide B.");
                    swap(
                        root,
                        "inputs/retrieval.toml",
                        &old,
                        &fact(&fs::read(path).unwrap()),
                    );
                }
                _ => {}
            }
            let size = zip.len() + usize::from(change == "size");
            let hash = match change {
                "missing hash" => String::new(),
                "digest" => format!(" hash='{}'", "0".repeat(128)),
                _ => format!(" hash='{}'", sha512(&zip)),
            };
            let count = if change == "omitted member" { 1 } else { 2 };
            let members = "<part name='i'/>".repeat(count);
            restate(
                root,
                "file='A.xml'/>",
                &format!("file='A.xml' size='{size}'{hash}>{members}</edition>"),
            );
            let conf = format!(
                "{CONF}\nsize = \"@size\"\nsha512 = \"@hash\"\nzip_members = \"part/@name\"\nother = \"any\"\n"
            );
            *readers = Readers::new(settings(&conf).unwrap(), true);
            let direct = if change == "both" {
                format!("publisher_sha512 = \"{}\", ", sha512(&zip))
            } else {
                String::new()
            };
            swap(
                root,
                "Source.toml",
                "file = {path",
                &format!("file = {{{direct}rebuilt_zip = \"inputs/A.zip\", path"),
            );
            if change != "missing ZIP" {
                let record = root.join("inputs/retrieval.toml");
                let more = if change == "download" {
                    "url = \"https://example.invalid/A.zip\"\n"
                } else {
                    ""
                };
                fs::write(root.join("inputs/A.zip"), &zip).unwrap();
                fs::write(
                    &record,
                    fs::read_to_string(&record).unwrap() + &row("inputs/A.zip", &zip, more),
                )
                .unwrap();
            }
        });
        if expected.is_empty() {
            built.unwrap();
        } else {
            let problem = built.unwrap_err();
            assert!(problem.contains(expected), "{change}: {problem}");
        }
    }
}

/// A ZIP with one file, not packed.
fn archive(name: &str, data: &[u8]) -> Vec<u8> {
    let short = |number: usize| (number as u16).to_le_bytes();
    let long = |number: usize| (number as u32).to_le_bytes();
    let sizes = [&long(data.len())[..], &long(data.len()), &short(name.len())].concat();
    let zeros = |count| vec![0; count];
    let local = [b"PK\x03\x04", &zeros(14)[..], &sizes, &zeros(2)].concat();
    let local = [&local, name.as_bytes(), data].concat();
    let entry = [b"PK\x01\x02", &zeros(16)[..], &sizes, &zeros(16)].concat();
    let entry = [&entry, name.as_bytes()].concat();
    let end = [b"PK\x05\x06", &zeros(4)[..], &short(1), &short(1)].concat();
    let end = [&end[..], &long(entry.len()), &long(local.len()), &zeros(2)].concat();
    [local, entry, end].concat()
}

#[test]
fn a_file_from_an_archive_has_to_be_the_one_in_it() {
    let law = |root: &Path| fs::read(root.join("inputs/DOC_1/A.xml")).unwrap();
    type Make = fn(&[u8]) -> Vec<u8>;
    let cases: [(Option<Make>, bool, &str); 7] = [
        (None, false, "archive not found\tinputs/DOC_1/A.xml"),
        (None, true, "archive_with_a_digest_not_found"),
        (
            Some(|law| archive("A.xml", law)),
            true,
            "same bytes in its archive\tinputs/DOC_1/A.xml\tinputs/zip/DOC_1",
        ),
        (
            Some(|law| archive("A.xml", &[law, b"\n"].concat())),
            false,
            "file_not_in_its_archive",
        ),
        (
            Some(|law| archive("B.xml", law)),
            false,
            "file_not_in_its_archive",
        ),
        (
            Some(|law| [&archive("A.xml", law)[..], b"more"].concat()),
            false,
            "archive_unreadable",
        ),
        (
            Some(|law| {
                let mut zip = archive("A.xml", law);
                zip[40] ^= 1;
                zip
            }),
            false,
            "file_not_in_its_archive",
        ),
    ];
    for (make, digest, wanted) in cases {
        let built = one_day(&[], |root, readers| {
            fs::create_dir(root.join("inputs/DOC_1")).unwrap();
            fs::rename(root.join("inputs/A.xml"), root.join("inputs/DOC_1/A.xml")).unwrap();
            for file in ["Source.toml", "inputs/retrieval.toml"] {
                swap(root, file, "inputs/A.xml", "inputs/DOC_1/A.xml");
            }
            let zip = make.map(|make| make(&law(root)));
            if let Some(zip) = &zip {
                fs::create_dir(root.join("inputs/zip")).unwrap();
                fs::write(root.join("inputs/zip/DOC_1"), zip).unwrap();
                let record = root.join("inputs/retrieval.toml");
                let rows = fs::read_to_string(&record).unwrap();
                let row = row("inputs/zip/DOC_1", zip, "");
                fs::write(&record, rows + &row).unwrap();
            }
            let stated = digest.then(|| sha512(&zip.unwrap_or_default()));
            relist(readers, move |rows| {
                rows[0].file = Some("DOC_1".into());
                rows[0].sha512 = stated.clone();
            });
        });
        let said = built.unwrap_or_else(|problem| problem);
        assert!(said.contains(wanted), "{wanted}: {said}");
    }
}

/// Builds one invented law whose sections are elements beside each other, with these bounds for the
/// first section in both readings.
fn sections(law: &'static str, first: &str, runs: bool) -> Result<String, String> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let number = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = format!("checkable-runs-{}-{number}", std::process::id());
    let root = std::env::temp_dir().join(name);
    let start = law.find(first).unwrap();
    let end = start + first.len();
    fs::create_dir_all(root.join("inputs")).unwrap();
    fs::create_dir_all(root.join("tests")).unwrap();
    let list = "<list/>";
    let rows = [("inputs/A.html", law), ("inputs/list.xml", list)].map(|(name, text)| {
        fs::write(root.join(name), text).unwrap();
        row(name, text.as_bytes(), "")
    });
    let unit = if runs {
        "unit = \"sibling_elements\"\n"
    } else {
        ""
    };
    let text = format!("{:?}", first);
    for (file, text) in [
        ("inputs/retrieval.toml", rows.concat()),
        ("outline.json", "{}".into()),
        (
            "Source.toml",
            r#"package = {name = "tea", version = "1.0.0", jurisdiction = "xx", language = "en", register = "TEAS"}
rights = {retain = "unknown", redistribute = "unknown", attribution = "unknown"}
works = [{work = "TEA",
                publisher_manifest = {path = "inputs/list.xml", generated_at = "2025-01-01T12:00:00+01:00"},
                coverage = {from = "2024-01-01", until = "2024-12-31"}, editions = [{edition = "A", publication_status = "consolidation",
                in_force = {from = "2024-01-01", until = "2024-12-31"}, shown = {from = "2024-01-01"},
                registered_at = "2024-01-01T00:00:00+00:00", held = true,
                file = {path = "inputs/A.html"}}]}]
"#
            .to_string()
                + "[reader]\narticle_looks_like = [\"9\"]\n"
                + unit,
        ),
        (
            "tests/cases.toml",
            format!(
                r#"cases = [{{title = "one", work = "TEA", article = "1", as_of = "2024-05-01", outcome = "found",
                edition = "A", text = {text}, start = {start}, end = {end}, status = "unknown"}}]"#
            ),
        ),
    ] {
        fs::write(root.join(file), text).unwrap();
    }
    let out = root.join("out");
    let words = ["build-package".to_string(), out.display().to_string()];
    let built = command(&root, &words, |readers| {
        readers.list = Box::new(|_| {
            Ok(Ok(vec![Listed {
                work: "TEA".into(),
                edition: "A".into(),
                from: "2024-01-01".into(),
                until: Some("2024-12-31".into()),
                file: Some("A.html".into()),
                address: None,
                sha512: None,
                withdrawn: None,
            }]))
        });
        readers.edition = Box::new(move |_| {
            let unit = crate::Unit {
                article: "1".into(),
                paragraph: None,
                path: "/1".into(),
                parents: Vec::new(),
                start,
                end,
                status: Status::Unknown,
                more: Vec::new(),
            };
            Ok(Ok(Reading {
                work: None,
                edition: None,
                units: vec![unit],
                texts: None,
            }))
        });
        readers.parts = Box::new(move |data| {
            let part = |start, end, article: Option<&str>| Part {
                start,
                end,
                article: article.map(str::to_string),
                paragraph: None,
                no_law: article.is_none(),
                status: Status::Unknown,
            };
            let parts = [part(0, start, None), part(start, end, Some("1"))];
            let rest = part(end, data.len(), None);
            let parts = parts.into_iter().chain([rest]);
            Ok(Some(parts.filter(|part| part.start < part.end).collect()))
        });
    });
    let index = fs::read_to_string(out.join("editions/TEA/A.index.json"));
    fs::remove_dir_all(&root).unwrap();
    match built {
        Ok(_) => Ok(index.unwrap()),
        Err(Failure::Usage(problem) | Failure::Source(problem)) => Err(problem),
    }
}

#[test]
fn a_unit_of_several_elements_is_whole_elements_beside_each_other() {
    const LAW: &str = "<b><h>1</h> <!-- <p> --><p>Tea <i>is</i> hot.</p><d><p>Cups.</p></d>loose<p>Blue.</p><?x?><p>Red.</p></b>";
    let index = sections(LAW, "<h>1</h> <!-- <p> --><p>Tea <i>is</i> hot.</p>", true).unwrap();
    assert!(index.contains(r#""format": "checkablelaw.source-index/0.3-trial""#));
    assert!(index.contains(r#""unit_shape": "sibling_elements""#));
    for (first, right) in [
        ("<h>1</h>", true),
        ("<p>Tea <i>is</i> hot.</p><d><p>Cups.</p></d>", true),
        (LAW, true),
        // Cut off, at either end.
        ("<h>1</h> <!-- <p> --><p>Tea <i>is</i> hot.", false),
        ("1</h> <!-- <p> --><p>Tea <i>is</i> hot.</p>", false),
        ("<h>1</h> <!-- <p> -->", false),
        ("<p> --><p>Tea <i>is</i> hot.</p>", false),
        // Another parent.
        ("<p>Tea <i>is</i> hot.</p><d><p>Cups.</p>", false),
        ("<p>Cups.</p></d>loose<p>Blue.</p>", false),
        // Something between them.
        ("<d><p>Cups.</p></d>loose<p>Blue.</p>", false),
        ("<p>Blue.</p><?x?><p>Red.</p>", false),
    ] {
        match sections(LAW, first, true) {
            Ok(_) => assert!(right, "{first}"),
            Err(problem) => {
                assert!(
                    !right && problem.contains("unit_is_not_whole_siblings"),
                    "{first}: {problem}"
                );
            }
        }
    }
}

#[test]
fn a_unit_stays_one_element_unless_source_toml_says_otherwise() {
    const LAW: &str = "<b><h>1</h><p>Tea.</p></b>";
    let index = sections(LAW, "<h>1</h>", false).unwrap();
    assert!(index.contains(r#""format": "checkablelaw.source-index/0.3-trial""#));
    assert!(!index.contains("unit_shape"));
    let run = sections(LAW, "<h>1</h><p>Tea.</p>", false);
    assert!(run.unwrap_err().contains("unit_is_not_one_element"));
}

/// Changes every file a build reads, and adds one that's recorded as it should be.
fn spoil(root: &Path) {
    let record = root.join("inputs/retrieval.toml");
    let rows = fs::read_to_string(&record).unwrap();
    let new = b"<act>nobody checked this</act>";
    let cells = rows.lines().next().unwrap().split('\t');
    let cells = cells.map(|column| match column {
        "path" => "inputs/new.xml".into(),
        "bytes" => new.len().to_string(),
        "sha256" => sha256(new),
        _ => "unknown".into(),
    });
    let row = cells.collect::<Vec<String>>().join("\t");
    for entry in fs::read_dir(root.join("inputs")).unwrap() {
        fs::write(entry.unwrap().path(), "changed after the check").unwrap();
    }
    for file in [
        "Source.toml",
        "tests/cases.toml",
        "outline.json",
        "Source.toml",
    ] {
        if root.join(file).exists() {
            fs::write(root.join(file), "changed after the check").unwrap();
        }
    }
    fs::write(record, format!("{rows}{row}\n")).unwrap();
    fs::write(root.join("inputs/new.xml"), new).unwrap();
}

/// Every file of a package.
fn packed(package: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut folders = vec![package.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.strip_prefix(package).unwrap().display().to_string();
            files.insert(name, fs::read(path).unwrap());
        }
    }
    files
}

/// Builds a small Source of this profile. `set` can change its files and its readers first.
fn built(
    profile: &str,
    set: impl Fn(&Path, &mut Readers),
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let provenance = |root: &Path| fs::write(root.join("inputs/PROVENANCE.md"), "Mine.").unwrap();
    let set = |root: &Path, readers: &mut Readers| {
        provenance(root);
        set(root, readers);
    };
    match profile {
        "law" => one_day_then(&[], set, |root, _| packed(&root.join("package"))),
        "document" => {
            let whole = r#"extent = "whole","#;
            on_a_page_then(whole, Extent::Whole, set, |root| packed(&root.join("out")))
        }
        _ => linked(set, |root| packed(&root.join("out"))),
    }
}

/// Builds one invented link.
fn linked<T>(
    set: impl FnOnce(&Path, &mut Readers),
    then: impl FnOnce(&Path) -> T,
) -> Result<T, String> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let number = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = format!("checkable-links-{}-{number}", std::process::id());
    let root = std::env::temp_dir().join(name);
    fs::create_dir_all(root.join("inputs")).unwrap();
    fs::create_dir_all(root.join("tests")).unwrap();
    let link = r#"{"from": "kite 1", "kind": "cites", "to": "kite 2"}"#;
    for (file, text) in [
        ("inputs/link.json", link.to_string()),
        (
            "inputs/retrieval.toml",
            row("inputs/link.json", link.as_bytes(), ""),
        ),
        (
            "Source.toml",
            r#"package = {name = "kite-links", version = "0.1.0", profile = "relation", jurisdiction = "xx", register = "KITES"}
rights = {retain = "unknown", redistribute = "unknown", attribution = "unknown"}
link_sets = [{id = "links", kind = "answer", snapshots = [["inputs/link.json"]]}]"#
                .into(),
        ),
        (
            "tests/cases.toml",
            r#"cases = [{title = "a", id = "kite 1", outcome = "links", to_here = [], from_here = [["kite 2", "cites", "not_stated"]]}]"#
                .into(),
        ),
    ] {
        fs::write(root.join(file), text).unwrap();
    }
    let read = |data: &[u8]| {
        let link = Json::parse(data).unwrap();
        let stated = |name| Stated::json(link.get(name).unwrap()).unwrap();
        let link = Link {
            from: Some(stated("from")),
            kind: stated("kind"),
            to: stated("to"),
            resolved: None,
            made_by: MadeBy::NotStated,
            maker: None,
            details: Vec::new(),
            at: vec![Place::object(&link)],
        };
        Ok(Ok(vec![Record {
            links: vec![link],
            ..Record::default()
        }]))
    };
    let mut unused = Readers::new(Settings::default(), false);
    unused.records = Box::new(read);
    set(&root, &mut unused);
    let words = [
        "build-package".to_string(),
        root.join("out").display().to_string(),
    ];
    let done = command(&root, &words, |readers| *readers = unused);
    let done = done.map(|_| then(&root));
    fs::remove_dir_all(&root).unwrap();
    done.map_err(|failure| match failure {
        Failure::Usage(problem) | Failure::Source(problem) => problem,
    })
}

const PROFILES: [&str; 3] = ["law", "document", "relation"];

#[test]
fn a_file_that_changes_after_the_check_leaves_the_package_as_it_was() {
    for profile in PROFILES {
        let still = built(profile, |_, _| {}).unwrap();
        let moved = built(profile, |root, readers| {
            let root = root.to_path_buf();
            if profile == "law" {
                let read =
                    std::mem::replace(&mut readers.edition, Box::new(|_| Err(String::new())));
                readers.edition = Box::new(move |data| {
                    spoil(&root);
                    read(data)
                });
            } else {
                let read =
                    std::mem::replace(&mut readers.records, Box::new(|_| Err(String::new())));
                readers.records = Box::new(move |data| {
                    spoil(&root);
                    read(data)
                });
            }
        });
        let moved = moved.unwrap_or_else(|problem| panic!("{profile}: {problem}"));
        for (path, data) in &moved {
            let (own, was) = (String::from_utf8_lossy(data), still.get(path));
            assert_eq!(Some(data), was, "{profile}, {path}: {own}");
        }
        assert_eq!(still.len(), moved.len(), "{profile}");
    }
}

#[test]
fn a_sources_own_check_sees_the_bytes_that_are_packed() {
    for profile in PROFILES {
        let seen = Rc::new(RefCell::new(BTreeMap::new()));
        let package = built(profile, |root, readers| {
            let (root, seen) = (root.to_path_buf(), seen.clone());
            readers.inputs = Some(Box::new(move |inputs| {
                for path in inputs.paths() {
                    let data = inputs.get(path).unwrap().to_vec();
                    seen.borrow_mut().insert(path.to_string(), data);
                }
                spoil(&root);
                Ok(())
            }));
        });
        let package = package.unwrap_or_else(|problem| panic!("{profile}: {problem}"));
        let seen = seen.borrow();
        let inputs = package
            .iter()
            .filter(|(path, _)| path.starts_with("inputs/"));
        let mut count = 0;
        for (path, data) in inputs {
            assert_eq!(seen.get(path), Some(data), "{profile}, {path}");
            count += 1;
        }
        assert!(
            count >= 3 && !seen.contains_key("inputs/new.xml"),
            "{profile}"
        );
        let stated = Value::from(crate::tree::parse(&seen["Source.toml"]).unwrap());
        let packed = Value::parse(&package["source.json"]).unwrap();
        let name = |own: &Value| own.get("package").unwrap().get("name").cloned();
        assert_eq!(name(&packed), name(&stated), "{profile}");
        assert_eq!(packed.get("rights"), stated.get("rights"), "{profile}");
    }
}

#[test]
fn a_sources_own_check_can_refuse_before_anything_is_built() {
    for profile in PROFILES {
        let refuse = |_: &Path, readers: &mut Readers| {
            readers.inputs = Some(Box::new(|_| Err("the catalogue\nlists other bytes".into())));
        };
        let problem = built(profile, refuse).unwrap_err();
        assert_eq!(problem, r"the catalogue\nlists other bytes", "{profile}");
    }
}

#[test]
fn a_file_that_nobody_recorded_is_named_and_not_shown_to_the_sources_own_check() {
    for profile in PROFILES {
        let problem = built(profile, |root, readers| {
            fs::write(root.join("inputs/new.xml"), "<act/>").unwrap();
            readers.inputs = Some(Box::new(|inputs| {
                assert!(inputs.get("inputs/new.xml").is_none());
                Ok(())
            }));
        });
        let problem = problem.unwrap_err();
        assert!(
            problem.starts_with("unlisted_file\tinputs/new.xml"),
            "{profile}: {problem}"
        );
    }
}

#[cfg(unix)]
#[test]
fn only_regular_files_of_a_source_are_read() {
    use std::os::unix::fs::symlink;
    let link = |path: &Path| {
        let moved = path.with_extension("moved");
        fs::rename(path, &moved).unwrap();
        symlink(&moved, path).unwrap();
    };
    let dangling = |path: &Path| {
        fs::remove_file(path).unwrap();
        symlink("nothing", path).unwrap();
    };
    let pipe = |path: &Path| {
        fs::remove_file(path).unwrap();
        pipe_at(path);
    };
    for profile in PROFILES {
        let package = built(profile, |_, _| {}).unwrap();
        let mut files = package.keys().filter(|path| path.starts_with("inputs/"));
        let text = files.find(|path| !crate::source::OUR_RECORDS.contains(&path.as_str()));
        for path in [
            "inputs/PROVENANCE.md",
            "inputs/retrieval.toml",
            text.unwrap(),
            "Source.toml",
            "tests/cases.toml",
        ] {
            for change in [&link as &dyn Fn(&Path), &dangling, &pipe] {
                let problem = built(profile, |root, _| change(&root.join(path)));
                let wanted = format!("not_a_regular_file\t{path}");
                assert_eq!(problem.unwrap_err(), wanted, "{profile}");
            }
        }
        let problem = built(profile, |root, _| {
            fs::rename(root.join("inputs"), root.join("moved")).unwrap();
            symlink("moved", root.join("inputs")).unwrap();
        });
        assert_eq!(problem.unwrap_err(), "not_a_regular_file\tinputs");
        let problem = built(profile, |root, _| {
            fs::create_dir(root.join("beside")).unwrap();
            symlink("../beside", root.join("inputs/more")).unwrap();
        });
        assert_eq!(problem.unwrap_err(), "not_a_regular_file\tinputs/more");
        let problem = built(profile, |root, _| {
            fs::rename(root.join("inputs"), root.join("moved")).unwrap();
            pipe_at(&root.join("inputs"));
        });
        assert_eq!(problem.unwrap_err(), "not_a_regular_file\tinputs");
    }
}

#[cfg(unix)]
fn pipe_at(path: &Path) {
    let made = std::process::Command::new("mkfifo").arg(path).status();
    assert!(made.unwrap().success());
}

#[cfg(unix)]
#[test]
fn read_takes_any_path_to_a_regular_file_and_nothing_else() {
    use std::os::unix::fs::symlink;
    let root = std::env::temp_dir().join(format!("checkable-read-{}", std::process::id()));
    fs::create_dir_all(root.join("source/items")).unwrap();
    fs::create_dir(root.join("source/folder")).unwrap();
    let source = root.join("source");
    fs::write(source.join("items/1"), "<act/>").unwrap();
    fs::write(root.join("beside"), "<act/>").unwrap();
    symlink("items/1", source.join("link")).unwrap();
    symlink("nothing", source.join("dangling")).unwrap();
    symlink("items", source.join("linked")).unwrap();
    pipe_at(&source.join("pipe"));

    let read = |words: &[&str], path: &str| {
        let words: Vec<String> = [&["read"], words, &[path]]
            .concat()
            .into_iter()
            .map(String::from)
            .collect();
        let done = command(&source, &words, |readers| {
            readers.edition = Box::new(|_| Ok(Err(crate::unreadable("seen", 0))));
            readers.list = Box::new(|_| Ok(Ok(Vec::new())));
            readers.parts = Box::new(|_| Ok(None));
            readers.digests = Box::new(|_| Ok(Ok(Vec::new())));
            readers.records = Box::new(|_| Ok(Ok(Vec::new())));
        });
        done.map_err(|failure| match failure {
            Failure::Usage(problem) | Failure::Source(problem) => problem,
        })
    };
    let absolute = |name: &str| source.join(name).display().to_string();
    for (facts, kinds) in [
        (
            &*format!("package = {{name = \"seals\"}}\n{CONF}"),
            &[&["edition"][..], &["list"], &["parts"], &["digests"]][..],
        ),
        (
            r#"package = {name = "seals", profile = "document"}"#,
            &[&[][..]],
        ),
        (
            r#"package = {name = "seals", profile = "relation"}"#,
            &[&[][..]],
        ),
    ] {
        fs::write(source.join("Source.toml"), facts).unwrap();
        for kind in kinds {
            for path in [
                "items/1",
                "./items/1",
                "../beside",
                "linked/1",
                &absolute("items/1"),
            ] {
                let done = read(kind, path);
                assert!(done.is_ok(), "{facts} {kind:?} {path}: {done:?}");
            }
            for name in [
                "link",
                "dangling",
                "pipe",
                "folder",
                "items/1/",
                "items/1//",
                "items/1/.",
                "items/1/./",
                "items/1/..",
                "link/",
            ] {
                for path in [name, &format!("{}/{name}", source.display())] {
                    let wanted = format!("not_a_regular_file\t{path}");
                    assert_eq!(read(kind, path), Err(wanted), "{facts} {kind:?}");
                }
            }
        }
    }

    assert_eq!(crate::read_file(&source, "items/1").unwrap(), b"<act/>");
    for name in [
        "link",
        "dangling",
        "pipe",
        "folder",
        "linked/1",
        "items/1/",
        "items/1/.",
    ] {
        let wanted = format!("not_a_regular_file\t{name}");
        assert_eq!(crate::read_file(&source, name), Err(wanted));
    }
    for name in ["../beside", "items/../items/1", &absolute("items/1")] {
        let problem = crate::read_file(&source, name).unwrap_err();
        assert!(problem.starts_with("not_below_the_folder\t"), "{problem}");
    }
    fs::remove_dir_all(&root).unwrap();
}

const NEXT: &str = "<note><p nr='1'><a>A kite has a tail.</a><b>Of <i>strings</i></b></p><p nr='2'>Hold it.</p></note>";

/// Runs a command on an invented note whose first passage ends with the heading of the second. The
/// reader cuts before `cut`, and this is how the case states the passage.
fn heading(command_: &str, cut: &str, stated: &str) -> Result<(String, String), String> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let number = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = format!("checkable-heading-{}-{number}", std::process::id());
    let root = std::env::temp_dir().join(name);
    fs::create_dir_all(root.join("inputs")).unwrap();
    fs::create_dir_all(root.join("tests")).unwrap();
    for (file, text) in [
        ("inputs/note.xml", NEXT.to_string()),
        (
            "inputs/retrieval.toml",
            row("inputs/note.xml", NEXT.as_bytes(), ""),
        ),
        (
            "Source.toml",
            r#"package = {name = "kites", version = "0.1.0", profile = "document", jurisdiction = "xx", register = "KITES"}
rights = {retain = "unknown", redistribute = "unknown", attribution = "unknown"}
documents = [{id = "kite", id_given_by = "this_source", kind = "code",
                    versions = [{language = "en", rendition = "xml", snapshots = [["inputs/note.xml"]]}]}]"#
                .into(),
        ),
        (
            "tests/cases.toml",
            format!(
                r#"cases = [{{title = "a", id = "kite", outcome = "record", status = "published", dates = []}},
                {{title = "b", id = "kite", numbers = ["1"], file = "inputs/note.xml", {stated}}}]"#
            ),
        ),
    ] {
        fs::write(root.join(file), text).unwrap();
    }
    let (start, end) = (
        NEXT.find("<p nr='1'>").unwrap(),
        NEXT.find("<p nr='2'>").unwrap(),
    );
    let cut = NEXT.find(cut).unwrap();
    let words = match command_ {
        "build-package" => vec![command_.to_string(), root.join("out").display().to_string()],
        "lookup" => ["lookup", "kite", "1", "--text"].map(String::from).to_vec(),
        _ => vec![command_.to_string()],
    };
    let done = command(&root, &words, |readers| {
        readers.records = Box::new(move |_| {
            let passage = Passage {
                labels: vec!["1".into()],
                at: Place::Bytes { start, end: cut },
                basis: Basis::Marked,
                extent: Extent::Shortened {
                    element: (start, end),
                    left_out: (cut, end),
                },
                language: None,
                reasons: Vec::new(),
            };
            let text = Text {
                inside: None,
                passages: vec![passage],
                paragraphs: Vec::new(),
                commencement: Vec::new(),
            };
            Ok(Ok(vec![Record {
                text: Some(text),
                ..Record::default()
            }]))
        });
    });
    let index = fs::read_to_string(root.join("out/records.json")).unwrap_or_default();
    fs::remove_dir_all(&root).unwrap();
    match done {
        Ok(said) => Ok((said, index)),
        Err(Failure::Usage(problem) | Failure::Source(problem)) => Err(problem),
    }
}

/// The case's own words for a passage that ends at `cut`.
fn cut_case(extent: &str, cut: &str, left_out: &str) -> String {
    let (start, cut) = (NEXT.find("<p nr='1'>").unwrap(), NEXT.find(cut).unwrap());
    let text = quoted(&NEXT[start..cut]);
    format!(r#"{extent} {left_out} start = {start}, end = {cut}, text = "{text}""#)
}

#[test]
fn a_shortened_passage_builds_only_when_the_case_states_the_same_cut_and_rest() {
    const OWN: &str = r#"outcome = "end_not_certain", extent = "shortened_element","#;
    let end = NEXT.find("<p nr='2'>").unwrap();
    let rest = |from: &str| {
        let start = NEXT.find(from).unwrap();
        let text = quoted(&NEXT[start..end]);
        format!(r#"left_out = {{start = {start}, end = {end}, text = "{text}"}},"#)
    };
    let right = cut_case(OWN, "<b>", &rest("<b>"));
    let (said, index) = heading("build-package", "<b>", &right).unwrap();
    assert!(
        said.contains("shortened\tinputs/note.xml\t1 passage(s)"),
        "{said}"
    );
    let index = Value::parse(index.as_bytes()).unwrap();
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::text).map(str::to_string);
    assert_eq!(
        text(&index, "format").unwrap(),
        "checkablelaw.document-index/0.3-trial"
    );
    let first = |value: &Value, key: &str| value.get(key).unwrap().array().unwrap()[0].clone();
    let snapshot = first(&first(&index, "records"), "snapshots");
    let passage = first(&snapshot, "passages");
    assert_eq!(text(&passage, "extent").unwrap(), "shortened_element");
    let piece = |key: &str| {
        let at = passage.get(key).unwrap();
        let offset = |key| at.get(key).and_then(Value::offset).unwrap();
        let raw = &NEXT[offset("start")..offset("end")];
        assert_eq!(text(at, "sha256").unwrap(), sha256(raw.as_bytes()), "{key}");
        raw
    };
    assert_eq!(
        piece("stated_in").to_string() + piece("left_out"),
        piece("element")
    );
    assert_eq!(piece("left_out"), "<b>Of <i>strings</i></b></p>");

    for (name, cut, case, wanted) in [
        (
            "called whole",
            "<b>",
            cut_case(
                r#"outcome = "end_not_certain", extent = "whole","#,
                "<b>",
                "",
            ),
            "b\textent",
        ),
        (
            "called found",
            "<b>",
            right.replace("end_not_certain", "found"),
            "b\toutcome",
        ),
        (
            "no extent",
            "<b>",
            cut_case(r#"outcome = "end_not_certain","#, "<b>", ""),
            "b\textent",
        ),
        ("no rest", "<b>", cut_case(OWN, "<b>", ""), "b\tleft_out"),
        (
            "another rest",
            "<b>",
            cut_case(OWN, "<b>", &rest("<i>")),
            "b\tleft_out",
        ),
        // The reader's cut is right in form, and only the case knows the heading starts earlier.
        ("cut too late", "<i>", right.clone(), "b\tend"),
    ] {
        let problem = heading("build-package", cut, &case).unwrap_err();
        let wanted = format!("answer_differs_from_case\t{wanted}");
        assert!(problem.contains(&wanted), "{name}: {problem}");
    }
    let problem = heading("check-inputs", "strings", &right).unwrap_err();
    assert!(
        problem.starts_with("cut_is_not_before_an_element"),
        "{problem}"
    );
}

#[test]
fn a_shortened_passage_is_never_found_and_gives_no_text() {
    for cut in ["<b>", "<i>"] {
        let (answer, _) = heading("lookup", cut, "").unwrap();
        let answer = Value::parse(answer.as_bytes()).unwrap();
        let outcome = answer.get("outcome").and_then(Value::text);
        assert_eq!(outcome, Some("end_not_certain"), "{cut}");
        assert!(answer.get("passage").is_none(), "{cut}");
        let [candidate] = answer.get("candidates").unwrap().array().unwrap() else {
            panic!("{cut}: not one candidate");
        };
        for piece in [candidate, candidate.get("left_out").unwrap()] {
            assert!(piece.get("text").is_none(), "{cut}");
        }
        assert!(candidate.get("element").is_some(), "{cut}");
    }
}

/// Changes a file and records it again, as anyone who can write in `inputs/` can.
fn renew(root: &Path, file: &str, data: &[u8]) {
    let old = fs::read(root.join(file)).unwrap();
    swap(root, "inputs/retrieval.toml", &fact(&old), &fact(data));
    fs::write(root.join(file), data).unwrap();
}

#[test]
fn a_file_that_only_your_own_record_vouches_for_is_named_with_its_digest() {
    let law = |root: &Path| fs::read(root.join("inputs/A.xml")).unwrap();
    let digest = std::cell::Cell::new(String::new());
    let said = |change: &dyn Fn(Vec<u8>) -> Vec<u8>| {
        one_day(&["check-inputs"], |root, _| {
            let data = change(law(root));
            digest.set(sha256(&data));
            renew(root, "inputs/A.xml", &data);
        })
        .unwrap()
    };
    for change in [&(|data| data) as &dyn Fn(Vec<u8>) -> Vec<u8>, &|data| {
        [&data[..], b"\n"].concat()
    }] {
        let said = said(change);
        let line = format!("inputs/A.xml\town digest only, SHA-256 {}", digest.take());
        assert!(said.contains(&line), "{said}");
    }
    let backed = one_day(&["check-inputs"], |root, readers| {
        let digest = sha512(&law(root));
        let stated = format!(r#"file = {{publisher_sha512 = "{digest}", path"#);
        swap(root, "Source.toml", "file = {path", &stated);
        relist(readers, move |rows| rows[0].sha512 = Some(digest.clone()));
    });
    assert!(
        backed
            .unwrap()
            .contains("own digest, and the one in the list")
    );
}

#[test]
fn both_commands_name_an_edition_that_is_not_read_and_why() {
    let law = Dated {
        list: vec![
            ("A", "2024-01-01", Some("2024-06-30")),
            ("B", "2024-07-01", Some("2024-12-31")),
        ],
        editions: vec![("A", SINCE), ("B", SINCE)],
        coverage: ("2024-01-01", "2024-12-31"),
        open_end: "",
        cases: vec![("2024-05-01", None, "A")],
    };
    let root = law.write("");
    let old = fs::read_to_string(root.join("inputs/B.xml")).unwrap();
    let new = old.replace("'valid'", "'mist'");
    renew(&root, "inputs/B.xml", new.as_bytes());
    let at = new.find("<article").unwrap();
    let expected = format!(
        "edition not read\tTIDE B\tinputs/B.xml\tunsupported_status at byte {at}\tunsupported_format\tno article in this whole edition can be found or cited"
    );
    let package = root.join("package").to_str().unwrap().to_string();
    for words in [
        vec!["check-inputs".into()],
        vec!["build-package".into(), package],
    ] {
        let said = command(&root, &words, |readers| {
            let mut described = settings(CONF).unwrap();
            described.numbers.clear();
            *readers = Readers::new(described, true);
        });
        let Ok(said) = said else {
            panic!("{words:?} is refused");
        };
        let named: Vec<_> = said
            .lines()
            .filter(|line| line.starts_with("edition not read"))
            .collect();
        assert_eq!(named, [&expected], "{words:?}");
    }
    let cases = fs::read_to_string(root.join("tests/cases.toml")).unwrap();
    let (day, other) = ("2024-05-01", "2024-08-01");
    let wrong = cases.replace(day, other).replace("\"A\"", "\"B\"");
    fs::write(root.join("tests/cases.toml"), wrong).unwrap();
    let again = root.join("again").to_str().unwrap().to_string();
    let refused = command(&root, &["build-package".into(), again], |readers| {
        let mut described = settings(CONF).unwrap();
        described.numbers.clear();
        *readers = Readers::new(described, true);
    });
    let Err(Failure::Source(problem)) = refused else {
        panic!("a case that expects a text in an edition nobody can read");
    };
    let reason = format!(
        "outcome: 'unsupported_format', not 'found', because inputs/B.xml isn't read: unsupported_status at byte {at}"
    );
    assert!(problem.contains(&reason), "{problem}");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_file_called_pdf_has_to_be_one() {
    for (data, fits) in [
        (&b"x"[..], false),
        (b"<html>Not found</html>", false),
        (b"%PDF-1.4 a page", true),
        (b"\n\n%PDF-1.7 a page", true),
    ] {
        let said = one_day(&["check-inputs"], |root, readers| {
            fs::rename(root.join("inputs/A.xml"), root.join("inputs/A.PDF")).unwrap();
            for file in ["Source.toml", "inputs/retrieval.toml"] {
                swap(root, file, "inputs/A.xml", "inputs/A.PDF");
            }
            relist(readers, |rows| rows[0].file = Some("A.PDF".into()));
            renew(root, "inputs/A.PDF", data);
        });
        match said {
            Ok(said) => assert!(fits && said.contains("\tnot read"), "{said}"),
            Err(problem) => {
                assert!(
                    !fits && problem.starts_with("not_a_pdf\tinputs/A.PDF"),
                    "{problem}"
                );
            }
        }
    }
}

#[test]
fn a_law_without_days_in_force_is_sent_to_the_profile_for_documents() {
    let problem = one_day(&["check-inputs"], |root, _| {
        let days = r#"in_force = {from = "2018-07-01"}, "#;
        swap(root, "Source.toml", days, "");
    });
    let problem = problem.unwrap_err();
    assert!(problem.contains(r#"profile = "document""#), "{problem}");
}

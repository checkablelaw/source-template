//! An invented Source made on the spot, so these tests hold whatever this repository's own Source is.

use crate::Part;
use crate::absence::silent_words;
use crate::command::{Failure, command};
use crate::conf::Settings;
use crate::digest::sha256;
use crate::json::Value;
use crate::source::Source;
use crate::{Listed, Readers, Reading};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const CONF: &str = "
    format = tide_xml
    root = act
    work = @id
    edition = @edition
    article = article in act
    article.number = @number
    paragraph = para in article
    paragraph.number = @number
    repealed = @repealed yes
    other = title in act, annex in act, p in annex article para, i in p
    list.row = edition in editions
    list.work = @work
    list.edition = @label
    list.from = @from
    list.until = @until
    list.file = @file
    second.article = article
    second.article.number = @number
    second.paragraph = para
    second.paragraph.number = @number
    second.no_law = title
    article.looks_like = 9a";
const ARTICLES: &str = "<article number='1'><para number='1'>Dry.</para><para number='2'>Wet.</para></article>\n\
                        <article number='2' repealed='yes'><p>An <i>old</i> tide.</p></article>";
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
            shown: r#"{"from": "2024-01-01"}"#,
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
        let mut record = String::from("path\tbytes\tsha256\n");
        let mut files = vec![
            ("inputs/A.xml", self.law.as_str()),
            ("inputs/list.xml", LIST),
        ];
        files.extend(self.loose.map(|text| ("inputs/annex.xml", text)));
        for (path, text) in files {
            record += &format!("{path}\t{}\t{}\n", text.len(), sha256(text.as_bytes()));
            fs::write(root.join(path), text).unwrap();
        }
        fs::write(root.join("inputs/RETRIEVAL.tsv"), record).unwrap();
        if self.damage {
            fs::write(root.join("inputs/A.xml"), self.law.replace("Dry", "Wet")).unwrap();
        }
        let (register, shown) = (self.register, self.shown);
        let facts = format!(
            r#"{{"package": {{"name": "tide", "version": "1"}}, "register": "{register}", "works": [{{
            "work": "TIDE", "publisher_manifest": {{"path": "inputs/list.xml", "generated_at": "2025-01-01T00:00:00+00:00"}},
            "coverage": {{"from": "2024-01-01", "until": "2024-12-31"}}, "editions": [{{"edition": "A",
            "in_force": {{"from": "2024-01-01", "until": "2024-12-31"}}, "shown": {shown},
            "registered_at": "2024-01-01T00:00:00+00:00", "held": true,
            "file": {{"path": "inputs/A.xml", "publisher_sha512": null}}}}]}}]}}"#
        );
        fs::write(root.join("facts.json"), facts).unwrap();
        let text = "<para number='1'>Dry.</para>";
        let start = self.law.find(text).unwrap();
        let end = start + text.len();
        let status = if self.conf.contains("repealed =") {
            "false"
        } else {
            "null"
        };
        let case = format!(
            r#"[{{"title": "dry", "work": "TIDE", "article": "1", "paragraph": "1", "as_of": "2024-05-01", "outcome": "found",
            "edition": "A", "text": "{text}", "start": {start}, "end": {end}, "repealed": {status}}}]"#
        );
        fs::write(root.join("cases.json"), case).unwrap();
        fs::write(root.join("outline.json"), "{}").unwrap();

        let source = || {
            let mut settings = Settings::new(&self.conf).unwrap();
            let shapes = std::mem::take(&mut settings.numbers);
            Source::load(&root, Readers::new(settings, true), shapes).unwrap()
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
            let mut reading = self::Settings::new(&self.conf)
                .unwrap()
                .edition
                .unwrap()
                .read(self.law.as_bytes())
                .unwrap();
            change(&mut reading);
            let mut readers = Readers::new(Settings::new(&self.conf).unwrap(), true);
            readers.edition = Box::new(move |_| Ok(Ok(reading.clone())));
            source = Source::load(&root, readers, vec!["9a".into()]).unwrap();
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
        fs::write(root.join("reader.conf"), &self.conf).unwrap();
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
            conf: CONF.replace("no_law = title", "no_law = title annex"),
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

    // In plain text a `<` starts no tag.
    for annex in [
        "< Article seven: seals sleep here.",
        "<<Article seven: seals sleep here>>",
        "<Article seven: seals sleep here>",
    ] {
        let text = format!("Article 1. Dry.\n{annex}\n");
        let part = |start, end| Part {
            start,
            end,
            article: None,
            paragraph: None,
            no_law: true,
        };
        let parts = [part(15, 16), part(16, 16 + annex.len())];
        let named = silent_words(text.as_bytes(), &parts);
        assert_eq!(named, [(16, 16 + annex.len())], "{annex}");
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
    let conf: Vec<&str> = CONF
        .lines()
        .filter(|line| !line.contains("second."))
        .collect();
    let once = Tide {
        conf: conf.join("\n"),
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
fn an_unknown_status_stays_unknown_and_the_bwb_has_none() {
    let conf = || CONF.replace("repealed = @repealed yes", "");
    let units = |built: Built| -> Vec<Value> {
        let index = built.index.expect(&built.problem);
        let units = index.get("units").unwrap().array().unwrap();
        units
            .iter()
            .map(|unit| unit.get("repealed").unwrap().clone())
            .collect()
    };
    let open = units(
        Tide {
            conf: conf(),
            ..Tide::default()
        }
        .build(),
    );
    assert_eq!(open, vec![Value::Null; 4]);
    let known = units(Tide::default().build());
    assert_eq!(known, [false, false, false, true].map(Value::Bool));
    let bwb = Tide {
        conf: conf(),
        register: "BWB",
        ..Tide::default()
    }
    .build();
    assert!(
        bwb.problem.starts_with("repealed_unknown_in_bwb"),
        "{}",
        bwb.problem
    );
}

#[test]
fn a_comma_between_names_that_take_a_space_is_refused() {
    for (right, wrong) in [
        ("second.no_law = title", "second.no_law = title, note"),
        ("second.no_law = title", "second.skip = quote, note"),
        ("article = article in act", "article = article in act, part"),
        ("root = act", "root = act\nskip = quote,note"),
    ] {
        let conf = CONF.replacen(right, wrong, 1);
        let problem = Settings::new(&conf).err().unwrap_or_default();
        assert!(problem.contains("space"), "{wrong}: {problem}");
    }
}

#[test]
fn a_comma_in_any_other_name_is_refused() {
    for (right, wrong) in [
        ("repealed = @repealed yes", "repealed = @repealed, yes"),
        ("repealed = @repealed yes", "repealed = @repealed , yes"),
        ("root = act", "root = act,"),
        ("root = act", "root = act\npath = @path,"),
        ("\n    work = @id", "\n    work = @id,"),
        ("list.until = @until", "list.until = @until,"),
        ("second.article = article", "second.article = article, part"),
        (
            "second.article.number = @number",
            "second.article.number = @number,",
        ),
        ("second.paragraph = para", "second.paragraph = para,"),
        ("article.looks_like = 9a", "article.looks_like = 9a, 9"),
    ] {
        assert!(CONF.contains(right), "{right}");
        let conf = CONF.replacen(right, wrong, 1);
        let problem = Settings::new(&conf).err().unwrap_or_default();
        assert!(problem.contains("comma"), "{wrong}: {problem}");
    }
    for (right, other) in [
        ("@repealed yes", "@repealed gone, in part"),
        ("looks_like = 9a", "looks_like = 9,9"),
    ] {
        assert!(CONF.contains(right), "{right}");
        let conf = CONF.replace(right, other);
        assert_eq!(Settings::new(&conf).err(), None, "{other}");
    }
}

#[test]
fn a_comment_behind_a_line_is_refused() {
    for line in [
        "repealed = @repealed yes",
        "second.no_law = title",
        "other = title in act, annex in act",
        "list.until = @until",
    ] {
        assert!(CONF.contains(line), "{line}");
        for comment in [" # gone law", "\t#gone"] {
            let conf = CONF.replacen(line, &format!("{line}{comment}"), 1);
            let problem = Settings::new(&conf).err().unwrap_or_default();
            assert!(problem.contains("a line of its own"), "{line}: {problem}");
        }
    }
    for line in ["# A comment", "edition.program = sh read.sh #1"] {
        let conf = format!("{CONF}\n{line}");
        assert_eq!(Settings::new(&conf).err(), None, "{line}");
    }
}

#[test]
fn text_that_cannot_be_a_name_is_refused() {
    for (right, wrong) in [
        ("second.no_law = title", "second.no_law = title // annex"),
        ("second.no_law = title", "second.no_law = title; annex"),
        ("second.no_law = title", "second.no_law = title (annex)"),
        ("second.no_law = title", "second.no_law = title: annex"),
        ("second.no_law = title", "second.no_law = title | annex"),
        ("second.no_law = title", "second.no_law = title# annex"),
        ("root = act", "root = act\n    skip = quote; note"),
        ("root = act", "root = act;"),
        (
            "article = article in act",
            "article = article in act // part",
        ),
        ("title in act,", "title in act; note in act,"),
        ("list.until = @until", "list.until = @until;"),
        ("article.number = @number", "article.number = @number;"),
        ("@repealed yes", "@repealed: yes"),
        ("@repealed yes", "@repealed yes# gone law"),
    ] {
        assert!(CONF.contains(right), "{right}");
        let conf = CONF.replacen(right, wrong, 1);
        assert!(Settings::new(&conf).is_err(), "{wrong}");
    }
    for (right, other) in [
        (
            "second.no_law = title",
            "second.no_law = meta-data x.y dc:title _h1 Kop",
        ),
        ("root = act", "root = dc:act"),
        (
            "article.number = @number",
            "article.number = kop/nr | kop/@dc:label|@n",
        ),
        ("list.until = @until", "list.until = metadata/eind_datum"),
        ("@repealed yes", "@dc:status gone-2024"),
    ] {
        assert!(CONF.contains(right), "{right}");
        let conf = CONF.replacen(right, other, 1);
        assert_eq!(Settings::new(&conf).err(), None, "{other}");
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
            conf: CONF.replace("no_law = title", &format!("no_law = {names}")),
            ..tide
        }
        .build()
    };
    let right = with("title");
    assert_eq!((&*right.problem, &*right.outcome), ("", "not_indexed"));
    let loose = with("title the annex stays open");
    assert_eq!(
        (&*loose.outcome, &*loose.absent()),
        ("refused", "no package")
    );
    for word in ["the", "stays", "open"] {
        let named = format!("no_law_name_in_no_file\treader.conf\t'{word}'");
        assert!(loose.problem.contains(&named), "{}", loose.problem);
    }
    assert!(!loose.problem.contains("'annex'") && !loose.problem.contains("'title'"));
}

#[test]
fn loose_text_behind_a_repealed_value_never_makes_repealed_law_valid() {
    let with = |rule: &str, status: &str| {
        let law = Tide::default().law;
        Tide {
            law: law.replace("repealed='yes'", &format!("repealed='{status}'")),
            conf: CONF.replace("@repealed yes", rule),
            ..Tide::default()
        }
        .build()
    };
    for rule in [
        "@repealed yes // gone law",
        "@repealed yes gone law",
        "@repealed yes;",
        "@repealed = yes",
        "@repealed \"yes\"",
        "@repealed yes | gone",
    ] {
        let built = with(rule, "yes");
        let code = built.problem.split('\t').next();
        assert_eq!(code, Some("repealed_value_in_no_file"), "{rule}");
        assert!(built.index.is_none(), "{rule}");
    }
    for value in ["yes", "gone, in part", "no longer in force"] {
        let built = with(&format!("@repealed {value}"), value);
        assert_eq!(built.problem, "", "{value}");
        let index = built.index.unwrap();
        let last = index.get("units").unwrap().array().unwrap().last().unwrap();
        assert_eq!(last.get("repealed"), Some(&Value::Bool(true)), "{value}");
    }
    let own_reader = Tide {
        conf: CONF.replace("@repealed yes", "@repealed yes gone law"),
        ..Tide::default()
    }
    .build_with(Some(Box::new(|_| {})));
    assert_eq!(own_reader.problem, "");

    // A Source of which no file can be read has no article that could pass for valid.
    let unread = Tide {
        conf: CONF
            .replace("@repealed yes", "@repealed gone, in part")
            .replace("root = act", "root = law"),
        ..Tide::default()
    }
    .build();
    assert!(
        !unread.problem.contains("repealed_value_in_no_file"),
        "{}",
        unread.problem
    );
}

#[test]
fn a_source_where_nothing_is_repealed_says_so() {
    let says = |conf: String| {
        let built = Tide {
            conf,
            ..Tide::default()
        }
        .build();
        assert_eq!(built.problem, "");
        let line = "nothing is marked as repealed";
        let printed = built.printed.contains(line);
        assert_eq!(built.lines.contains(line), printed, "{}", built.printed);
        printed
    };
    assert!(!says(CONF.into()));
    for wrong in ["@repeald yes", "@repealed Yes"] {
        assert!(says(CONF.replace("@repealed yes", wrong)), "{wrong}");
    }
    assert!(!says(CONF.replace("repealed = @repealed yes", "")));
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
        let conf = CONF.replace("title in act", "title in act article");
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

/// Builds a law from the publisher's list, as (label, from, until), and the editions `facts.json`
/// takes from it, as (label, shown). Each case is (as_of, as_known_on, the edition it expects).
#[derive(Clone)]
struct Dated {
    list: Vec<(&'static str, &'static str, Option<&'static str>)>,
    editions: Vec<(&'static str, &'static str)>,
    coverage: (&'static str, &'static str),
    open_end: &'static str,
    cases: Vec<(&'static str, Option<&'static str>, &'static str)>,
}

const SINCE: &str = r#"{"from": "2011-01-01"}"#;
const STATED: &str = r#""open_end": {"statement": "The register states the end of every edition that has ended.",
    "source": "the register's manual", "checked_on": "2024-12-31"},"#;

impl Dated {
    /// The problem that stops the package, or what `check-inputs` says about its days.
    fn build(&self) -> Result<String, String> {
        let root = self.write("");
        let mut settings = Settings::new(CONF).unwrap();
        let shapes = std::mem::take(&mut settings.numbers);
        let built = Source::load(&root, Readers::new(settings, true), shapes).and_then(|source| {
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
            let until = end(*until, r#", "until": ""#, "\"");
            let paragraph = paragraph(label);
            let more = more.replace("EDITION", label);
            files.push((
                format!("inputs/{label}.xml"),
                format!("<act id='TIDE' edition='{label}'><title>Tides</title><article number='1'>{paragraph}</article>{more}</act>"),
            ));
            editions.push(format!(
                r#"{{"edition": "{label}", "in_force": {{"from": "{from}"{until}}}, "shown": {shown},
                "registered_at": "2011-01-01T00:00:00+00:00", "held": true,
                "file": {{"path": "inputs/{label}.xml", "publisher_sha512": null}}}}"#
            ));
        }
        let mut record = String::from("path\tbytes\tsha256\n");
        for (path, text) in &files {
            record += &format!("{path}\t{}\t{}\n", text.len(), sha256(text.as_bytes()));
            fs::write(root.join(path), text).unwrap();
        }
        fs::write(root.join("inputs/RETRIEVAL.tsv"), record).unwrap();
        let ((from, until), open_end) = (self.coverage, self.open_end);
        let facts = format!(
            r#"{{"package": {{"name": "tide", "version": "1"}}, "register": "TIDES", "works": [{{"work": "TIDE", {open_end}
            "publisher_manifest": {{"path": "inputs/list.xml", "generated_at": "2025-01-01T12:00:00+00:00"}},
            "coverage": {{"from": "{from}", "until": "{until}"}}, "editions": [{}]}}]}}"#,
            editions.join(", ")
        );
        fs::write(root.join("facts.json"), facts).unwrap();
        let cases = self.cases.iter().map(|(as_of, as_known_on, label)| {
            let text = paragraph(label);
            let law = &files.iter().find(|(path, _)| *path == format!("inputs/{label}.xml")).unwrap().1;
            let start = law.find(&text).unwrap();
            let known = end(*as_known_on, r#""as_known_on": ""#, "\",");
            format!(
                r#"{{"title": "{as_of} {as_known_on:?}", "work": "TIDE", "article": "1", "paragraph": "1", "as_of": "{as_of}",
                {known} "outcome": "found", "edition": "{label}", "text": "{text}", "start": {start}, "end": {}, "repealed": false}}"#,
                start + text.len()
            )
            .replace("Some(\"", "")
            .replace("\")", "")
        });
        let cases: Vec<String> = cases.collect();
        fs::write(root.join("cases.json"), format!("[{}]", cases.join(", "))).unwrap();
        fs::write(root.join("outline.json"), "{}").unwrap();
        fs::write(root.join("reader.conf"), CONF).unwrap();
        root
    }

    fn code(&self) -> String {
        match self.build() {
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
            ("A", r#"{"from": "2024-01-01", "until": "2024-06-30"}"#),
            ("B", r#"{"from": "2024-07-01"}"#),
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
    assert_eq!(law.build(), Ok(String::new()));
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
fn a_repeal_in_one_edition_never_hides_another_mark_in_the_next() {
    let law = Dated {
        list: vec![
            ("yes", "2024-01-01", Some("2024-06-30")),
            ("lapsed", "2024-07-01", Some("2024-12-31")),
        ],
        editions: vec![("yes", SINCE), ("lapsed", SINCE)],
        coverage: ("2024-01-01", "2024-12-31"),
        open_end: "",
        cases: vec![("2024-05-01", None, "yes"), ("2024-08-01", None, "lapsed")],
    };
    let says = |status: &str| {
        let root = law.write(&format!(
            "<article number='2' repealed='{status}'><para number='1'>Old.</para></article>"
        ));
        let package = root.join("package");
        let run = |arguments: &[&str]| {
            let arguments: Vec<String> = arguments.iter().map(|a| a.to_string()).collect();
            let answer = command(&root, &arguments, |_| {});
            let answer = answer.unwrap_or_else(|_| panic!("{arguments:?} refused"));
            let lines = answer.lines().filter(|line| line.contains("as repealed"));
            let lines = lines.map(|line| line.split("\tcheck").next().unwrap());
            let lines = lines.map(|line| line.split(". Check").next().unwrap());
            lines
                .map(|line| line.replace('\t', " "))
                .collect::<Vec<_>>()
        };
        let checked = run(&["check-inputs"]);
        assert_eq!(checked, run(&["build-package", package.to_str().unwrap()]));
        fs::remove_dir_all(&root).unwrap();
        checked
    };
    let nothing = |label| format!("nothing is marked as repealed TIDE {label}");
    let some =
        |label| format!("marked as repealed TIDE {label} 2 of 4 articles and paragraphs: 2, 2(1)");
    assert_eq!(says("EDITION"), [some("yes"), nothing("lapsed")]);
    assert_eq!(says("yes"), [some("yes"), some("lapsed")]);
    assert_eq!(says("no"), [nothing("yes"), nothing("lapsed")]);
}

#[test]
fn a_repealed_number_never_starts_a_line_of_its_own() {
    let with = |number: &str| {
        let own = format!("<article repealed='yes'><nr>{number}</nr>");
        let tide = Tide::default();
        Tide {
            law: tide
                .law
                .replace("<article number='2' repealed='yes'>", &own),
            conf: CONF.replace("article.number = @number", "article.number = @number | nr"),
            ..tide
        }
        .build()
    };
    let forged = "2\nok\tinputs/B.xml\town and publisher digest";
    for (number, shown) in [
        ("2", "2"),
        ("8 bis", "8 bis"),
        ("\u{a7} 2\u{b0}", "\u{a7} 2\u{b0}"),
        (forged, r"2\nok\tinputs/B.xml\town and publisher digest"),
        ("2\u{2028}ok\u{85}3", r"2\u{2028}ok\u{85}3"),
        (r"2\n3", r"2\\n3"),
    ] {
        let built = with(number);
        assert_eq!(built.problem, "", "{number}");
        let line = format!("\t1 of 4 articles and paragraphs: {shown}. Check in the file");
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
    let (a, b, c) = ("2011-11-22", "2018-07-01", "2022-05-28");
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
            one(&all[..1], "A", a, "2011-11-23", ""),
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
                coverage: ("2011-11-21", a),
                ..one(&all[..1], "A", a, a, "")
            },
            "day_without_edition",
        ),
        (
            "an end of 9999-12-31 the publisher states",
            one(&[("A", a, Some("9999-12-31"))], "A", a, "2026-12-31", ""),
            "built",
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
            ("A", r#"{"from": "2011-11-22", "until": "2023-12-31"}"#),
            ("B", r#"{"from": "2024-01-01"}"#),
        ],
        coverage: (b, today),
        open_end: STATED,
        cases: vec![(b, Some("2023-12-31"), "A"), (b, None, "B")],
    };
    assert_eq!(replaced.code(), "built", "{:?}", replaced.build());

    let lines = one(&all, "B", b, b, "").build().unwrap();
    assert!(
        lines.contains("TIDE A\tlisted from 2011-11-22 without an end"),
        "{lines}"
    );
    let lines = one(&all[..1], "A", a, today, STATED).build().unwrap();
    assert!(
        lines.contains("The register states the end of every edition"),
        "{lines}"
    );
}

#[test]
fn what_the_publisher_says_about_an_open_end_has_a_source_and_a_day() {
    for open_end in [
        r#""open_end": true,"#,
        r#""open_end": {"statement": "It ends when it ends."},"#,
        r#""open_end": {"statement": " ", "source": "manual", "checked_on": "2024-12-31"},"#,
        r#""open_end": {"statement": "Yes.", "source": "manual", "checked_on": "last week"},"#,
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
            problem.starts_with("facts.json, TIDE: 'open_end'"),
            "{open_end}: {problem}"
        );
    }
}

const PLAIN: &str = "Plain";
/// Every character that starts a line somewhere, with a status line behind it.
const FORGED: &str =
    "P\nok\tinputs/B.xml\town and publisher digest\rok\u{85}ok\u{b}ok\u{2028}ok\u{2029}ok\\n";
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
    for file in ["facts.json", "cases.json"] {
        swap(
            root,
            file,
            r#""work": "TIDE""#,
            &format!(r#""work": "{}""#, quoted(name)),
        );
        swap(
            root,
            file,
            r#""edition": "A""#,
            &format!(r#""edition": "{}""#, quoted(name)),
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
    swap(root, "facts.json", "inputs/A.xml", &quoted(&file));
    swap(root, "inputs/RETRIEVAL.tsv", "inputs/A.xml", &file);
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
    let row = format!("{path}\t{}\t{}\n", LOOSE.len(), sha256(LOOSE.as_bytes()));
    let record = fs::read_to_string(root.join("inputs/RETRIEVAL.tsv")).unwrap();
    fs::write(root.join("inputs/RETRIEVAL.tsv"), record + &row).unwrap();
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

/// Takes the end of edition A away, in the publisher's list and in `facts.json`.
fn open(root: &Path, readers: &mut Readers) {
    swap(
        root,
        "facts.json",
        r#""from": "2024-07-01", "until": "2024-12-31""#,
        r#""from": "2024-07-01""#,
    );
    relist(readers, |rows| {
        for row in rows.iter_mut().filter(|row| row.from == "2024-07-01") {
            row.until = None;
        }
    });
}

fn explain(root: &Path, statement: &str) {
    let text = quoted(statement);
    let stated = format!(
        r#""open_end": {{"statement": "{text}", "source": "{text}", "checked_on": "2024-12-31"}}, "publisher_manifest""#
    );
    swap(root, "facts.json", r#""publisher_manifest""#, &stated);
}

fn listed(edition: &str, from: &str, until: Option<&str>) -> Listed {
    Listed {
        work: "TIDE".into(),
        edition: edition.into(),
        from: from.into(),
        until: until.map(str::to_string),
        file: Some("other.xml".into()),
        sha512: None,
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
        ("nothing is marked as repealed", &both, rename),
        ("marked as repealed", &both, |root, value, readers| {
            rename(root, value, readers);
            reread(readers, |reading| {
                let second = reading.units.iter_mut().filter(|unit| unit.article == "2");
                second.for_each(|unit| unit.repealed = Some(true));
            });
        }),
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
            "days rest on the publisher's word",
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
        ("own_digest_mismatch", &both, |root, value, _| {
            add_loose(root, value);
            fs::write(root.join(format!("inputs/{value}.txt")), "Changed.").unwrap();
        }),
        (
            "publisher_digest_mismatch",
            &both,
            |root, value, readers| {
                move_law(root, value, readers);
                let digest = format!(r#""publisher_sha512": "{}""#, "0".repeat(128));
                swap(root, "facts.json", r#""publisher_sha512": null"#, &digest);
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
                "facts.json",
                r#""until": "2024-12-31"}, "editions""#,
                r#""until": "2025-01-31"}, "editions""#,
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
                "facts.json",
                r#""until": "2024-12-31"}, "editions""#,
                r#""until": "2025-01-31"}, "editions""#,
            );
            rename(root, value, readers);
        }),
        ("open_end_contradicted", &both, |root, value, readers| {
            open(root, readers);
            explain(root, "It says so.");
            relist(readers, |rows| rows.push(listed("C", "2024-09-01", None)));
            rename(root, value, readers);
        }),
        (
            "editions_shown_on_the_same_days",
            &both,
            |root, value, readers| {
                swap(
                    root,
                    "facts.json",
                    r#""until": "2024-06-30""#,
                    r#""until": "2024-07-31""#,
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
        ("repealed_unknown_in_bwb", &both, |root, value, readers| {
            swap(
                root,
                "facts.json",
                r#""register": "TIDES""#,
                r#""register": "BWB""#,
            );
            move_law(root, value, readers);
            reread(readers, |reading| {
                reading
                    .units
                    .iter_mut()
                    .for_each(|unit| unit.repealed = None);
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
                fs::write(root.join("cases.json"), "[]").unwrap();
            },
        ),
        ("facts.json lists", &both, |root, value, readers| {
            swap(root, "facts.json", r#""edition": "B""#, r#""edition": "A""#);
            rename(root, value, readers);
        }),
        ("facts.json lists", &both, |root, value, readers| {
            rename(root, value, readers);
            let facts = fs::read(root.join("facts.json")).unwrap();
            let mut facts = Value::parse(&facts).unwrap();
            let work = facts.get("works").unwrap().array().unwrap()[0].clone();
            facts.set("works", Value::Array(vec![work.clone(), work]));
            fs::write(root.join("facts.json"), facts.page()).unwrap();
        }),
        ("facts.json,", &both, |root, value, readers| {
            rename(root, value, readers);
            let day = format!(r#""coverage": {{"from": "{}""#, quoted(value));
            swap(
                root,
                "facts.json",
                r#""coverage": {"from": "2024-01-01""#,
                &day,
            );
        }),
        ("facts.json,", &both, |root, value, readers| {
            rename(root, value, readers);
            let period = format!(r#""coverage": {{"{}": 1, "from""#, quoted(value));
            swap(root, "facts.json", r#""coverage": {"from""#, &period);
        }),
        ("facts.json,", &both, |root, value, readers| {
            rename(root, value, readers);
            let time = format!(r#""generated_at": "{}""#, quoted(value));
            swap(
                root,
                "facts.json",
                r#""generated_at": "2025-01-01T12:00:00+00:00""#,
                &time,
            );
        }),
        ("facts.json,", &one, |root, value, readers| {
            rename(root, value, readers);
            swap(root, "facts.json", r#""held": true"#, r#""held": 1"#);
        }),
        ("facts.json,", &one, |root, value, _| {
            let day = format!(r#""coverage": {{"from": ["{}"]"#, quoted(value));
            swap(
                root,
                "facts.json",
                r#""coverage": {"from": "2024-07-01""#,
                &day,
            );
        }),
        ("publisher_list_unreadable", &one, |root, value, readers| {
            let file = format!("inputs/{value}.xml");
            fs::rename(root.join("inputs/list.xml"), root.join(&file)).unwrap();
            swap(root, "facts.json", "inputs/list.xml", &quoted(&file));
            swap(root, "inputs/RETRIEVAL.tsv", "inputs/list.xml", &file);
            readers.list = Box::new(|_| Ok(Err(crate::unreadable("unknown", 0))));
        }),
        ("facts.json,", &one, |root, value, readers| {
            rename(root, value, readers);
            swap(
                root,
                "facts.json",
                r#""held": true"#,
                r#""held": true, "withdrawn": {}"#,
            );
        }),
        ("inputs/", &one, |root, value, readers| {
            move_law(root, value, readers);
            swap(
                root,
                "facts.json",
                r#""publisher_sha512": null"#,
                r#""publisher_sha512": 1"#,
            );
        }),
        ("inputs/", &one, |root, value, readers| {
            move_law(root, value, readers);
            swap(root, "facts.json", r#", "publisher_sha512": null"#, "");
        }),
    ];
    let texts: Vec<(&str, &Dated, Scene)> = vec![
        ("ok", &both, |_, value, readers| {
            readers.second = value.into()
        }),
        (
            "days rest on the publisher's word",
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
        ("built", &both, |root, value, _| {
            let own = format!(r#""name": "{0}", "version": "{0}""#, quoted(value));
            swap(
                root,
                "facts.json",
                r#""name": "tide", "version": "1""#,
                &own,
            );
        }),
        ("unlisted_file", &both, |root, value, _| {
            let name = value.replace('/', "-");
            fs::write(root.join("inputs").join(name), "").unwrap();
        }),
        ("not_in_retrieval_record", &both, |root, value, _| {
            swap(root, "facts.json", "inputs/A.xml", &quoted(value));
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
            let row = format!(r#"["{}", null, false"#, quoted(value));
            swap(root, "outline.json", r#"["2", null, false"#, &row);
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
        ("cases.json,", &both, |root, value, _| {
            let (title, name) = (quoted("2024-08-01 None"), quoted(value));
            swap(root, "cases.json", &title, &name);
            swap(
                root,
                "cases.json",
                r#""edition": "A""#,
                &format!(r#""edition": "{name}""#),
            );
        }),
        ("cases.json,", &both, |root, value, _| {
            let (title, name) = (quoted("2024-08-01 None"), quoted(value));
            swap(root, "cases.json", &title, &name);
            swap(
                root,
                "cases.json",
                r#""as_of": "2024-08-01""#,
                &format!(r#""as_of": "{name}""#),
            );
        }),
        ("case_differs_from_file", &both, |root, value, _| {
            swap(root, "cases.json", "2024-08-01 None", &quoted(value));
            swap(root, "cases.json", "Tide A.", "Tide Z.");
        }),
        ("answer_differs_from_case", &both, |root, value, _| {
            swap(root, "cases.json", "2024-08-01 None", &quoted(value));
            let outcome = format!(r#""outcome": "{}""#, quoted(value));
            swap(root, "cases.json", r#""outcome": "found""#, &outcome);
        }),
        ("answer_differs_from_case", &both, |root, value, _| {
            let status = format!(r#""repealed": ["{}"]"#, quoted(value));
            swap(root, "cases.json", r#""repealed": false"#, &status);
        }),
    ];
    let says = |law: &Dated, name: &str, value: &str, scene: Scene| {
        let root = law.write("<article number='2'><para number='1'>Old.</para></article>");
        let package = root.join("package").to_str().unwrap().to_string();
        let arguments: Vec<String> = match name {
            "check-inputs" => vec![name.into()],
            _ => vec![name.into(), package],
        };
        let answer = command(&root, &arguments, |readers| scene(&root, value, readers));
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
            let sorted = |text: &str| {
                let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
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
fn a_name_in_reader_conf_never_starts_a_line_of_its_own() {
    let law = Dated {
        list: vec![("A", "2024-01-01", Some("2024-12-31"))],
        editions: vec![("A", SINCE)],
        coverage: ("2024-01-01", "2024-12-31"),
        open_end: "",
        cases: vec![("2024-05-01", None, "A")],
    };
    let breaks = ("a\rok\u{85}ok\u{2028}b", r"a\rok\u{85}ok\u{2028}b");
    for (from, to, (name, shown), said) in [
        ("format", "NAME = own\nformat", breaks, "'NAME' isn't a key"),
        (
            "format",
            "NAME = #\nformat",
            breaks,
            "'NAME': put a comment",
        ),
        ("work = @id", "work = @NAME", breaks, "'NAME' isn't a name"),
        (
            "article in act",
            "article NAME",
            breaks,
            "'article NAME' isn't written as",
        ),
        ("repealed yes", "repealed NAME", breaks, "has 'NAME'"),
        (
            "list.row",
            "edition.program = NAME\nlist.row",
            ("a\u{1b}b", r"a\u{1b}b"),
            "'NAME edition' can't start",
        ),
    ] {
        let root = law.write("");
        swap(&root, "reader.conf", from, &to.replace("NAME", name));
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

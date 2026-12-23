//! An invented Source made on the spot, so these tests hold whatever this repository's own Source is.

use crate::conf::Settings;
use crate::digest::sha256;
use crate::json::Value;
use crate::source::Source;
use crate::{Readers, Reading};
use std::fs;
use std::path::PathBuf;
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
    lines: String,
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
        let built = Built {
            problem,
            lines: if clean {
                source.absences().unwrap().join("\n")
            } else {
                String::new()
            },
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

//! When an index says that it lists every article and paragraph.

use super::*;
use crate::absence::{Evidence, incomplete, ordered};
use crate::scan::Part;
use crate::{OtherText, Unit};

fn days() -> Vec<(String, Value)> {
    vec![
        ("effective_from".into(), Value::Null),
        ("retroactive_amendments".into(), Value::Array(Vec::new())),
    ]
}

/// Builds with a reader that states the days, takes `text` for a text outside the articles and
/// leaves out the articles in `skipped`.
fn build(tide: Tide, text: Option<&str>, skipped: &'static [&'static str]) -> Built {
    let place = text.map(|text| {
        let start = tide.law.find(text).unwrap();
        (start, start + text.len())
    });
    let change: Change = Box::new(move |reading| {
        reading
            .units
            .retain(|unit| !skipped.contains(&&*unit.article));
        for unit in &mut reading.units {
            unit.more = days();
        }
        let text = |(start, end)| OtherText {
            kind: None,
            path: "/Text".into(),
            start,
            end,
            status: Status::Unknown,
            more: days(),
        };
        reading.texts = Some(place.map(text).into_iter().collect());
    });
    tide.build_with(Some(change))
}

fn complete(built: &Built) -> Option<bool> {
    let index = built.index.as_ref().expect(&built.problem);
    index.get("complete").and_then(Value::bool)
}

#[test]
fn an_index_is_complete_only_when_both_readings_account_for_everything() {
    let annex = "<annex>Seals sleep here.</annex>";
    for (add, text, skipped, wanted) in [
        ("", None, &[][..], true),
        (annex, Some(annex), &[], true),
        (annex, None, &[], false),
        ("", None, &["2"], false),
    ] {
        let built = build(Tide::with(add), text, skipped);
        assert_eq!(complete(&built), Some(wanted), "{add} {skipped:?}");
        // It asks for article 7, which nobody stated absent.
        let outcome = match wanted {
            true => "absent_in_edition",
            false => "not_indexed",
        };
        assert_eq!(built.outcome, outcome, "{add} {skipped:?}");
    }
    let loose = Tide {
        loose: Some("<annex/>"),
        ..Tide::default()
    };
    assert_eq!(complete(&build(loose, None, &[])), Some(false));
}

/// What `incomplete` says about an invented law, when both readings find these units and call these
/// texts no law.
fn why(law: &str, units: &[(&str, &str, Option<&str>)], no_law: &[&str]) -> Option<String> {
    let place = |text: &str| {
        let start = law.find(text).expect(text);
        (start, start + text.len())
    };
    let mut parts = Vec::new();
    for (text, article, paragraph) in units {
        let (start, end) = place(text);
        parts.push(Part {
            start,
            end,
            article: Some(article.to_string()),
            paragraph: paragraph.map(str::to_string),
            no_law: false,
            status: Status::Current,
        });
    }
    let units = parts.iter().map(|part| Unit {
        article: part.article.clone().unwrap(),
        paragraph: part.paragraph.clone(),
        path: format!("/{}", part.start),
        parents: Vec::new(),
        start: part.start,
        end: part.end,
        status: part.status,
        more: Vec::new(),
    });
    let units: Vec<Unit> = units.collect();
    for (start, end) in no_law.iter().map(|text| place(text)) {
        parts.push(Part {
            start,
            end,
            article: None,
            paragraph: None,
            no_law: true,
            status: Status::Unknown,
        });
    }
    let parts = ordered(parts, law.len()).unwrap();
    let evidence = Evidence {
        data: law.as_bytes(),
        units: &units,
        parts: Some(&parts),
        shapes: &["9a".into()],
        loose: &[],
    };
    incomplete(&evidence, &[])
}

/// Here both readings make the same mistake, so comparing the two shows nothing.
#[test]
fn what_both_readings_miss_keeps_an_index_from_being_complete() {
    const ONE: &str = "<art n='1'><p n='1'>Dry.</p><p n='2'>Wet.</p></art>";
    const P1: &str = "<p n='1'>Dry.</p>";
    const P2: &str = "<p n='2'>Wet.</p>";
    let all = [(ONE, "1", None), (P1, "1", Some("1")), (P2, "1", Some("2"))];
    let law = |more: &str| format!("<act>{ONE}{more}</act>");
    let with = |units, more: &str, no_law: &[&str]| {
        why(&law(more), units, &[&["<act>", "</act>"], no_law].concat())
    };
    let title = "<h>Tides</h>";
    assert_eq!(with(&all, title, &[title]), None);

    for more in [
        "<art n='2'>Gone.</art>",
        "<annex><art n='2'>Gone.</art></annex>",
        "<h>Old <p n='3'>Gone.</p></h>",
    ] {
        let said = with(&all, more, &[more]).expect(more);
        assert!(said.contains("the name of an article"), "{said}");
    }
    let said = with(&all[..2], title, &[title, P2]).unwrap();
    assert!(said.contains("the name of an article"), "{said}");
    let alone = [(ONE, "2", None), (P1, "1", Some("1"))];
    let said = with(&alone, title, &[title, P2]).unwrap();
    assert_eq!(said, "1(1) has no article around it");
    let said = with(&all[..1], title, &[title]).unwrap();
    assert!(
        said.starts_with("neither reading found a paragraph"),
        "{said}"
    );
}

#[test]
fn a_paragraph_under_another_name_or_a_label_for_more_than_one_leaves_doubt() {
    let one = "<art><p>Dry.</p></art>";
    let said = |second: &str, label: &str, no_law: &[&str]| {
        let law = format!("<act>{one}{second}</act>");
        let units = [
            (one, "1", None),
            ("<p>Dry.</p>", "1", Some("1")),
            (second, label, None),
        ];
        why(&law, &units, &[&["<act>", "</act>"], no_law].concat())
    };
    for text in ["A tide of 1953.", "Read: <li>1. ebb</li><li>2. flood</li>"] {
        assert_eq!(
            said(&format!("<art>{text}</art>"), "2", &[]),
            None,
            "{text}"
        );
    }
    for text in [
        "1. Ebb.",
        "<li>(1) Ebb.</li>",
        "&#167; 1 Ebb.",
        "<b/>\n <i>1</i> Ebb.",
    ] {
        let why = said(&format!("<art>{text}</art>"), "2", &[]).expect(text);
        assert!(why.contains("start with a number"), "{why}");
    }
    let title = "<h>Article 2</h>";
    let titled = said(&format!("<art>{title}1. Ebb.</art>"), "2", &[title]).unwrap();
    assert!(titled.contains("start with a number"), "{titled}");
    for (label, wanted) in [
        ("2-4", "2-4 can stand for more than one"),
        ("(1)", "(1) is there twice"),
    ] {
        assert_eq!(said("<art>Ebb.</art>", label, &[]).as_deref(), Some(wanted));
    }
    let raised = said("<art>Article 2<sup>1</sup> Ebb.</art>", "2", &[]).unwrap();
    assert!(raised.contains("raised number"), "{raised}");
}

/// A day left out isn't a day that the file doesn't give.
#[test]
fn a_case_with_null_needs_a_reader_that_states_the_days() {
    let null = r#""status": "current", "effective_from": null"#;
    let problem = one_day(&[], |root, _| {
        swap(root, "cases.json", r#""status": "current""#, null);
    });
    let problem = problem.unwrap_err();
    let wanted = "effective_from: your reader doesn't state it";
    assert!(problem.contains(wanted), "{problem}");
}

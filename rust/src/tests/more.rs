//! Days, references and texts outside the articles: `checkablelaw.source-index/0.4-trial`.

use super::*;
use crate::OtherText;

const ANNEX: &str = "<annex>Seals sleep here.</annex>";
const DAYS: &str = r#"{"effective_from": "2024-01-01", "retroactive_amendments": []}"#;

fn members(json: &str) -> Vec<(String, Value)> {
    let value = Value::parse(json.as_bytes()).unwrap();
    value.object().unwrap().to_vec()
}

/// Gives every article and paragraph `more`, and lists the annex when `annex` is true.
fn stating(law: &str, more: &str, annex: bool) -> Change {
    let place = law.find(ANNEX).map(|at| (at, at + ANNEX.len()));
    let more = members(more);
    Box::new(move |reading| {
        for unit in &mut reading.units {
            unit.more = more.clone();
        }
        let (start, end) = place.unwrap_or_default();
        let text = OtherText {
            kind: Some("annex".into()),
            path: "/Annex".into(),
            start,
            end,
            status: Status::Unknown,
            more: members(DAYS),
        };
        reading.texts = Some(Vec::from_iter(annex.then_some(text)));
    })
}

fn build(add: &str, more: &str, annex: bool) -> Built {
    let tide = Tide::with(add);
    let change = stating(&tide.law, more, annex);
    tide.build_with(Some(change))
}

/// `[start, end)` lies in the first article.
fn change(start: usize, end: usize) -> String {
    format!(
        r#"{{"back_to": "2024-01-01", "dates": [{{"date": "2024-01-01", "scope": null, "start": {start}, "end": {end}}}], "notices": [], "editorial": [], "paragraphs": [{{"number": "2", "start": {start}, "end": {end}}}], "start": {start}, "end": {end}}}"#
    )
}

#[test]
fn what_a_reader_states_is_in_the_index_as_it_was_stated() {
    let stated = format!(
        r#"{{"effective_from": null, "retroactive_amendments": [{}], "headings": [{{"kind": "part", "label": null, "number": "1", "title": "Tides"}}], "references": [{{"work": "OTHER", "jci": "jci1.3:c:OTHER&artikel=2"}}]}}"#,
        change(60, 70)
    );
    let built = build(ANNEX, &stated, true);
    let index = built.index.expect(&built.problem);
    let is = |key: &str| index.get(key).unwrap().line();
    assert_eq!(is("format"), r#""checkablelaw.source-index/0.4-trial""#);
    let units = index.get("units").unwrap().array().unwrap();
    assert_eq!(units.len(), 4);
    for unit in units {
        for (name, value) in members(&stated) {
            assert_eq!(unit.get(&name), Some(&value), "{name}");
        }
    }
    let texts = index.get("texts").unwrap().array().unwrap();
    let names: Vec<_> = texts[0]
        .object()
        .unwrap()
        .iter()
        .map(|own| &*own.0)
        .collect();
    let known = [
        "path",
        "start",
        "end",
        "status",
        "kind",
        "effective_from",
        "retroactive_amendments",
        "repealed",
    ];
    assert_eq!((texts.len(), names), (1, known.to_vec()));
    assert_eq!((&*is("complete"), &*is("absent")), ("false", "[]"));
}

/// The annex holds words, and the second reading doesn't pass over it.
#[test]
fn the_list_of_texts_is_complete_only_without_other_words() {
    for (add, annex, whole) in [
        ("", false, true),
        (ANNEX, true, true),
        (ANNEX, false, false),
        (
            "<annex>More.</annex><annex>Seals sleep here.</annex>",
            true,
            false,
        ),
    ] {
        let built = build(add, DAYS, annex);
        let index = built.index.expect(&built.problem);
        let stated = index.get("texts_complete").and_then(Value::bool);
        assert_eq!(stated, Some(whole), "{add} {annex}");
    }
}

#[test]
fn a_reader_that_states_nothing_more_keeps_the_older_index() {
    let index = Tide::with(ANNEX).build().index.unwrap();
    let is = |key: &str| index.get(key).unwrap().line();
    assert_eq!(is("format"), r#""checkablelaw.source-index/0.3-trial""#);
    assert_eq!((&*is("texts"), &*is("texts_complete")), ("[]", "false"));
}

#[test]
fn a_field_that_would_mislead_or_that_the_engine_refuses_stops_the_build() {
    let with = |amendment: &str| {
        format!(r#"{{"effective_from": "2024-01-01", "retroactive_amendments": [{amendment}]}}"#)
    };
    let good = change(60, 70);
    assert_eq!(build("", &with(&good), false).problem, "");
    let and = |more: &str| DAYS.replace('}', &format!(", {more}}}"));
    for (more, says) in [
        ("{}".into(), "effective_from is missing"),
        (
            r#"{"effective_from": null}"#.into(),
            "retroactive_amendments is missing",
        ),
        (DAYS.replace("01-01", "02-30"), "effective_from can't be"),
        (
            DAYS.replace("2024-01-01", "soon"),
            "effective_from can't be",
        ),
        (
            DAYS.replace("[]", "null"),
            "retroactive_amendments can't be",
        ),
        (with("{}"), "retroactive_amendments can't be"),
        (
            with(&good.replace(r#""back_to""#, r#""since""#)),
            "retroactive_amendments can't be",
        ),
        (
            with(&good.replace(r#""end": 70}], "notices"#, r#""end": 71}], "notices"#)),
            "retroactive_amendments can't be",
        ),
        (with(&change(60, 99_999)), "retroactive_amendments can't be"),
        (and(r#""stam_id": "1""#), "'stam_id' isn't a field here"),
        (
            and(r#""references": [{"work": "OTHER", "target": "2"}]"#),
            "references can't be",
        ),
        (
            and(r#""headings": [{"kind": "part"}]"#),
            "headings can't be",
        ),
    ] {
        let built = build("", &more, false);
        assert!(built.index.is_none(), "{more}");
        assert!(built.problem.contains(says), "{more}: {}", built.problem);
    }
}

#[test]
fn one_unit_without_its_days_stops_the_build() {
    let tide = Tide::with("");
    let all = stating(&tide.law, DAYS, false);
    let change: Change = Box::new(|reading| {
        all(reading);
        reading.units[3].more.clear();
        reading.texts = None;
    });
    let problem = tide.build_with(Some(change)).problem;
    assert!(problem.contains("effective_from is missing"), "{problem}");
}

#[test]
fn a_text_is_one_whole_element_outside_every_article() {
    let law = Tide::with(ANNEX).law;
    let annex = law.find(ANNEX).unwrap();
    let article = law.find("<article").unwrap();
    let past = article + law[article..].find("</article>").unwrap() + "</article>".len();
    for (start, end, path, code) in [
        (
            annex,
            annex + ANNEX.len() - 1,
            "/Annex",
            "text_is_not_whole",
        ),
        (article, past, "/Annex", "text_overlaps_an_article"),
        (annex, annex + ANNEX.len(), "/1", "path_used_twice"),
    ] {
        let all = stating(&law, DAYS, true);
        let own: Change = Box::new(move |reading| {
            all(reading);
            let path = match path {
                "/1" => reading.units[0].path.clone(),
                path => path.into(),
            };
            let text = &mut reading.texts.as_mut().unwrap()[0];
            (text.start, text.end, text.path) = (start, end, path);
        });
        let built = Tide::with(ANNEX).build_with(Some(own));
        assert!(built.index.is_none(), "{code}");
        assert!(built.problem.starts_with(code), "{code}: {}", built.problem);
    }
}

#[test]
fn a_program_states_the_same_and_no_other_field_passes() {
    let unit = r#"{"article": "2", "paragraph": null, "path": "/2", "parents": [], "start": 1, "end": 9, "status": "current""#;
    let text = r#"{"path": "/Annex", "start": 10, "end": 19, "status": "unknown", "kind": "annex""#;
    let days = &DAYS[1..DAYS.len() - 1];
    let whole = format!(
        r#"{{"work": null, "edition": null, "units": [{unit}, {days}, "references": []}}], "texts": [{text}, {days}}}]}}"#
    );
    let read = |json: &str| crate::answer::edition(&Value::parse(json.as_bytes()).unwrap());
    let reading = read(&whole).unwrap();
    assert_eq!(crate::answer::edition_json(&reading).line(), whole);
    for (old, new, says) in [
        (
            r#""references": []"#,
            r#""target": []"#,
            "a unit that can't be used: number 1: 'target' isn't",
        ),
        (r#""path": "/2", "#, "", "number 1: 'path' is missing"),
        (
            r#""kind": "annex""#,
            r#""stam_id": "1""#,
            "a text that can't be used: number 1: 'stam_id' isn't",
        ),
        (
            r#""kind": "annex""#,
            r#""headings": []"#,
            "'headings' isn't a field here",
        ),
        (
            r#""kind": "annex""#,
            r#""kind": null"#,
            "a value of another kind",
        ),
        (
            r#""texts": ["#,
            r#""loose": ["#,
            "an edition: 'loose' isn't a field here",
        ),
    ] {
        assert!(whole.contains(old), "{old}");
        let problem = read(&whole.replace(old, new)).unwrap_err();
        assert!(problem.contains(says), "{new}: {problem}");
    }
}

#[test]
fn a_case_can_state_the_days() {
    let said = |day: &str| {
        one_day(&[], |root, readers| {
            let status = r#""status": "current""#;
            let more = format!(r#"{status}, "effective_from": "{day}""#);
            swap(root, "cases.json", status, &more);
            reread(readers, |reading| {
                for unit in &mut reading.units {
                    unit.more = members(DAYS);
                }
            });
        })
    };
    let built = said("2024-01-01").unwrap();
    let line =
        "only your reader states this\tTIDE A\t2 with a first day, 0 without one, 0 unknown;";
    assert!(built.contains(line), "{built}");
    let problem = said("2023-01-01").unwrap_err();
    let wanted = "effective_from: '2024-01-01', not '2023-01-01'";
    assert!(problem.contains(wanted), "{problem}");
}

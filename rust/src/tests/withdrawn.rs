//! Only the publisher's own mark in its list shows that it took an edition back.

use super::*;

/// The list was made on 2025-01-01. Without a withdrawal, A and B can't both be shown then.
fn law() -> Dated {
    Dated {
        list: vec![
            ("A", "2024-01-01", Some("2024-12-31")),
            ("B", "2024-07-01", Some("2024-12-31")),
        ],
        editions: vec![("A", SINCE), ("B", r#"{"from": "2024-07-01"}"#)],
        coverage: ("2024-01-01", "2024-12-31"),
        open_end: "",
        cases: vec![("2024-01-01", None, "A")],
    }
}

const HELD: &str = r#""held": true,
                "file": {"path": "inputs/B.xml", "publisher_sha512": null}"#;
const UNSEEN: &str =
    r#""held": false, "withdrawn": {"how": "deleted_unseen", "last_seen_generated_at": null}"#;
const SEEN: &str = r#""held": false, "withdrawn": {"how": "item_deleted", "last_seen_generated_at": "2024-10-01T09:00:00+02:00"}"#;

#[test]
fn a_claim_needs_the_publishers_mark_and_the_mark_needs_the_claim() {
    let not = "withdrawal_not_in_publisher_list\tTIDE B\t";
    let left_out = "withdrawn_in_publisher_list\tTIDE B\t";
    let good = "withdrawn edition\tTIDE B\t";
    for (claim, mark, expected) in [
        (UNSEEN, "gone='yes'", good),
        (SEEN, "gone='yes'", good),
        (UNSEEN, "gone='no'", not),
        (SEEN, "gone='no'", not),
        (UNSEEN, "", not),
        (SEEN, "", not),
        (r#""held": false"#, "gone='yes'", left_out),
        (HELD, "gone='yes'", left_out),
        (
            SEEN,
            "gone='perhaps'",
            "publisher_list_unreadable\tinputs/list.xml\tunsupported_status at byte",
        ),
        (
            &SEEN.replace("item_deleted", "removed_from_manifest"),
            "gone='yes'",
            "facts.json, TIDE: 'how' in 'withdrawn' of B",
        ),
        (
            &SEEN.replace("item_deleted", "deleted_unseen"),
            "gone='yes'",
            "facts.json, TIDE: 'how' in 'withdrawn' of B",
        ),
        (
            &UNSEEN.replace("deleted_unseen", "item_deleted"),
            "gone='yes'",
            "facts.json, TIDE: 'how' in 'withdrawn' of B",
        ),
    ] {
        let swaps = [(HELD, claim)];
        let swaps = if claim == HELD { &swaps[..0] } else { &swaps };
        let built = law().build_marked(swaps, "B", mark);
        let (Ok(says) | Err(says)) = &built;
        assert_eq!(built.is_ok(), expected == good, "{claim} {mark}: {says}");
        assert!(says.contains(expected), "{claim} {mark}: {says}");
    }
}

/// A list that says yes about everything isn't a mark on one edition.
#[test]
fn a_word_that_the_other_editions_have_too_withdraws_those_as_well() {
    let root = law().write("");
    swap(&root, "facts.json", HELD, SEEN);
    let conf = CONF.replace("@gone", "@until");
    let conf = conf.replace("withdrawn.yes = yes", "withdrawn.yes = 2024-12-31");
    fs::write(root.join("reader.conf"), conf).unwrap();
    let said = command(&root, &["check-inputs".into()], |_| {});
    fs::remove_dir_all(&root).unwrap();
    let Err(Failure::Source(problem)) = said else {
        panic!("built");
    };
    assert!(
        problem.contains("withdrawn_in_publisher_list\tTIDE A\t"),
        "{problem}"
    );
}

/// A register in another language, with its own words in an element of their own.
#[test]
fn the_words_and_their_place_are_the_publishers() {
    let conf = "list.row = redaktsioon in aktid
        list.work = @akt
        list.edition = @nr
        list.from = @alates
        list.withdrawn = seisund
        list.withdrawn.yes = tühistatud | ekslikult avaldatud
        list.withdrawn.no = avaldatud
        list.other = seisund in redaktsioon";
    let read = |state: &str| {
        let list = Settings::new(conf).unwrap().list.unwrap();
        let text = format!(
            "<aktid akt='LOODE'><redaktsioon nr='1' alates='2024-01-01'>{state}</redaktsioon></aktid>"
        );
        list.read(text.as_bytes()).map(|rows| rows[0].withdrawn)
    };
    assert_eq!(read("<seisund>tühistatud</seisund>"), Ok(Some(true)));
    assert_eq!(
        read("<seisund>ekslikult avaldatud</seisund>"),
        Ok(Some(true))
    );
    assert_eq!(read("<seisund>avaldatud</seisund>"), Ok(Some(false)));
    assert_eq!(read(""), Ok(None));
    for state in ["<seisund>kehtetu</seisund>", "<seisund/>"] {
        let reason = read(state).unwrap_err().reason;
        assert_eq!(reason, "unsupported_status", "{state}");
    }
    for (from, to) in [
        ("list.withdrawn.yes = tühistatud | ekslikult avaldatud", ""),
        ("list.withdrawn.no = avaldatud", ""),
        (
            "list.withdrawn.no = avaldatud",
            "list.withdrawn.no = tühistatud",
        ),
        ("list.withdrawn = seisund", ""),
    ] {
        assert!(conf.contains(from));
        let wrong = conf.replacen(from, to, 1);
        assert!(Settings::new(&wrong).is_err(), "{from}");
    }
}

#[test]
fn a_program_states_the_mark_as_true_false_or_null() {
    let list = |more: &str| {
        let row = format!(
            r#"{{"rows": [{{"work": "W", "edition": "E", "in_force": {{"from": "2024-01-01"}}, "file": null, "sha512": null{more}}}]}}"#
        );
        let answer = crate::answer::list(&Value::parse(row.as_bytes()).unwrap());
        answer.map(|rows| rows.unwrap()[0].withdrawn)
    };
    assert_eq!(list(r#", "withdrawn": true"#), Ok(Some(true)));
    assert_eq!(list(r#", "withdrawn": false"#), Ok(Some(false)));
    assert_eq!(list(r#", "withdrawn": null"#), Ok(None));
    assert_eq!(
        list(r#", "withdrawn": true, "address": null"#),
        Ok(Some(true))
    );
    assert_eq!(list(""), Ok(None));
    for wrong in [
        r#", "withdrawn": "yes""#,
        r#", "withdrawn": 1"#,
        r#", "deleted": true"#,
        r#", "withdrawn": true, "withdrawn": false"#,
    ] {
        let parsed = std::panic::catch_unwind(|| list(wrong));
        assert!(!matches!(parsed, Ok(Ok(_))), "{wrong}");
    }
}

/// One edition with a row for each of its files is only withdrawn when every row says so.
#[test]
fn one_marked_file_doesnt_withdraw_the_edition() {
    for (second, builds) in [(Some(true), true), (Some(false), false), (None, false)] {
        let root = law().write("");
        swap(&root, "facts.json", HELD, SEEN);
        let said = command(&root, &["check-inputs".into()], |readers| {
            relist(readers, move |rows| {
                rows[1].withdrawn = Some(true);
                let other = Listed {
                    file: Some("B.pdf".into()),
                    withdrawn: second,
                    ..rows[1].clone()
                };
                rows.push(other);
            })
        });
        fs::remove_dir_all(&root).unwrap();
        match said {
            Ok(_) => assert!(builds, "{second:?}"),
            Err(Failure::Source(problem) | Failure::Usage(problem)) => {
                assert!(!builds, "{second:?}: {problem}");
                let code = "withdrawal_not_in_publisher_list\tTIDE B\t";
                assert!(problem.contains(code), "{second:?}: {problem}");
            }
        }
    }
}

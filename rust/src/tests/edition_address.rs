//! An address worked out from the edition's own number in the publisher's list.

use super::*;

const NUMBERED: &str = "https://tides.example.invalid/act/{edition}/xml";
const FILLED: &str = "https://tides.example.invalid/act/A/xml";

fn numbered(root: &Path, pattern: &str, url: &str) {
    derived(root, pattern);
    swap(root, "inputs/RETRIEVAL.tsv", DERIVED, url);
}

fn row(work: &str, edition: &str, file: &str) -> Listed {
    Listed {
        work: work.into(),
        edition: edition.into(),
        from: "2018-07-01".into(),
        until: None,
        file: Some(file.into()),
        address: None,
        sha512: None,
        withdrawn: None,
    }
}

fn refused(code: &str, change: impl Fn(&Path, &mut Readers)) {
    let problem = seen(change).map(|edition| edition.line()).unwrap_err();
    assert!(problem.starts_with(code), "{code}: {problem}");
}

#[test]
fn the_edition_in_an_address_comes_from_the_publishers_row() {
    for (pattern, url) in [
        (NUMBERED, FILLED),
        (
            "https://tides.example.invalid/{identifier}/{edition}",
            "https://tides.example.invalid/TIDE/A",
        ),
        (
            "https://tides.example.invalid/{date}/{edition}",
            "https://tides.example.invalid/2018-07-01/A",
        ),
    ] {
        let edition = seen(|root, _| numbered(root, pattern, url)).unwrap();
        let one = &edition.get("observations").unwrap().array().unwrap()[0];
        assert_eq!(one.get("catalogue_item"), None);
        let wanted = format!(
            r#"{{"address": "{url}", "pattern": "{pattern}", "identifier": "TIDE", "date": "2018-07-01", "edition": "A", "listed_in": "inputs/list.xml"}}"#
        );
        assert_eq!(one.get("derived_address").unwrap().line(), wanted);
    }
}

#[test]
fn an_edition_the_list_lacks_or_gives_to_another_law_gets_no_address() {
    type Wrong = fn(&mut Vec<Listed>);
    let wrong: [Wrong; 4] = [
        |rows| rows.clear(),
        |rows| rows[0].edition = "B".into(),
        |rows| rows[0].edition = String::new(),
        |rows| rows[0].work = "OTHER".into(),
    ];
    for change in wrong {
        refused("edition_not_in_publisher_list", |root, readers| {
            numbered(root, NUMBERED, FILLED);
            relist(readers, change);
        });
    }
    for url in [
        "https://tides.example.invalid/act/B/xml",
        "http://tides.example.invalid/act/A/xml",
        "https://tides.example.invalid/act/A/xml?v=2",
    ] {
        refused("derived_address_differs", |root, _| {
            numbered(root, NUMBERED, url)
        });
    }
}

#[test]
fn an_edition_number_the_list_does_not_hold_gets_no_address() {
    refused("derived_edition_not_in_list", |root, readers| {
        numbered(root, NUMBERED, FILLED);
        restate(root, "label='A'", "label='AA'");
        restate(root, "file='A.xml'", "file='AA.xml'");
        relist(readers, |rows| {
            rows[0].edition = "A".into();
            rows[0].file = Some("A.xml".into());
        });
    });
}

#[test]
fn an_edition_in_more_than_one_row_gets_no_address() {
    let code = "derived_edition_ambiguous";
    let with = |pattern: &'static str, url: &'static str, more: fn() -> Listed| {
        move |root: &Path, readers: &mut Readers| {
            numbered(root, pattern, url);
            relist(readers, move |rows| rows.push(more()));
        }
    };
    refused(
        code,
        with(NUMBERED, FILLED, || row("OTHER", "A", "other.xml")),
    );
    refused(code, with(NUMBERED, FILLED, || row("TIDE", "A", "A.pdf")));

    // An address that names the law can't be the other law's.
    let both = "https://tides.example.invalid/{identifier}/{edition}";
    let url = "https://tides.example.invalid/TIDE/A";
    let built = seen(with(both, url, || row("OTHER", "A", "other.xml")));
    assert!(built.is_ok(), "{built:?}");
    refused(code, with(both, url, || row("TIDE", "A", "A.pdf")));
    // And one with a day in it doesn't depend on this at all.
    let built = seen(with(PATTERN, DERIVED, || row("OTHER", "A", "other.xml")));
    assert!(built.is_ok(), "{built:?}");
}

#[test]
fn an_edition_in_the_list_of_another_law_gets_no_address() {
    let second = |label: &'static str| {
        move |root: &Path, _: &mut Readers| {
            numbered(root, NUMBERED, FILLED);
            let list = format!(
                "<editions work='REEF'><edition label='{label}' from='2018-07-01' until='2018-07-01'/></editions>"
            );
            fs::write(root.join("inputs/reef.xml"), &list).unwrap();
            let record = root.join("inputs/RETRIEVAL.tsv");
            let rows = fs::read_to_string(&record).unwrap()
                + &format!(
                    "inputs/reef.xml\t{}\t{}\thttps://tides.example.invalid/reef.xml\t2026-01-02T10:00:00Z\n",
                    list.len(),
                    sha256(list.as_bytes())
                );
            fs::write(&record, rows).unwrap();
            let reef = format!(
                r#""works": [{{"work": "REEF", "publisher_manifest": {{"path": "inputs/reef.xml", "generated_at": "2025-01-01T12:00:00+00:00"}},
                "coverage": {{"from": "2018-07-01", "until": "2018-07-01"}}, "editions": [{{"edition": "{label}",
                "in_force": {{"from": "2018-07-01", "until": "2018-07-01"}}, "shown": null, "registered_at": null, "held": false}}]}}, "#
            );
            swap(root, "facts.json", r#""works": ["#, &reef);
        }
    };
    refused("derived_edition_ambiguous", second("A"));
    let built = one_day(&[], |root, readers| {
        unknown_shown(root);
        second("B")(root, readers);
    });
    assert!(built.is_ok(), "{built:?}");
}

#[test]
fn an_observation_by_hand_has_to_name_the_edition_too() {
    let own = |edition: &str| {
        seen(|root, _| {
            numbered(root, NUMBERED, FILLED);
            let sha = sha256(&fs::read(root.join("inputs/A.xml")).unwrap());
            let one = format!(
                r#""observations": [{{"observed_at": "2025-01-01T00:00:00+00:00", "origin": "publisher", "url": "{FILLED}",
                "derived_address": {{"address": "{FILLED}", "pattern": "{NUMBERED}", "identifier": "TIDE", "date": "2018-07-01", {edition}"listed_in": "inputs/list.xml"}},
                "verified": false, "file": {{"path": "inputs/A.xml", "sha256": "{sha}"}}, "reading": "indexed"}}], "held""#
            );
            swap(root, "facts.json", r#""held""#, &one);
        })
    };
    let built = own(r#""edition": "A", "#);
    assert!(built.is_ok(), "{built:?}");
    for wrong in ["", r#""edition": "B", "#] {
        let problem = own(wrong).map(|edition| edition.line()).unwrap_err();
        assert!(
            problem.starts_with("observation_with_another_address"),
            "{problem}"
        );
    }
}

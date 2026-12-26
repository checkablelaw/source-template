//! What a file marks as in force, and what the package says about it.

use super::*;

/// The configuration without what it says about marks, in the first reading, the second or both.
fn without_marks(tables: &[&str]) -> String {
    let mut table = "";
    let lines = CONF.lines().filter(|line| {
        if line.starts_with('[') {
            table = line;
        }
        !(line.starts_with("status = ") && tables.contains(&table))
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// Every article and paragraph in the package with its status, or why there's no package.
fn statuses(tide: Tide) -> Result<Vec<String>, String> {
    let built = tide.build();
    let index = built.index.ok_or(built.problem)?;
    let units = index.get("units").unwrap().array().unwrap();
    let said = units.iter().map(|unit| {
        let text = |key| unit.get(key).unwrap().text();
        let status = text("status").unwrap();
        let repealed = match status {
            "current" | "not_yet_in_force" => Value::Bool(false),
            "repealed" => Value::Bool(true),
            "unknown" => Value::Null,
            other => panic!("{other}"),
        };
        assert_eq!(unit.get("repealed"), Some(&repealed), "{status}");
        let paragraph = text("paragraph").map(|own| format!("({own})"));
        let article = text("article").unwrap();
        format!("{article}{} {status}", paragraph.unwrap_or_default())
    });
    Ok(said.collect())
}

fn in_sections(add: &str) -> Tide {
    let tide = Tide::with(add);
    let conf = tide.conf.replace(
        r#""article", in = ["act"]"#,
        r#""article", in = ["act", "section"]"#,
    );
    let conf = conf.replace(
        "other = [",
        r#"other = [{ element = "section", in = ["act", "section"] }, { element = "i", in = ["para"] },"#,
    );
    Tide { conf, ..tide }
}

#[test]
fn a_status_is_what_the_file_marks_and_never_more() {
    for (add, expected) in [
        // Out of force holds for everything inside, whatever that says itself.
        (
            "<section status='gone'><article number='3' status='valid'><para number='1'>A.</para></article></section>",
            ["3 repealed", "3(1) repealed"],
        ),
        (
            "<section status='planned'><section><article number='3' status='valid'><para number='1' status='valid'>A.</para></article></section></section>",
            ["3 not_yet_in_force", "3(1) not_yet_in_force"],
        ),
        (
            "<section status='gone'><section status='planned'><article number='3'><para number='1'>A.</para></article></section></section>",
            ["3 repealed", "3(1) repealed"],
        ),
        (
            "<section status='planned'><article number='3' status='gone'><para number='1'>A.</para></article></section>",
            ["3 repealed", "3(1) repealed"],
        ),
        // In force is only what the article itself says.
        (
            "<section status='valid'><article number='3'><para number='1'>A.</para></article></section>",
            ["3 unknown", "3(1) unknown"],
        ),
        (
            "<article number='3'><para number='1' status='valid'>A.</para></article>",
            ["3 unknown", "3(1) unknown"],
        ),
        (
            "<section><article number='3' status='valid'><para number='1'>A.</para></article></section>",
            ["3 current", "3(1) current"],
        ),
        // A paragraph can be out of force in an article that isn't.
        (
            "<article number='3' status='valid'><para number='1' status='gone'>A.</para></article>",
            ["3 current", "3(1) repealed"],
        ),
        (
            "<article number='3' status='valid'><para number='1' status='planned'>A.</para></article>",
            ["3 current", "3(1) not_yet_in_force"],
        ),
        (
            "<article number='3' status='planned'><para number='1' status='gone'>A.</para></article>",
            ["3 not_yet_in_force", "3(1) repealed"],
        ),
        // Not the article's mark, although it looks like one.
        (
            "<article number='3' note=\"a status='valid'\"><para number='1'>A <i status='asleep'>b</i>.</para></article>",
            ["3 unknown", "3(1) unknown"],
        ),
    ] {
        let first = ["1 current", "1(1) current", "1(2) current", "2 repealed"];
        let found = statuses(in_sections(add)).unwrap_or_else(|problem| vec![problem]);
        assert_eq!(found, [&first[..], &expected].concat(), "{add}");
    }
    let conf = without_marks(&["[reader.edition]", "[reader.second]"]);
    let open = statuses(Tide {
        conf,
        ..Tide::default()
    });
    assert_eq!(
        open.unwrap(),
        ["1 unknown", "1(1) unknown", "1(2) unknown", "2 unknown"]
    );
}

#[test]
fn a_mark_that_reader_conf_does_not_know_is_never_guessed() {
    for add in [
        "<article number='3' status='asleep'><para number='1'>A.</para></article>",
        "<article number='3' status=''><para number='1'>A.</para></article>",
        "<article number='3' status='Valid'><para number='1'>A.</para></article>",
        "<article number='3' status='valid '><para number='1'>A.</para></article>",
        "<article number='3' status='valid'><para number='1' status='asleep'>A.</para></article>",
        "<section status='asleep'><article number='3' status='gone'><para number='1'>A.</para></article></section>",
    ] {
        let built = in_sections(add).build();
        assert_eq!(built.outcome, "unsupported_format", "{add}");
        assert!(built.index.is_none(), "{add}");

        // A first reading that takes any mark for valid is stopped by the second.
        let tide = in_sections(add);
        let conf = tide.conf.replacen("@status", "@other", 1);
        let problem = Tide { conf, ..tide }.build().problem;
        let stopped = "the second reading stopped: a status [reader.second] doesn't have";
        assert!(problem.starts_with(stopped), "{add}: {problem}");
    }
}

#[test]
fn a_status_counts_only_when_both_readings_give_it() {
    let differs = |tide: Tide, change: Option<Change>| {
        let built = tide.build_with(change);
        let code = "status_differs_from_second_reading";
        assert!(built.problem.contains(code), "{}", built.problem);
        assert!(built.index.is_none());
        built.problem
    };
    for left_out in ["[reader.edition]", "[reader.second]"] {
        let conf = without_marks(&[left_out]);
        differs(
            Tide {
                conf,
                ..Tide::default()
            },
            None,
        );
    }
    for (at, status, said) in [
        (0, Status::Unknown, "/Article1: unknown, and current"),
        (
            1,
            Status::NotYetInForce,
            "/Para1: not_yet_in_force, and current",
        ),
        (3, Status::Current, "/Article2: current, and repealed"),
    ] {
        let change: Change = Box::new(move |reading| reading.units[at].status = status);
        let problem = differs(Tide::default(), Some(change));
        assert!(problem.contains(said), "{problem}");
    }
}

#[test]
fn an_article_inside_another_never_borrows_its_mark() {
    let second = settings(CONF).unwrap().second.unwrap();
    let law =
        b"<act><article number='1' status='valid'><article number='2'>A.</article></article></act>";
    let parts = second.parts(law).unwrap();
    let said = |number: &str| {
        let part = parts
            .iter()
            .find(|part| part.article.as_deref() == Some(number));
        part.unwrap().status
    };
    assert_eq!((said("1"), said("2")), (Status::Current, Status::Unknown));
}

#[test]
fn a_program_gives_one_of_four_words_and_no_older_field() {
    let edition = |status: &str| {
        let text = format!(
            r#"{{"work": null, "edition": null, "units": [{{"article": "1", "paragraph": null, "path": "/1",
            "parents": [], "start": 0, "end": 1{status}}}]}}"#
        );
        crate::answer::edition(&Value::parse(text.as_bytes()).unwrap())
    };
    let parts = |status: &str| {
        let text = format!(
            r#"{{"parts": [{{"start": 0, "end": 1, "article": "1", "paragraph": null, "no_law": false{status}}}]}}"#
        );
        crate::answer::parts(&Value::parse(text.as_bytes()).unwrap())
    };
    for word in ["current", "not_yet_in_force", "repealed", "unknown"] {
        let status = format!(r#", "status": "{word}""#);
        let reading = edition(&status).unwrap().unwrap();
        assert_eq!(reading.units[0].status.name(), word);
        assert_eq!(parts(&status).unwrap().unwrap()[0].status.name(), word);
    }
    for wrong in [
        "",
        r#", "status": null"#,
        r#", "status": true"#,
        r#", "status": "in_force""#,
        r#", "repealed": false"#,
        r#", "status": "current", "repealed": true"#,
    ] {
        assert!(edition(wrong).is_err(), "{wrong}");
        assert!(parts(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn the_bwb_has_no_unknown_status() {
    let bwb = |add: &str| Tide {
        register: "BWB",
        ..Tide::with(add)
    };
    assert_eq!(bwb("").build().problem, "");
    let refused = |tide: Tide, change: Option<Change>, count: &str, says: &str, names: &str| {
        let built = tide.build_with(change);
        assert!(built.index.is_none());
        let start = format!("status_unknown_in_bwb\tinputs/A.xml\t{count}\t");
        let own = built.problem.lines().find(|line| line.starts_with(&start));
        let own = own.unwrap_or_else(|| panic!("{}", built.problem));
        assert!(own.contains(says), "{own}");
        assert!(own.ends_with(&format!("\t{names}")), "{own}");
    };
    let unmarked = "<article number='3'><para number='1'>A.</para></article>";
    let not_described = "[reader] doesn't describe the publisher's marks";
    let not_marked = "the file has no '@status' on the article itself";
    let all = "all articles and paragraphs";
    refused(bwb(unmarked), None, "2 of 6", not_marked, "3, 3(1)");

    let conf = without_marks(&["[reader.edition]", "[reader.second]"]);
    let tide = Tide { conf, ..bwb("") };
    refused(tide, None, "4 of 4", not_described, all);

    let conf = CONF.replace("@status", "@statuss");
    let misspelt = "the file has no '@statuss' on the article itself";
    let tide = Tide { conf, ..bwb("") };
    refused(tide, None, "4 of 4", misspelt, all);

    // What [reader] describes says nothing about a reader that replaces it.
    let change: Change = Box::new(|reading| reading.units[0].status = Status::Unknown);
    let own = "your own reader returns 'unknown'";
    refused(bwb(""), Some(change), "1 of 4", own, "1");
}

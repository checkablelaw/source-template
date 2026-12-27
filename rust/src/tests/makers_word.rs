//! What only the maker states, and what the core still has to notice.

use super::*;

const DAY: &str = "2018-07-01";
const NEXT: &str = "2018-07-02";

fn law(open_end: &'static str) -> Dated {
    Dated {
        list: vec![("A", DAY, None)],
        editions: vec![("A", SINCE)],
        coverage: (
            DAY,
            if open_end.is_empty() {
                DAY
            } else {
                "2020-01-01"
            },
        ),
        open_end,
        cases: vec![(DAY, None, "A")],
    }
}

/// `B` begins the day after `A`, and only `A` has a case that expects a text.
fn two() -> Dated {
    Dated {
        list: vec![("A", DAY, Some(DAY)), ("B", NEXT, None)],
        editions: vec![("A", SINCE), ("B", SINCE)],
        coverage: (DAY, NEXT),
        ..law("")
    }
}

/// Runs `ask` on this law, after `change` to its folder and to its reader.
fn said(
    law: &Dated,
    ask: &str,
    change: impl Fn(&Path),
    readers: impl FnOnce(&mut Readers),
) -> Result<String, String> {
    let root = law.write("");
    change(&root);
    let mut words = vec![ask.to_string()];
    if ask == "build-package" {
        words.push(root.join("package").to_str().unwrap().into());
    }
    let said = command(&root, &words, readers).map_err(|failure| match failure {
        Failure::Usage(problem) | Failure::Source(problem) => problem,
    });
    fs::remove_dir_all(&root).unwrap();
    said
}

fn line<'a>(said: &'a str, start: &str) -> &'a str {
    said.lines()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no {start:?} in {said}"))
}

fn replace(root: &Path, path: &str, new: &str) {
    let old = fs::read(root.join(path)).unwrap();
    fs::write(root.join(path), new).unwrap();
    let (old, new) = (fact(&old), fact(new.as_bytes()));
    swap(root, "inputs/retrieval.toml", &old, &new);
}

fn expect_unsupported(root: &Path) {
    let case = format!(
        r#"cases = [{{title = "unread", work = "TIDE", article = "1", as_of = "{DAY}", outcome = "unsupported_format", edition = "A"}}]"#
    );
    fs::write(root.join("tests/cases.toml"), case).unwrap();
}

/// The core can't know who wrote the list, so it says whose word that is, also about a digest in it.
#[test]
fn only_the_maker_says_that_the_list_is_the_publishers() {
    let digest = |root: &Path| {
        let own = sha512(&fs::read(root.join("inputs/A.xml")).unwrap());
        let list = fs::read_to_string(root.join("inputs/list.xml")).unwrap();
        let with = list.replace("file='A.xml'", &format!("file='A.xml' sha512='{own}'"));
        replace(root, "inputs/list.xml", &with);
        let file = "file = \"@file\"";
        swap(
            root,
            "Source.toml",
            file,
            &format!("{file}\nsha512 = \"@sha512\""),
        );
        let path = "path = \"inputs/A.xml\"";
        let stated = format!("{path}, publisher_sha512 = \"{own}\"");
        swap(root, "Source.toml", path, &stated);
    };
    for ask in ["check-inputs", "build-package"] {
        for change in [&digest as &dyn Fn(&Path), &|_: &Path| {}] {
            let said = said(&law(""), ask, change, |_| {}).unwrap();
            let own = line(&said, "no check of its own\t");
            let says = "only Source.toml says that the list is the publisher's and complete";
            assert!(own.contains(says), "{own}");
            assert!(!said.contains("publisher digest"), "{said}");
        }
    }
}

/// With `open_end`, a list that lacks a later edition gives the older text for its days.
#[test]
fn a_statement_about_open_ends_is_the_makers() {
    for statement in [
        "Our assumption, not the publisher's.",
        "The register states the end of every edition that has ended.",
    ] {
        let own = format!(
            r#"open_end = {{statement = "{statement}", source = "PROVENANCE.md", checked_on = "2024-12-31"}},"#
        );
        let said = said(&law(own.leak()), "check-inputs", |_| {}, |_| {}).unwrap();
        let days = line(&said, "days rest on ");
        let start =
            format!("days rest on your statement\tTIDE A\tin force after {DAY}: {statement}");
        assert!(days.starts_with(&start), "{days}");
        line(
            &said,
            "no check of its own\tonly Source.toml says that the list is the publisher's and complete",
        );
    }
}

/// The reader returns this day and status for the article, and these for its paragraph, in every edition.
type Stated = (&'static str, Status);
fn dated(
    law: &Dated,
    [article, paragraph]: [Stated; 2],
    change: impl Fn(&mut Reading) + 'static,
) -> Result<String, String> {
    let read = move |reading: &mut Reading| {
        for unit in &mut reading.units {
            let (day, status) = unit.paragraph.as_ref().map_or(article, |_| paragraph);
            unit.status = status;
            unit.more = days(day, "[]");
        }
        reading.texts = Some(Vec::new());
        change(reading);
    };
    said(
        law,
        "check-inputs",
        |_| {},
        move |readers| {
            reread(readers, read);
            reparts(readers, move |parts| {
                for part in parts.iter_mut().filter(|part| part.article.is_some()) {
                    part.status = part.paragraph.as_ref().map_or(article, |_| paragraph).1;
                }
            });
        },
    )
}

fn days(day: &str, amendments: &str) -> Vec<(String, Value)> {
    let amendments = Value::parse(amendments.as_bytes()).unwrap();
    vec![
        ("effective_from".into(), day.into()),
        ("retroactive_amendments".into(), amendments),
    ]
}

const LATER: &str = "text starts after its edition began\tTIDE A\t";
const UNDATED: &str = "first day not compared with the file\tTIDE A\t";

/// The list, `Source.toml` and the case all have the same wrong day, and the file has another.
#[test]
fn an_edition_cant_begin_before_all_of_its_text() {
    use Status::{Current, Unknown};
    for status in [Current, Unknown] {
        let problem = dated(&law(""), [(NEXT, status); 2], |_| {}).unwrap_err();
        let start = "edition_begins_before_its_text\tinputs/A.xml\t";
        assert!(problem.starts_with(start), "{problem}");
        assert!(problem.contains(NEXT) && problem.contains(DAY), "{problem}");
        assert!(problem.contains("\"unknown\""), "{problem}");
    }
    let impossible = dated(&law(""), [("2018-02-30", Current); 2], |_| {}).unwrap_err();
    assert!(
        impossible.contains("effective_from can't be used"),
        "{impossible}"
    );
}

/// A later edition can still carry the first day of the whole law.
#[test]
fn an_edition_can_begin_on_or_after_the_day_in_its_file() {
    for day in [DAY, "2018-06-30"] {
        let said = dated(&law(""), [(day, Status::Current); 2], |_| {}).unwrap();
        assert!(!said.contains("first day not compared"), "{said}");
        assert!(!said.contains(LATER), "{said}");
    }
}

/// A paragraph can start during the edition, so a person has to look.
#[test]
fn a_later_text_beside_others_is_named() {
    use Status::{Current, NotYetInForce, Unknown};
    for (stated, named, undated) in [
        (
            [(DAY, Current), (NEXT, Current)],
            Some("1(1) on 2018-07-02"),
            false,
        ),
        (
            [("unknown", Unknown), (NEXT, Unknown)],
            Some("1(1) on 2018-07-02"),
            true,
        ),
        ([(DAY, Current), ("unknown", Current)], None, true),
        (
            [(NEXT, NotYetInForce); 2],
            Some("1 on 2018-07-02, 1(1) on 2018-07-02"),
            false,
        ),
        ([(DAY, Current), (NEXT, NotYetInForce)], None, false),
    ] {
        let said = dated(&law(""), stated, |_| {}).unwrap();
        match named {
            Some(named) => assert!(
                line(&said, LATER).contains(&format!("{LATER}{named}\t")),
                "{said}"
            ),
            None => assert!(!said.contains(LATER), "{said}"),
        }
        assert_eq!(said.contains(UNDATED), undated, "{said}");
    }
    let annex = |changes: &'static str| {
        move |reading: &mut Reading| {
            reading.texts = Some(vec![crate::OtherText {
                kind: None,
                path: "/Title".into(),
                start: 27,
                end: 47,
                status: Status::Current,
                more: days(NEXT, changes),
            }]);
        }
    };
    let said = dated(&law(""), [(DAY, Current); 2], annex("[]")).unwrap();
    assert!(
        line(&said, LATER).contains("/Title on 2018-07-02"),
        "{said}"
    );
    assert!(!said.contains(UNDATED), "{said}");
    let said = dated(&law(""), [(DAY, Current); 2], annex("\"unknown\"")).unwrap();
    assert!(line(&said, UNDATED).contains("a change of unknown reach"));
}

#[test]
fn a_change_that_reaches_back_starts_where_it_reaches() {
    let reaches = |stated: String| {
        dated(&law(""), [(NEXT, Status::Current); 2], move |reading| {
            for unit in &mut reading.units {
                unit.more = days(NEXT, &stated);
            }
        })
    };
    let change = |to: &str| {
        format!(
            r#"{{"back_to": {to}, "dates": [], "notices": [], "editorial": [], "paragraphs": [], "start": 60, "end": 70}}"#
        )
    };
    let back = |to: &str| reaches(format!("[{}]", change(&format!("\"{to}\""))));
    let said = back(DAY).unwrap();
    assert!(!said.contains(LATER), "{said}");
    assert!(
        back(NEXT)
            .unwrap_err()
            .starts_with("edition_begins_before_its_text")
    );
    let (near, far) = (change("\"2018-07-02\""), change(&format!("\"{DAY}\"")));
    for both in [format!("[{near}, {far}]"), format!("[{far}, {near}]")] {
        assert!(!reaches(both).unwrap().contains(UNDATED));
    }
    // How far these reach isn't known, so nobody can say that the text starts later.
    for unknown in [
        "\"unknown\"".into(),
        format!("[{near}, {}]", change("null")),
    ] {
        let said = reaches(unknown).unwrap();
        assert!(said.contains(UNDATED) && !said.contains(LATER), "{said}");
    }
}

#[test]
fn an_edition_whose_file_gives_no_first_day_is_named() {
    let both = Dated {
        cases: vec![(DAY, None, "A"), (NEXT, None, "B")],
        ..two()
    };
    let only_a = |reading: &mut Reading| {
        if reading.edition.as_deref() == Some("B") {
            reading.units[1].more = days("unknown", "[]");
        }
    };
    let said = dated(&both, [(DAY, Status::Current); 2], only_a).unwrap();
    let own = line(&said, "first day not compared with the file\t");
    assert!(own.contains("\tTIDE B\t"), "{own}");

    let label = "2018-07-05";
    let named = Dated {
        list: vec![(label, DAY, None)],
        editions: vec![(label, SINCE)],
        cases: vec![(DAY, None, label)],
        ..law("")
    };
    let said = self::said(&named, "build-package", |_| {}, |_| {}).unwrap();
    line(
        &said,
        &format!("first day not compared with the file\tTIDE {label}\t"),
    );
}

#[test]
fn a_package_needs_an_article_that_can_be_found() {
    let markdown = "# A tide in Markdown";
    let nothing = "no_article_can_be_found\t";
    let build = |law: &Dated, change: &dyn Fn(&Path)| said(law, "build-package", change, |_| {});

    let unread = |root: &Path| replace(root, "inputs/A.xml", markdown);
    let declared = |root: &Path| {
        unread(root);
        expect_unsupported(root);
    };
    let problem = build(&law(""), &declared).unwrap_err();
    assert!(problem.starts_with(nothing), "{problem}");
    assert!(
        problem.contains("inputs/A.xml, which isn't read: not_tide_xml"),
        "{problem}"
    );
    let expected = build(&law(""), &unread).unwrap_err();
    assert!(
        expected.contains("answer_differs_from_case\t"),
        "{expected}"
    );
    assert!(expected.contains(nothing), "{expected}");

    let empty = said(
        &law(""),
        "build-package",
        |root| fs::write(root.join("tests/cases.toml"), "cases = []").unwrap(),
        |readers| {
            reread(readers, |reading| reading.units.clear());
            reparts(readers, |parts| {
                for part in parts {
                    (part.article, part.paragraph, part.no_law) = (None, None, true);
                }
            });
        },
    );
    let problem = empty.unwrap_err();
    assert!(problem.contains(nothing), "{problem}");

    let looked = said(&law(""), "check-inputs", declared, |_| {}).unwrap();
    line(&looked, "no article can be found\t");

    let one = |root: &Path| replace(root, "inputs/B.xml", markdown);
    let beside = build(&two(), &one).unwrap();
    line(&beside, "edition not read\tTIDE B\t");
    assert!(!beside.contains("no article can be found"), "{beside}");

    let gone = |root: &Path| {
        let law = fs::read_to_string(root.join("inputs/A.xml")).unwrap();
        replace(root, "inputs/A.xml", &law.replace("'valid'", "'gone' "));
        swap(root, "tests/cases.toml", "\"current\"", "\"repealed\"");
    };
    line(
        &build(&law(""), &gone).unwrap(),
        "status\tTIDE A\t0 current; 0 not_yet_in_force; all 2 repealed;",
    );
}

/// A package that isn't built says nothing itself, so the refusal has to name every such edition.
#[test]
fn a_stopped_command_still_names_each_edition_it_could_not_read() {
    let markdown = "# A tide in Markdown";
    let unread = |label: &str, reason: &str| {
        format!(
            "edition not read\tTIDE {label}\tinputs/{label}.xml\t{reason}\tunsupported_format\t"
        )
    };
    let both = |root: &Path| {
        replace(root, "inputs/A.xml", markdown);
        let law = fs::read_to_string(root.join("inputs/B.xml")).unwrap();
        replace(root, "inputs/B.xml", &format!("{law}<"));
        expect_unsupported(root);
    };
    let problem = said(&two(), "build-package", both, |_| {}).unwrap_err();
    assert!(
        problem.starts_with("no_article_can_be_found\t"),
        "{problem}"
    );
    line(&problem, &unread("A", "not_tide_xml at byte 0"));
    let second = line(&problem, "edition not read\tTIDE B\tinputs/B.xml\t");
    assert!(second.contains(" at byte "), "{second}");
    assert!(second.contains("\tunsupported_format\t"), "{second}");

    let outlined = |root: &Path| {
        replace(root, "inputs/B.xml", markdown);
        let outline = r#"{"TIDE": {"B": {"absent": [], "lines": []}}}"#;
        fs::write(root.join("outline.json"), outline).unwrap();
    };
    for ask in ["check-inputs", "build-package"] {
        let problem = said(&two(), ask, outlined, |_| {}).unwrap_err();
        line(&problem, "outline_for_unreadable_file\tinputs/B.xml");
        line(&problem, &unread("B", "not_tide_xml at byte 0"));
        assert!(!problem.contains("TIDE A\t"), "{problem}");
    }

    let damaged = |root: &Path| fs::write(root.join("inputs/B.xml"), markdown).unwrap();
    let problem = said(&two(), "build-package", damaged, |_| {}).unwrap_err();
    assert!(!problem.contains("edition not read"), "{problem}");
}

/// The other law still builds, so only a line can say it.
#[test]
fn a_law_without_an_article_beside_another_is_named() {
    for held in [true, false] {
        let second = |root: &Path| {
            let list = format!(
                "<editions work='SCAN'><edition label='S' from='{DAY}' file='S.xml'/></editions>"
            );
            let mut files = vec![("inputs/scan.xml", list)];
            let file = match held {
                true => {
                    files.push(("inputs/S.xml", "# A scan".into()));
                    "held = true, file = {path = \"inputs/S.xml\"}"
                }
                false => "held = false",
            };
            let mut record = fs::read_to_string(root.join("inputs/retrieval.toml")).unwrap();
            for (path, text) in files {
                record += &row(path, text.as_bytes(), "");
                fs::write(root.join(path), text).unwrap();
            }
            fs::write(root.join("inputs/retrieval.toml"), record).unwrap();
            let work = format!(
                r#"works = [{{work = "SCAN", coverage = {{from = "{DAY}", until = "{DAY}"}},
                publisher_manifest = {{path = "inputs/scan.xml", generated_at = "2025-01-01T12:00:00+01:00"}},
                editions = [{{edition = "S", publication_status = "consolidation", in_force = {{from = "{DAY}"}},
                shown = {SINCE}, registered_at = "2011-01-01T00:00:00+00:00", {file}}}]}}, {{"#
            );
            swap(root, "Source.toml", "works = [{", &work);
        };
        let built = said(&law(""), "build-package", second, |_| {}).unwrap();
        let own = line(&built, "no article can be found\t");
        assert!(own.contains("\tSCAN\t"), "{own}");
        assert_eq!(
            own.contains("inputs/S.xml, which isn't read"),
            held,
            "{own}"
        );
        assert!(!own.contains("build-package refuses this"), "{own}");
    }
}

/// Your own reader isn't even asked about a law that isn't XML.
#[test]
fn a_reader_of_your_own_makes_no_law_of_another_format() {
    let own = |readers: &mut Readers| {
        let read = std::mem::replace(&mut readers.edition, Box::new(|_| unreachable!()));
        let law = Dated::write(&law(""), "");
        let answer = fs::read(law.join("inputs/A.xml")).unwrap();
        fs::remove_dir_all(law).unwrap();
        readers.edition = Box::new(move |_| read(&answer));
    };
    let text = |root: &Path| {
        let law = fs::read_to_string(root.join("inputs/A.xml")).unwrap();
        replace(
            root,
            "inputs/A.xml",
            &law.replace('<', "[").replace('>', "]"),
        );
        expect_unsupported(root);
    };
    let problem = said(&law(""), "build-package", text, own).unwrap_err();
    assert!(
        problem.starts_with("no_article_can_be_found\t"),
        "{problem}"
    );
    let read = said(&law(""), "check-inputs", text, own).unwrap();
    assert!(line(&read, "edition not read\t").contains("law_is_not_well_formed"));
    said(&law(""), "build-package", |_| {}, own).unwrap();
}

#[test]
fn a_path_outside_inputs_is_refused_for_the_path_itself() {
    for (path, there) in [
        ("law.xml", true),
        ("law.xml", false),
        ("inputs/../law.xml", true),
        ("./inputs/A.xml", true),
        ("inputs//A.xml", true),
        ("inputs/./A.xml", true),
        ("/inputs/A.xml", true),
        ("inputs/", true),
        ("inputs", true),
    ] {
        for recorded in [true, false] {
            let change = |root: &Path| {
                if there {
                    fs::copy(root.join("inputs/A.xml"), root.join("law.xml")).unwrap();
                }
                let (old, new) = ("path = \"inputs/A.xml\"", format!("path = \"{path}\""));
                swap(root, "Source.toml", old, &new);
                if recorded {
                    swap(root, "inputs/retrieval.toml", old, &new);
                }
            };
            let problem = said(&law(""), "check-inputs", change, |_| {}).unwrap_err();
            let wanted = format!("file_outside_inputs\t{path}\t");
            assert!(
                problem.contains(&wanted),
                "{path} {there} {recorded}: {problem}"
            );
            assert!(!problem.contains("missing_file"), "{problem}");
            let there = path.ends_with("A.xml") && !path.starts_with('/');
            assert_eq!(
                problem.contains("write the path as inputs/A.xml"),
                there,
                "{problem}"
            );
            assert_eq!(problem.contains("move it there"), !there, "{problem}");
        }
    }
    let gone = |root: &Path| fs::remove_file(root.join("inputs/A.xml")).unwrap();
    let problem = said(&law(""), "check-inputs", gone, |_| {}).unwrap_err();
    assert_eq!(problem, "missing_file\tinputs/A.xml");
}

/// The publisher's own files keep the long name, so only a reader in code can return the short one.
#[test]
fn a_name_that_cant_be_in_a_path_is_refused_with_the_way_out() {
    let eli = "https://law.example.invalid/eli/2018/7";
    let published = |root: &Path| {
        for file in ["inputs/A.xml", "inputs/list.xml"] {
            let text = fs::read_to_string(root.join(file)).unwrap();
            replace(root, file, &text.replace("'TIDE'", &format!("'{eli}'")));
        }
    };
    for (name, says) in [
        (eli, "'work' can't have '/' in it"),
        (r"tide\2018", r"'work' can't have '\\' in it"),
        (".tide", "'work' can't start with '.'"),
    ] {
        let named = |root: &Path| {
            published(root);
            swap(
                root,
                "Source.toml",
                "work = \"TIDE\"",
                &format!("work = '{name}'"),
            );
        };
        let problem = said(&law(""), "check-inputs", named, |_| {}).unwrap_err();
        assert!(problem.contains(says), "{problem}");
        assert!(problem.contains("Use a short name"), "{problem}");
        assert!(problem.contains("a reader in code"), "{problem}");
    }
    let short = |root: &Path| {
        published(root);
        swap(
            root,
            "Source.toml",
            "work = \"TIDE\"",
            "work = \"tide-2018-7\"",
        );
    };
    let described = said(&law(""), "check-inputs", short, |_| {}).unwrap_err();
    assert!(
        described.contains("edition_not_in_publisher_list"),
        "{described}"
    );
    let code = |readers: &mut Readers| {
        reread(readers, |reading| reading.work = Some("tide-2018-7".into()));
        relist(readers, |rows| {
            for row in rows {
                row.work = "tide-2018-7".into();
            }
        });
    };
    said(&law(""), "check-inputs", short, code).unwrap();
}

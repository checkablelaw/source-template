//! Changes one thing at a time in a copy of `profiles/document` or `profiles/relation`, and runs the
//! example's own program on it.

use checkable_source::{Json, JsonKind, sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Copy {
    root: PathBuf,
    program: PathBuf,
}

impl Copy {
    fn of(profile: &str) -> Copy {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("profiles-{}-{number}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let core = Path::new(env!("CARGO_BIN_EXE_checkable-source"));
        let template = Path::new(env!("CARGO_MANIFEST_DIR")).join("../profiles");
        copy(&template.join(profile), &root);
        Copy {
            root,
            program: core.with_file_name("examples").join(profile),
        }
    }

    fn change(&self, file: &str, from: &str, to: &str) -> &Self {
        let text = fs::read_to_string(self.root.join(file)).unwrap();
        assert!(text.contains(from), "{file} lacks {from}");
        fs::write(self.root.join(file), text.replace(from, to)).unwrap();
        self
    }

    /// Records the inputs as they are now, as a maintainer would after fetching them again.
    fn record_again(&self) -> &Self {
        let record = self.root.join("inputs/retrieval.toml");
        let text = fs::read_to_string(&record).unwrap();
        let mut data = None;
        let line = |line: &str| {
            if let Some(path) = line.strip_prefix("path = ") {
                data = fs::read(self.root.join(path.trim_matches('"'))).ok();
            }
            match (&data, line.split_once(" = ")) {
                (Some(data), Some(("bytes", _))) => format!("bytes = {}\n", data.len()),
                (Some(data), Some(("sha256", _))) => format!("sha256 = \"{}\"\n", sha256(data)),
                _ => line.to_string() + "\n",
            }
        };
        fs::write(record, text.lines().map(line).collect::<String>()).unwrap();
        self
    }

    fn run(&self, words: &[&str]) -> Result<String, String> {
        let done = Command::new(&self.program)
            .args(words)
            .current_dir(&self.root)
            .output()
            .unwrap();
        match done.status.success() {
            true => Ok(String::from_utf8(done.stdout).unwrap()),
            false => Err(String::from_utf8(done.stderr).unwrap()),
        }
    }

    fn refuses(&self, code: &str) {
        let problem = self.run(&["check-inputs"]).unwrap_err();
        assert!(problem.contains(code), "not {code}: {problem}");
    }

    fn says(&self, words: &[&str], wanted: &str) {
        let answer = self.run(words).unwrap();
        assert!(answer.contains(wanted), "{words:?} not {wanted}: {answer}");
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().map(Result::unwrap) {
        let target = to.join(entry.file_name());
        match entry.path().is_dir() {
            true => copy(&entry.path(), &target),
            false => fs::write(target, fs::read(entry.path()).unwrap()).unwrap(),
        }
    }
}

#[test]
fn no_date_becomes_a_day_in_force() {
    let papers = Copy::of("document");
    let answer = papers.run(&["lookup", "kst-90001-7"]).unwrap();
    assert!(answer.contains(r#""date": "published_on""#), "{answer}");
    assert!(answer.contains(r#""validity": "not_covered_by_this_profile""#));
    papers.run(&["build-package", "package"]).unwrap();
    let package = |file: &str| fs::read_to_string(papers.root.join("package").join(file)).unwrap();
    for text in [answer, package("records.json"), package("source.json")] {
        for name in ["in_force", "coverage", "shown", "as_of"] {
            assert!(!text.contains(&format!("\"{name}\"")), "{name} in {text}");
        }
    }
    for words in [
        &["lookup", "kst-90001-7", "--as-of", "2031-06-01"][..],
        &["lookup", "kst-90001-7", "--as-known-on", "2031-06-01"],
        &["lookup", "kst-90001-7", "2", "2031-06-01"],
    ] {
        assert!(papers.run(words).is_err(), "{words:?}");
    }
    let period = "kind = \"paper\"\nin_force = { from = \"2031-03-04\" }";
    papers.change("Source.toml", "kind = \"paper\"", period);
    papers.refuses("unknown_key");
    papers.refuses("has no key 'in_force'");
}

#[test]
fn a_document_cannot_use_law_settings() {
    let papers = Copy::of("document");
    papers.change(
        "Source.toml",
        "[package]",
        "[reader]\narticle_looks_like = [\"9\"]\n\n[package]",
    );
    papers.refuses("expected [reader.programs] with records");
}

#[test]
fn a_complete_program_dataset_still_requires_the_reader_before_restore() {
    let links = Copy::of("relation");
    links.change(
        "Source.toml",
        "[package]",
        "[reader.programs]\nrecords = ['missing-reader']\n[package]",
    );
    let plan = links.run(&["restore-plan", "--json"]).unwrap();
    let plan = checkable_source::Value::parse(plan.as_bytes()).unwrap();
    assert_eq!(plan.get("format").unwrap().offset(), Some(4));
    assert_eq!(
        plan.get("check_programs"),
        Some(&checkable_source::Value::Bool(true))
    );
    assert!(plan.get("missing").unwrap().array().unwrap().is_empty());
    let error = links.run(&["restore-check"]).unwrap_err();
    assert!(error.contains("invalid XML"), "{error}");
    fs::write(links.root.join("inputs/answer.json"), "<links/>").unwrap();
    links.record_again();
    let error = links.run(&["restore-check"]).unwrap_err();
    assert!(error.contains("missing-reader records"), "{error}");
}

#[test]
fn a_translation_never_answers_for_another_language() {
    let papers = Copy::of("document");
    papers.says(&["lookup", "AT.90077", "1"], r#""language_needed""#);
    let portuguese = ["lookup", "AT.90077", "1", "--language", "pt", "--text"];
    papers.says(&portuguese, "lanternas");
    papers
        .change("Source.toml", "AT.90077.en.xml", "swap")
        .change("Source.toml", "AT.90077.pt.xml", "AT.90077.en.xml")
        .change("Source.toml", "swap", "AT.90077.pt.xml")
        .refuses("file_in_another_language");

    let silent = Copy::of("document");
    silent
        .change("inputs/AT.90077.pt.xml", r#" language="pt""#, "")
        .change("inputs/list.xml", r#" language="pt""#, "")
        .change("inputs/list.xml", "sha256=", "unread=")
        .record_again()
        .refuses("language_not_shown");
}

#[test]
fn a_paper_and_its_annex_can_have_one_number() {
    let papers = Copy::of("document");
    for file in ["Source.toml", "inputs/list.xml", "inputs/blg-700001.xml"] {
        papers.change(file, r#""blg-700001""#, r#""kst-90001-7""#);
    }
    papers
        .change("inputs/list.xml", "sha256=", "unread=")
        .record_again()
        .says(&["lookup", "kst-90001-7", "1"], r#""kind_needed""#);
    let annex = ["lookup", "kst-90001-7", "1", "--kind", "annex", "--text"];
    papers.says(&annex, "A list of harbours.");
    papers
        .change("Source.toml", r#""annex""#, r#""paper""#)
        .refuses("this kind and id are there twice");
}

#[test]
fn other_bytes_are_refused_even_when_they_are_recorded_again() {
    let papers = Copy::of("document");
    let file = "inputs/kst-90001-7.xml";
    papers
        .change(file, "one lantern", "two lanterns")
        .refuses("own_digest_mismatch");
    papers.record_again().refuses("publisher_digest_mismatch");
}

#[test]
fn a_file_that_only_your_own_record_vouches_for_is_named_with_its_digest() {
    let papers = Copy::of("document");
    let file = "inputs/kst-90001-7.xml";
    let line = |copy: &Copy, file: &str| {
        let digest = sha256(&fs::read(copy.root.join(file)).unwrap());
        format!("own digest only\t{file}\tSHA-256 {digest}\n")
    };
    let said = papers.run(&["check-inputs"]).unwrap();
    assert!(!said.contains("own digest only"), "{said}");
    papers
        .change("inputs/list.xml", "sha256=", "unread=")
        .record_again();
    papers.says(&["check-inputs"], &line(&papers, file));
    let before = line(&papers, file);
    papers
        .change(file, "one lantern", "two lantern")
        .record_again();
    assert_ne!(line(&papers, file), before);
    papers.says(&["check-inputs"], &line(&papers, file));
    let links = Copy::of("relation");
    links.says(&["check-inputs"], &line(&links, "inputs/answer.json"));
}

#[test]
fn a_resolved_reference_stays_apart_from_the_stated_one() {
    let papers = Copy::of("document");
    let answer = papers.run(&["links", "kst-90001-7"]).unwrap();
    assert!(answer.contains(r#""to": "90001 nr. 7""#), "{answer}");
    assert!(answer.contains(r#""reached_by": "resolved_reference""#));
}

#[test]
fn a_text_that_was_taken_back_is_not_given_or_packed() {
    let papers = Copy::of("document");
    let old = "inputs/kst-90001-7.xml";
    let new = "inputs/later/kst-90001-7.xml";
    let text = fs::read_to_string(papers.root.join(old)).unwrap();
    let (start, end) = (
        text.find("  <text>").unwrap(),
        text.find("</document>").unwrap(),
    );
    fs::create_dir(papers.root.join("inputs/later")).unwrap();
    let without = text[..start].to_string() + &text[end..];
    fs::write(papers.root.join(new), without).unwrap();
    let record = papers.root.join("inputs/retrieval.toml");
    let rows = fs::read_to_string(&record).unwrap();
    let row = format!(
        "\n[[files]]\npath = \"{new}\"\nurl = \"https://register.example.invalid/later\"\nretrieved_at = \"2027-01-02T09:00:00Z\"\nbytes = 0\nsha256 = \"0\"\n"
    );
    fs::write(&record, rows + &row).unwrap();
    papers
        .change("inputs/list.xml", "sha256=", "unread=")
        .record_again()
        .change(
            "Source.toml",
            r#"["inputs/kst-90001-7.xml"]"#,
            r#"["inputs/kst-90001-7.xml"], ["inputs/later/kst-90001-7.xml"]"#,
        );
    let digest = sha256(text.as_bytes());
    for words in [
        &["lookup", "kst-90001-7", "1", "--text"][..],
        &[
            "lookup",
            "kst-90001-7",
            "1",
            "--text",
            "--snapshot",
            &digest,
        ],
    ] {
        let answer = papers.run(words).unwrap();
        assert!(answer.contains(r#""outcome": "text_removed""#), "{answer}");
        assert!(!answer.contains("one lantern"), "{answer}");
    }
}

#[test]
fn a_link_keeps_who_made_it_and_is_never_turned_around() {
    let links = Copy::of("relation");
    let answer = links.run(&["links", "ECLI:XX:HC:2031:12"]).unwrap();
    for wanted in [
        r#""made_by": "machine""#,
        r#""asserted_by": "Examplia Court Register""#,
        r#""passed_on_by": "EXAMPLIA-LINKS""#,
        r#""is_a_copy": true"#,
        r#""complete": false"#,
        "a row of a link that isn't whole",
    ] {
        assert!(answer.contains(wanted), "{wanted}: {answer}");
    }
    let target = links.run(&["links", "ECLI:XX:DC:2030:3"]).unwrap();
    assert!(target.contains(r#""from_here": []"#), "{target}");
    assert!(target.contains(r#""from": "ECLI:XX:HC:2031:12""#));
    links
        .change("inputs/answer.json", "]}}", "]}")
        .record_again()
        .refuses("link_set_unreadable");
}

#[test]
fn a_link_is_never_put_on_the_name_of_another_register() {
    let links = Copy::of("relation");
    let renamed = |text: &str| {
        let text = text.replace("ECLI:XX:HC:2031:12", "ECLI:XX:HC:2031:13");
        text.replace("kst-90001-7", "kst-90001-8")
    };
    let answer = fs::read_to_string(links.root.join("inputs/answer.json")).unwrap();
    let other = renamed(&answer);
    fs::write(links.root.join("inputs/other.json"), other).unwrap();
    let record = links.root.join("inputs/retrieval.toml");
    let rows = fs::read_to_string(&record).unwrap();
    fs::write(
        &record,
        rows + "\n[[files]]\npath = \"inputs/other.json\"\nbytes = 0\nsha256 = \"0\"\n",
    )
    .unwrap();
    links.record_again().change(
        "Source.toml",
        "[[link_sets]]\n",
        "[[link_sets]]\nid = \"court\"\nkind = \"links\"\nsnapshots = [[\"inputs/other.json\"]]\n\n[[link_sets]]\n",
    );
    links.refuses("each needs its own 'register'");
    links
        .change(
            "Source.toml",
            "id = \"court\"\n",
            "id = \"court\"\nregister = \"COURT\"\n",
        )
        .change(
            "Source.toml",
            "id = \"harbour-links\"\n",
            "id = \"harbour-links\"\nregister = \"HARBOUR\"\n",
        );
    for (id, own, not) in [
        ("ECLI:XX:HC:2031:13", "COURT", "HARBOUR"),
        ("ECLI:XX:HC:2031:12", "HARBOUR", "COURT"),
    ] {
        let answer = links.run(&["links", id]).unwrap();
        let by = |name| answer.contains(&format!("\"passed_on_by\": \"{name}\""));
        assert!(by(own) && !by(not), "{answer}");
    }
    let cases = links.root.join("tests/cases.toml");
    let own = fs::read_to_string(&cases).unwrap();
    let other = renamed(&own);
    fs::write(&cases, own + "\n" + &other).unwrap();
    assert_eq!(registers(&links), ["COURT", "HARBOUR"]);
    assert_eq!(registers(&Copy::of("relation")), ["EXAMPLIA-LINKS"]);
}

/// The register that the package gives for each set of links.
fn registers(links: &Copy) -> Vec<String> {
    links.run(&["build-package", "out"]).unwrap();
    let index = fs::read(links.root.join("out/records.json")).unwrap();
    let index = Json::parse(&index).unwrap();
    let sets = index.get("records").unwrap().items().iter();
    let register = |set: &Json| {
        let snapshot = &set.get("snapshots").unwrap().items()[0];
        let register = snapshot.get("register").and_then(Json::text);
        register.unwrap_or_default().to_string()
    };
    sets.map(register).collect()
}

#[test]
fn what_a_profile_does_not_support_is_refused() {
    let papers = Copy::of("document");
    papers.change(
        "Source.toml",
        "rendition = \"xml\"\n",
        "rendition = \"xml\"\npages = 3\n",
    );
    papers.refuses("unknown_key");
    papers.refuses("has no key 'pages'");
    papers.change("Source.toml", "pages = 3\n", "").change(
        "Source.toml",
        r#"profile = "document""#,
        r#"profile = "treaty""#,
    );
    papers.refuses("knows the profiles law, document and relation");

    let mut unread = Copy::of("document");
    unread.program = env!("CARGO_BIN_EXE_checkable-source").into();
    unread.refuses("this Source has no reader for its profile");
}

/// Whoever installs the package has to see that the text was taken back, and where that stands.
#[test]
fn a_case_without_an_extent_expects_a_whole_element() {
    let start = "start = 150\n";
    for (extent, fits) in [("whole", true), ("opening_only", false), ("all", false)] {
        let papers = Copy::of("document");
        let stated = format!("{start}extent = \"{extent}\"\n");
        papers.change("tests/cases.toml", start, &stated);
        let built = papers.run(&["build-package", "package"]);
        match built {
            Ok(_) => assert!(fits, "{extent}"),
            Err(problem) => {
                assert!(
                    !fits && problem.contains("1\textent"),
                    "{extent}: {problem}"
                );
            }
        }
    }
    let part = Copy::of("document");
    assert!(part.run(&["build-package", "package"]).is_ok());
}

#[test]
fn a_document_case_can_prove_the_exact_xml_bytes_without_quoting_them() {
    let xml = r#"<section number="1">Os fabricantes de lanternas fixaram os preços.</section>"#;
    let literal = format!("text = '{xml}'");
    let hash = format!("text_sha256 = '{}'", sha256(xml.as_bytes()));
    let proof = format!("{hash}\ntext_bytes = 77");
    let cases = "tests/cases.toml";
    let papers = Copy::of("document");
    papers.change(cases, &literal, &proof);
    papers.run(&["build-package", "verified"]).unwrap();
    for bad in [
        hash.clone(),
        proof.replace(
            &sha256(xml.as_bytes()),
            &sha256(xml.as_bytes()).to_uppercase(),
        ),
        "text_bytes = 77".into(),
        format!("{proof}\n{literal}"),
        format!("{hash}\ntext_bytes = 76"),
        proof.replace(
            &sha256(xml.as_bytes()),
            &sha256(xml.replace("fixaram", "mudaram").as_bytes()),
        ),
    ] {
        let wrong = Copy::of("document");
        wrong.change(cases, &literal, &bad);
        assert!(wrong.run(&["build-package", "out"]).is_err(), "{bad}");
    }
    papers.change(cases, "end = 177", "end = 176");
    let error = papers.run(&["build-package", "short"]).unwrap_err();
    assert!(error.contains("case_differs_from_file"), "{error}");
}

#[test]
fn a_package_keeps_the_status_of_a_text_that_it_leaves_out() {
    let papers = Copy::of("document");
    let paper = "inputs/kst-90001-7.xml";
    let words = "Withdrawn on 2031-05-01";
    papers
        .change(
            paper,
            "  <text>",
            &format!("  <withdrawn>{words}</withdrawn>\n  <text>"),
        )
        .change("inputs/list.xml", "sha256=", "unread=")
        .record_again()
        .change(
            "tests/cases.toml",
            "id = \"kst-90001-7\"\noutcome = \"record\"\nstatus = \"published\"",
            "id = \"kst-90001-7\"\noutcome = \"record\"\nstatus = \"withdrawn\"",
        )
        .change(
            "tests/cases.toml",
            &format!("outcome = \"found\"\nfile = \"{paper}\""),
            &format!("outcome = \"withdrawn\"\nfile = \"{paper}\""),
        );
    let start = fs::read_to_string(papers.root.join(paper)).unwrap();
    let start = start.find(words).unwrap();
    papers.run(&["build-package", "out"]).unwrap();
    let index = fs::read(papers.root.join("out/records.json")).unwrap();
    let index = Json::parse(&index).unwrap();
    let format = index.get("format").and_then(Json::text);
    assert_eq!(format, Some("checkablelaw.document-index/0.3-trial"));
    let paper_record = &index.get("records").unwrap().items()[0];
    let left_out = &paper_record.get("snapshots").unwrap().items()[0];
    let text = |key| left_out.get(key).and_then(Json::text);
    assert!(matches!(
        left_out.get("held").unwrap().kind,
        JsonKind::Bool(false)
    ));
    assert_eq!(text("status"), Some("withdrawn"));
    assert_eq!(text("status_rests_on"), Some("document"));
    let place = &left_out.get("status_stated_in").unwrap().items()[0];
    assert_eq!(place.get("path").and_then(Json::text), Some(paper));
    let own = &place.get("start").unwrap().kind;
    assert!(matches!(own, JsonKind::Number(at) if *at == start.to_string()));
    assert!(!papers.root.join("out").join(paper).exists());
}

#[test]
fn a_day_with_a_dutch_month_name_is_understood() {
    let written = |day: &str| {
        let papers = Copy::of("document");
        papers
            .change("inputs/kst-90001-7.xml", "2031-03-04", day)
            .change("inputs/kst-90001-7.xml", r#"language="en""#, r#"language="nl""#)
            .change(
                "inputs/list.xml",
                r#"id="kst-90001-7" kind="paper" language="en""#,
                r#"id="kst-90001-7" kind="paper" language="nl""#,
            )
            .change("inputs/list.xml", "sha256=", "unread=")
            .change(
                "Source.toml",
                "id = \"kst-90001-7\"\nkind = \"paper\"\n\n[[documents.versions]]\nlanguage = \"en\"",
                "id = \"kst-90001-7\"\nkind = \"paper\"\n\n[[documents.versions]]\nlanguage = \"nl\"",
            )
            .record_again();
        papers
    };
    written("2031-03-04").says(&["lookup", "kst-90001-7"], r#""day": "2031-03-04""#);
    for wrong in ["31 februari 2031", "4 maart", "4 Maerz 2031", "maart 2031"] {
        written(wrong).refuses("date_not_understood");
    }
    let papers = written("4 maart 2031");
    papers.says(&["lookup", "kst-90001-7"], r#""day": "2031-03-04""#);
    papers.says(
        &["lookup", "kst-90001-7"],
        r#""as_written": "4 maart 2031""#,
    );
}

#[test]
fn a_first_day_in_words_is_compared_with_the_day_in_facts() {
    let from = |day: &str, written: &str| {
        let papers = Copy::of("document");
        let stated = format!(
            "kind = \"paper\"\napplication = {{ first_day = [{{ from = \"{day}\", as_written = \"{written}\", condition = \"new boats\" }}], note = \"Invented\" }}\n"
        );
        papers.change("Source.toml", "kind = \"paper\"\n", &stated);
        papers
    };
    from("2039-05-05", "1 January 2032").refuses("isn't the day written");
    from("2032-01-02", "1 JANUARI 2032").refuses("isn't the day written");
    from("2032-01-01", "1 January 2032").refuses("first_day_not_in_file");
}

#[test]
fn a_document_that_nobody_names_is_refused_with_the_reason_of_the_reader() {
    let papers = Copy::of("document");
    papers
        .change("Source.toml", "lists = [\"inputs/list.xml\"]\n", "")
        .change(
            "inputs/blg-700001.xml",
            "</document>",
            "<other/></document>",
        );
    fs::remove_file(papers.root.join("inputs/list.xml")).unwrap();
    let record = papers.root.join("inputs/retrieval.toml");
    let rows = fs::read_to_string(&record).unwrap();
    let rows = rows
        .split("\n\n")
        .filter(|row| !row.contains("path = \"inputs/list.xml\""));
    fs::write(&record, rows.collect::<Vec<_>>().join("\n\n") + "\n").unwrap();
    papers
        .record_again()
        .refuses("document_not_named_by_publisher");
    papers.refuses("unsupported_structure");
}

/// The debates of a parliament state the day of the sitting apart from the day of issue.
#[test]
fn the_day_of_a_sitting_has_a_role_of_its_own() {
    let papers = Copy::of("document");
    papers
        .change(
            "inputs/kst-90001-7.xml",
            "  <text>",
            "  <held>2031-03-01</held>\n  <concluded>2031-02-27</concluded>\n  <text>",
        )
        .change("inputs/list.xml", "sha256=", "unread=")
        .record_again();
    papers.says(&["lookup", "kst-90001-7"], r#""date": "held_on""#);
    papers.says(&["lookup", "kst-90001-7"], r#""date": "concluded_on""#);
}

#[test]
fn a_set_of_links_that_nobody_can_read_is_refused_with_the_reason_of_the_reader() {
    let links = Copy::of("relation");
    links
        .change("inputs/answer.json", "{", "[")
        .record_again()
        .refuses("link_set_unreadable\tinputs/answer.json\t");
}

/// The words of the first section in `kst-90001-7`, marked as the example reader doubts it.
fn doubted(attributes: &str) -> Copy {
    let papers = Copy::of("document");
    papers
        .change(
            "inputs/kst-90001-7.xml",
            r#"<section number="1">"#,
            &format!(r#"<section number="1" {attributes}>"#),
        )
        .change("inputs/list.xml", "sha256=", "unread=")
        .record_again();
    papers
}

fn asked(copy: &Copy, words: &[&str]) -> Json {
    Json::parse(copy.run(words).unwrap().as_bytes()).unwrap()
}

fn text<'a>(own: &'a Json, name: &str) -> &'a str {
    own.get(name).and_then(Json::text).unwrap_or_default()
}

#[test]
fn a_whole_element_with_an_uncertain_end_is_offered_without_its_words() {
    let papers = doubted(r#"end="unsure""#);
    let answer = asked(&papers, &["lookup", "kst-90001-7", "1", "--text"]);
    assert_eq!(text(&answer, "outcome"), "end_not_certain");
    assert!(answer.get("passage").is_none());
    let [one] = answer.get("candidates").unwrap().items() else {
        panic!("not one candidate");
    };
    assert_eq!(text(one, "extent"), "element_with_uncertain_end");
    assert!(one.get("text").is_none());
    let reasons = one.get("reasons").unwrap().items();
    assert_eq!(
        reasons[0].text(),
        Some("the end may belong to the next section")
    );
    let place = one.get("stated_in").unwrap();
    assert_eq!(
        place.get("start").unwrap().kind,
        JsonKind::Number("150".into())
    );
    // The reason belongs to this passage, so an answer about another one doesn't repeat it.
    let other = papers.run(&["lookup", "kst-90001-7", "2"]).unwrap();
    assert!(!other.contains("may belong"), "{other}");
    let xml = r#"<section number="1" end="unsure">Every harbour lights one lantern.</section>"#;
    papers.change("tests/cases.toml", "outcome = \"found\"\nfile = \"inputs/kst-90001-7.xml\"", "outcome = \"end_not_certain\"\nextent = \"element_with_uncertain_end\"\nfile = \"inputs/kst-90001-7.xml\"")
        .change("tests/cases.toml", "end = 213\ntext = '<section number=\"1\">Every harbour lights one lantern.</section>'", &format!("end = {}\ntext_bytes = {}\ntext_sha256 = '{}'", 150 + xml.len(), xml.len(), sha256(xml.as_bytes())));
    papers.run(&["build-package", "out"]).unwrap();
}

#[test]
fn an_older_passage_is_never_compared_with_an_uncertain_end() {
    let papers = Copy::of("document");
    let old = papers.root.join("inputs/kst-90001-7.xml");
    let new = fs::read_to_string(&old).unwrap();
    let new = new.replace(r#"number="1""#, r#"number="1" end="unsure""#);
    fs::write(papers.root.join("inputs/newer.xml"), &new).unwrap();
    papers
        .change(
            "inputs/retrieval.toml",
            "[[files]]\npath = \"inputs/blg-700001.xml\"\n",
            "[[files]]\npath = \"inputs/newer.xml\"\nretrieved_at = \"2026-12-25T09:00:00Z\"\nbytes = 0\nsha256 = \"0\"\n\n[[files]]\npath = \"inputs/blg-700001.xml\"\n",
        )
        .change(
            "Source.toml",
            "[\"inputs/kst-90001-7.xml\"]]",
            "[\"inputs/kst-90001-7.xml\"], [\"inputs/newer.xml\"]]",
        )
        .record_again();
    let older = sha256(&fs::read(&old).unwrap());
    for (number, wanted) in [("1", "end_not_certain"), ("2", "same")] {
        let answer = asked(
            &papers,
            &["lookup", "kst-90001-7", number, "--snapshot", &older],
        );
        assert_eq!(text(&answer, "outcome"), "found");
        assert_eq!(text(&answer, "in_newest_snapshot"), wanted, "{number}");
    }
}

#[test]
fn a_passage_can_state_its_own_language() {
    let papers = doubted(r#"language="fr""#);
    let answer = asked(&papers, &["lookup", "kst-90001-7", "1"]);
    let passage = answer.get("passage").unwrap();
    assert_eq!(text(passage, "language"), "fr");
    let place = passage.get("language_stated_in").unwrap();
    assert_eq!(text(place, "path"), "inputs/kst-90001-7.xml");
    let other = asked(&papers, &["lookup", "kst-90001-7", "2"]);
    assert!(other.get("passage").unwrap().get("language").is_none());
    doubted(r#"language="French""#).refuses("not_a_language_code");
}

/// A treaty series puts the English and the French text in one part. That part has no language of
/// its own, and the file says it's in another one.
#[test]
fn a_passage_names_the_languages_of_the_passages_in_it() {
    let papers = Copy::of("document");
    let last = "    <section number=\"2\">";
    let part = "    <section number=\"B\"><section number=\"B1\" language=\"en\">One lantern.</section><section number=\"B2\" language=\"fr\">Une lanterne.</section><section number=\"B3\" language=\"fr\">Deux.</section></section>\n";
    papers
        .change("inputs/kst-90001-7.xml", last, &format!("{part}{last}"))
        .change(
            "inputs/kst-90001-7.xml",
            "language=\"en\">\n",
            "language=\"nl\">\n",
        )
        .change(
            "inputs/list.xml",
            "language=\"en\" file=\"kst",
            "language=\"nl\" file=\"kst",
        )
        .change("inputs/list.xml", "sha256=", "unread=")
        .record_again();
    let facts = fs::read_to_string(papers.root.join("Source.toml")).unwrap();
    let facts = facts.replacen("language = \"en\"", "language = \"nl\"", 1);
    fs::write(papers.root.join("Source.toml"), facts).unwrap();
    let passage = |number| {
        let answer = asked(&papers, &["lookup", "kst-90001-7", number]);
        answer.get("passage").unwrap().clone()
    };
    let part = passage("B");
    assert!(part.get("language").is_none());
    let languages = part.get("languages_in_it").unwrap().items();
    let languages: Vec<_> = languages.iter().map(|own| own.text().unwrap()).collect();
    assert_eq!(languages, ["en", "fr"]);
    for whole in ["1", "B1", "2"] {
        assert!(passage(whole).get("languages_in_it").is_none(), "{whole}");
    }
}

/// The papers of a competition authority leave the day out. Only its list has it.
#[test]
fn a_date_in_the_publishers_list_is_in_the_answer_with_its_own_place() {
    let papers = Copy::of("document");
    papers
        .change(
            "inputs/AT.90077.en.xml",
            "  <decided>2031-02-01</decided>\n",
            "",
        )
        .change(
            "inputs/list.xml",
            r#"language="en" file="AT.90077.en.xml""#,
            r#"language="en" decided="2031-02-02" file="AT.90077.en.xml""#,
        )
        .change("inputs/list.xml", "sha256=", "unread=")
        .record_again();
    let answer = asked(&papers, &["lookup", "AT.90077", "--language", "en"]);
    let [date] = answer.get("dates").unwrap().items() else {
        panic!("not one date");
    };
    assert_eq!(
        [text(date, "date"), text(date, "day")],
        ["decided_on", "2031-02-02"]
    );
    let place = date.get("stated_in").unwrap();
    assert_eq!(text(place, "path"), "inputs/list.xml");
    let list = fs::read_to_string(papers.root.join("inputs/list.xml")).unwrap();
    let start = list.find("2031-02-02").unwrap().to_string();
    assert_eq!(place.get("start").unwrap().kind, JsonKind::Number(start));
    let other = asked(&papers, &["lookup", "AT.90077", "--language", "pt"]);
    let [date] = other.get("dates").unwrap().items() else {
        panic!("not one date");
    };
    assert_eq!(text(date, "day"), "2031-02-01");

    let both = Copy::of("document");
    both.change(
        "inputs/list.xml",
        r#"language="en" file="AT.90077.en.xml""#,
        r#"language="en" decided="2031-02-02" file="AT.90077.en.xml""#,
    )
    .record_again()
    .says(&["check-inputs"], "decided_on 2031-02-01, 2031-02-02");
}

/// Adds a second set of links under an identifier of its own.
fn with_second_set(id: &str, answer: &str) -> Copy {
    let links = Copy::of("relation");
    fs::write(links.root.join("inputs/second.json"), answer).unwrap();
    let record = links.root.join("inputs/retrieval.toml");
    let rows = fs::read_to_string(&record).unwrap();
    let row = "\n[[files]]\npath = \"inputs/second.json\"\nurl = \"https://links.example.invalid/2\"\nretrieved_at = \"2031-05-01T09:00:00Z\"\nbytes = 0\nsha256 = \"0\"\n";
    fs::write(&record, rows + row).unwrap();
    let set = format!(
        "[[link_sets]]\nid = \"{id}\"\nkind = \"answer\"\nregister = \"EXAMPLIA-LINKS\"\nsnapshots = [[\"inputs/second.json\"]]\n\n[[link_sets]]\n"
    );
    links
        .change("Source.toml", "[[link_sets]]\n", &set)
        .change(
            "Source.toml",
            "id = \"harbour-links\"\n",
            "id = \"harbour-links\"\nregister = \"EXAMPLIA-LINKS\"\n",
        )
        .record_again();
    links
}

#[test]
fn an_answer_without_links_names_the_set_that_was_asked_for_it() {
    let empty = r#"{"head": {"vars": []}, "results": {"bindings": []}}"#;
    let links = with_second_set("EX-KITE", empty);
    let asked_for = asked(&links, &["links", "EX-KITE"]);
    assert_eq!(text(&asked_for, "outcome"), "no_link_held");
    let [set] = asked_for.get("sets_with_this_id").unwrap().items() else {
        panic!("not one set");
    };
    assert_eq!(text(set, "register"), "EXAMPLIA-LINKS");
    let snapshot = set.get("snapshot").unwrap();
    assert_eq!(text(snapshot, "seen_at"), "2031-05-01T09:00:00Z");
    let mut sources = asked_for.get("sources").unwrap().items().iter();
    let source = sources.find(|own| text(own, "path") == "inputs/second.json");
    assert_eq!(
        text(source.unwrap(), "url"),
        "https://links.example.invalid/2"
    );

    let never = asked(&links, &["links", "EX-DRUM"]);
    assert_eq!(text(&never, "outcome"), "no_link_held");
    assert!(never.get("sets_with_this_id").unwrap().items().is_empty());
    assert!(!format!("{never:?}").contains("second.json"));
}

#[test]
fn a_link_in_two_answers_of_one_register_is_one_link_with_both_places() {
    let own = fs::read_to_string(Copy::of("relation").root.join("inputs/answer.json"));
    let again = own.unwrap().replace(r#"{"vars": ["#, r#"{ "vars": ["#);
    let links = with_second_set("again", &again);
    let answer = asked(&links, &["links", "ECLI:XX:HC:2031:12"]);
    let from = answer.get("from_here").unwrap().items();
    assert_eq!(from.len(), 2);
    for link in from {
        let [other] = link.get("also_stated_in").unwrap().items() else {
            panic!("not one other place");
        };
        let path = |link: &Json| {
            let places = link.get("stated_in").unwrap().items();
            text(&places[0], "path").to_string()
        };
        assert_ne!(path(link), path(other));
    }
    // Another register that says the same says it a second time.
    links.change(
        "Source.toml",
        "kind = \"answer\"\nregister = \"EXAMPLIA-LINKS\"",
        "kind = \"answer\"\nregister = \"COURT\"",
    );
    let answer = asked(&links, &["links", "ECLI:XX:HC:2031:12"]);
    assert_eq!(answer.get("from_here").unwrap().items().len(), 4);
    // A link to another edition is another link.
    let links = with_second_set("again", &with_details(&again, "2030-01-01"));
    let answer = asked(&links, &["links", "ECLI:XX:HC:2031:12"]);
    assert_eq!(answer.get("from_here").unwrap().items().len(), 3);
}

/// Three more rows for `lx-1`: the edition it goes to, and when and by whom `from` was decided.
fn with_details(answer: &str, edition: &str) -> String {
    let row = |name: &str, value: &str| {
        let cell = |name: &str, value: &str| {
            format!(r#""{name}": {{"type": "literal", "value": "{value}"}}"#)
        };
        let cells = [
            cell("link", "lx-1"),
            cell("property", name),
            cell("value", value),
        ];
        format!("{{{}}},\n", cells.join(", "))
    };
    let rows = [
        row("to edition", edition),
        row("decided", "2031-01-15"),
        row("court", "Harbour Court"),
    ];
    answer.replacen(
        "\"bindings\": [\n",
        &format!("\"bindings\": [\n{}", rows.concat()),
        1,
    )
}

#[test]
fn a_link_says_which_edition_it_goes_to_and_when_its_ruling_was_given() {
    let links = Copy::of("relation");
    let file = links.root.join("inputs/answer.json");
    let own = fs::read_to_string(&file).unwrap();
    fs::write(&file, with_details(&own, "2030-01-01")).unwrap();
    links.record_again();
    let answer = asked(&links, &["links", "EX-LANTERN art. 2"]);
    let [link] = answer.get("to_here").unwrap().items() else {
        panic!("not one link");
    };
    let details = link.get("details").unwrap().items();
    let said: Vec<[&str; 3]> = details
        .iter()
        .map(|own| [text(own, "about"), text(own, "what"), text(own, "value")])
        .collect();
    assert_eq!(
        said,
        [
            ["to", "edition", "2030-01-01"],
            ["from", "decided_on", "2031-01-15"],
            ["from", "issued_by", "Harbour Court"],
        ]
    );
    assert_eq!(text(&details[1], "day"), "2031-01-15");
    assert!(details[0].get("stated_in").is_some() && details[0].get("day").is_none());
    let moved = fs::read_to_string(&file).unwrap();
    fs::write(&file, moved.replace("2031-01-15", "last winter")).unwrap();
    links.record_again().refuses("date_not_understood");
}

/// Every edition in the file passes as a stated value, so only a case can catch the wrong one.
#[test]
fn a_case_states_the_details_of_its_links() {
    let links = Copy::of("relation");
    let file = links.root.join("inputs/answer.json");
    let own = with_details(&fs::read_to_string(&file).unwrap(), "2030-01-01");
    let own = own.replacen("\"to edition\"", "\"as known on\"", 1);
    fs::write(&file, with_details(&own, "2029-01-01")).unwrap();
    // The second helper call repeats these two rows.
    let own = fs::read_to_string(&file).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    let kept = own.lines().filter(|line| seen.insert(line.to_string()));
    let kept: Vec<&str> = kept.collect();
    fs::write(&file, kept.join("\n")).unwrap();
    links.record_again();
    let case = |details: &str| {
        let own = Copy::of("relation");
        let cases = fs::read_to_string(own.root.join("tests/cases.toml")).unwrap();
        let end = "\"mentions\", \"machine\"";
        assert!(cases.contains(end));
        let cases = cases.replace(end, &format!("{end}{details}"));
        fs::write(links.root.join("tests/cases.toml"), cases).unwrap();
        let _ = fs::remove_dir_all(links.root.join("out"));
        links.run(&["build-package", "out"])
    };
    let stated = |edition: &str| {
        format!(
            r#", [["to", "edition", "{edition}"], ["to", "as_known_on", "2030-01-01"], ["from", "decided_on", "2031-01-15"], ["from", "issued_by", "Harbour Court"]]"#
        )
    };
    for wrong in ["", &stated("2030-01-01")] {
        let problem = case(wrong).unwrap_err();
        assert!(problem.contains("from_here"), "{problem}");
    }
    case(&stated("2029-01-01")).unwrap();
}

/// `kst-90001-7` with a paragraph that has no number, and the cases that go with it.
fn with_paragraphs(more: &str) -> Copy {
    let papers = Copy::of("document");
    let last = "    <section number=\"2\">";
    papers
        .change(
            "inputs/kst-90001-7.xml",
            "  <text>",
            "  <text paragraphs=\"all\">",
        )
        .change(
            "inputs/kst-90001-7.xml",
            last,
            &format!("    {more}\n{last}"),
        )
        .change("inputs/list.xml", "sha256=", "unread=")
        .record_again();
    papers
}

/// Many rulings have paragraphs without a number, and someone who reads one needs all of them.
#[test]
fn every_paragraph_is_given_in_order_with_its_place() {
    let papers = with_paragraphs("<plain>A lantern without a number.</plain>");
    let answer = asked(
        &papers,
        &["lookup", "kst-90001-7", "--paragraphs", "--text"],
    );
    assert_eq!(text(&answer, "outcome"), "paragraphs");
    assert_eq!(
        answer.get("every_word_is_in_one").unwrap().kind,
        JsonKind::Bool(true)
    );
    let file = fs::read_to_string(papers.root.join("inputs/kst-90001-7.xml")).unwrap();
    let paragraphs = answer.get("paragraphs").unwrap().items();
    let words = [
        ("section", "Every harbour", 1),
        ("plain", "A lantern without", 0),
        ("section", "The rule comes", 1),
    ];
    assert_eq!(paragraphs.len(), words.len());
    for (own, (element, words, numbers)) in paragraphs.iter().zip(words) {
        assert_eq!(text(own, "element"), element);
        assert!(text(own, "text").contains(words));
        assert_eq!(own.get("opens").unwrap().items().len(), numbers);
        let start = file.find(text(own, "text")).unwrap().to_string();
        let place = own.get("stated_in").unwrap();
        assert_eq!(place.get("start").unwrap().kind, JsonKind::Number(start));
    }
    let silent = papers.run(&["lookup", "kst-90001-7", "--paragraphs"]);
    assert!(!silent.unwrap().contains("without a number"));
    let both = ["lookup", "kst-90001-7", "1", "--paragraphs"];
    assert!(papers.run(&both).is_err());
    let other = asked(
        &papers,
        &["lookup", "AT.90077", "--language", "en", "--paragraphs"],
    );
    assert_eq!(text(&other, "outcome"), "paragraphs_not_read");
}

#[test]
fn words_that_no_paragraph_holds_are_refused() {
    with_paragraphs("Loose words.").refuses("words_outside_every_paragraph");
    with_paragraphs("<skipped>Lost words.</skipped>").refuses("words_outside_every_paragraph");
    // An empty element and a space by its number aren't words.
    let blank = with_paragraphs("<skipped>&#160;</skipped><!-- a comment -->");
    assert!(blank.run(&["check-inputs"]).is_ok());
    // One without words would be counted as a paragraph, and there's nothing to read in it.
    for empty in [
        "<plain/>",
        "<plain> &#160; </plain>",
        "<plain><!-- a --></plain>",
    ] {
        with_paragraphs(empty).refuses("paragraph_without_words");
    }
    let stars = with_paragraphs("<plain>* * *</plain>");
    assert!(stars.run(&["check-inputs"]).is_ok());
    // Words the reader names as unread aren't lost.
    let named = with_paragraphs("<unread>Known, not read.</unread>");
    let answer = asked(&named, &["lookup", "kst-90001-7", "--paragraphs"]);
    assert_eq!(
        answer.get("every_word_is_in_one").unwrap().kind,
        JsonKind::Bool(false)
    );
    assert_eq!(answer.get("unread").unwrap().items().len(), 1);
}

#[test]
fn a_package_needs_a_case_for_the_paragraphs_of_a_text() {
    let papers = with_paragraphs("<plain>A lantern without a number.</plain>");
    let start = |words: &str| {
        let file = fs::read_to_string(papers.root.join("inputs/kst-90001-7.xml")).unwrap();
        file.find(words).unwrap()
    };
    let [one, plain, two, end] = [
        "<section number=\"1\"",
        "<plain>",
        "<section number=\"2\"",
        "</text>",
    ]
    .map(start);
    papers.change("tests/cases.toml", "start = 150", &format!("start = {one}"));
    papers.change(
        "tests/cases.toml",
        "end = 213",
        &format!("end = {}", one + 63),
    );
    let problem = papers.run(&["build-package", "out"]).unwrap_err();
    assert!(problem.contains("paragraphs_without_case"), "{problem}");
    let case = |shift: usize| {
        let gap = "\n    ".len();
        format!(
            "[[cases]]\ntitle = \"All paragraphs\"\nid = \"kst-90001-7\"\noutcome = \"paragraphs\"\nparagraphs = [[{one}, {}], [{plain}, {}], [{two}, {}]]\n\n",
            plain - gap,
            two - gap,
            end - "\n  ".len() - shift,
        )
    };
    let own = fs::read_to_string(papers.root.join("tests/cases.toml")).unwrap();
    let write = |shift| {
        let text = case(shift) + &own;
        fs::write(papers.root.join("tests/cases.toml"), text).unwrap();
    };
    write(1);
    let problem = papers.run(&["build-package", "out"]).unwrap_err();
    assert!(problem.contains("All paragraphs\tparagraphs"), "{problem}");
    write(0);
    papers.run(&["build-package", "out"]).unwrap();
    let index = fs::read(papers.root.join("out/records.json")).unwrap();
    let index = Json::parse(&index).unwrap();
    let record = &index.get("records").unwrap().items()[0];
    let snapshot = &record.get("snapshots").unwrap().items()[0];
    assert_eq!(snapshot.get("paragraphs").unwrap().items().len(), 3);
}

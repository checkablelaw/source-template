//! `inputs.program`: a Source's own check of its files, as a program.

use super::*;

/// Builds a law whose own check is this shell script, after `change`. Gives what the core said,
/// what the script got on standard input, and whether there is a package.
fn checked(
    ask: &str,
    script: Option<&str>,
    change: impl Fn(&Path),
) -> (Result<String, String>, Vec<u8>, bool) {
    let day = "2018-07-01";
    let law = Dated {
        list: vec![("A", day, None)],
        editions: vec![("A", SINCE)],
        coverage: (day, day),
        open_end: "",
        cases: vec![(day, None, "A")],
    };
    let root = law.write("");
    if let Some(script) = script {
        // The core runs in the Source's folder, and this test doesn't.
        let own = root.join("own.sh");
        let script = script.replace("SEEN", root.join("seen").to_str().unwrap());
        fs::write(&own, script).unwrap();
        let facts = fs::read_to_string(root.join("Source.toml")).unwrap();
        let program = format!(
            "\n[reader.programs]\ninputs = [\"sh\", \"{}\"]\n",
            own.display()
        );
        fs::write(root.join("Source.toml"), facts + &program).unwrap();
    }
    change(&root);
    let out = root.join("package");
    let mut words = vec![ask.to_string()];
    if ask == "build-package" {
        words.push(out.to_str().unwrap().into());
    }
    let said = command(&root, &words, |_| {}).map_err(|failure| match failure {
        Failure::Usage(problem) | Failure::Source(problem) => {
            problem.replace(&format!("{}/", root.display()), "")
        }
    });
    let seen = fs::read(root.join("seen")).unwrap_or_default();
    let built = out.join("source.json").exists();
    fs::remove_dir_all(&root).unwrap();
    (said, seen, built)
}

const ACCEPT: &str = "cat > SEEN\necho '{\"accepted\": true}'\n";

/// A file that changes on disk while the check runs isn't the one it accepted.
#[test]
fn the_package_holds_the_bytes_the_program_saw() {
    let script =
        "cat > SEEN\nprintf changed > $(dirname SEEN)/inputs/A.xml\necho '{\"accepted\": true}'\n";
    let (said, seen, built) = checked("build-package", Some(script), |_| {});
    assert!(built, "{said:?}");
    assert!(!String::from_utf8_lossy(&seen).contains("changed"));
}

#[test]
fn the_program_gets_every_file_the_core_checks() {
    let files = RefCell::new(Vec::new());
    let (said, seen, built) = checked("build-package", Some(ACCEPT), |root| {
        for name in [
            "Source.toml",
            "inputs/A.xml",
            "inputs/list.xml",
            "inputs/retrieval.toml",
            "outline.json",
            "tests/cases.toml",
        ] {
            let data = fs::read(root.join(name)).unwrap();
            let mut files = files.borrow_mut();
            files.extend(format!("{}\t{name}\n", data.len()).into_bytes());
            files.extend(data);
        }
    });
    assert!(built, "{said:?}");
    assert_eq!(
        String::from_utf8(seen).unwrap(),
        String::from_utf8(files.into_inner()).unwrap()
    );
}

#[test]
fn only_a_plain_yes_lets_the_core_go_on() {
    let print = |answer: &str| format!("cat > /dev/null\nprintf '%s' '{answer}'\n");
    for (script, expected) in [
        (
            print(r#"{"refused": "the list names nl"}"#),
            "the Source's own check refused it: the list names nl",
        ),
        (
            print(r#"{"refused": "one\nok two"}"#),
            "the Source's own check refused it: one\\nok two",
        ),
        (print(r#"{"refused": " "}"#), "'sh own.sh inputs' gave no"),
        (
            print(r#"{"accepted": false}"#),
            "'sh own.sh inputs' gave no",
        ),
        (
            print(r#"{"accepted": true, "refused": "no"}"#),
            "'sh own.sh inputs' gave no",
        ),
        (print("{}"), "'sh own.sh inputs' gave no"),
        (print(""), "'sh own.sh inputs' printed no usable JSON"),
        (format!("{ACCEPT}exit 3\n"), "'sh own.sh inputs' stopped"),
    ] {
        for ask in ["check-inputs", "build-package"] {
            let (said, _, built) = checked(ask, Some(&script), |_| {});
            let problem = said.expect_err(&script);
            assert!(problem.starts_with(expected), "{script}: {problem}");
            assert!(!built, "{script}");
        }
    }
    let (said, _, _) = checked("check-inputs", Some(ACCEPT), |root| {
        swap(
            root,
            "Source.toml",
            r#"inputs = ["sh""#,
            r#"inputs = ["./not-built""#,
        );
    });
    let problem = said.unwrap_err();
    assert!(
        problem.starts_with("'./not-built own.sh inputs' can't start"),
        "{problem}"
    );
}

#[test]
fn a_yes_switches_none_of_the_cores_checks_off() {
    let (said, _, built) = checked("build-package", Some(ACCEPT), |root| {
        fs::write(root.join("inputs/A.xml"), "<act/>").unwrap();
    });
    assert!(said.is_err() && !built, "{said:?}");
    let (said, _, built) = checked("build-package", Some(ACCEPT), |root| {
        let until = |day| format!("until = \"{day}\"");
        swap(
            root,
            "Source.toml",
            &until("2018-07-01"),
            &until("2018-07-02"),
        );
    });
    assert!(said.unwrap_err().starts_with("end_not_stated") && !built);
}

#[test]
fn a_source_without_its_own_check_is_named() {
    let line = "no check of its own\t";
    for ask in ["check-inputs", "build-package"] {
        let without = checked(ask, None, |_| {}).0.unwrap();
        assert!(without.contains(line), "{without}");
        assert!(!without.contains("not reviewed"), "{without}");
        let with = checked(ask, Some(ACCEPT), |_| {}).0.unwrap();
        assert!(!with.contains(line), "{with}");
        assert!(with.contains("own check, not reviewed\t'sh "), "{with}");
    }
}

#[test]
fn a_check_written_in_rust_is_named_as_well() {
    let own = |readers: &mut Readers| {
        readers.inputs = Some(Box::new(|_| Ok(())));
    };
    let said = one_day_then(
        &[],
        |_, readers| own(readers),
        |root, said| {
            let warnings = advice(root, own);
            assert!(
                warnings
                    .iter()
                    .any(|(code, _)| code == "own_check_not_reviewed")
            );
            assert!(
                warnings
                    .iter()
                    .any(|(code, _)| code == "no_ground_for_the_rights")
            );
            assert!(
                !warnings
                    .iter()
                    .any(|(code, _)| code == "no_check_of_its_own")
            );
            said
        },
    )
    .unwrap();
    assert!(!said.contains("no check of its own"), "{said}");
    let line = "own check, not reviewed\t`readers.inputs` in main.rs accepted the files";
    assert!(said.contains(line), "{said}");
}

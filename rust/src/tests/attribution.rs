//! A duty to name the publisher only counts with the text to repeat. The Engine, the Registry and
//! the CLI read the same table.

use super::*;

#[test]
fn generated_provenance_carries_the_exact_credit_and_optional_note() {
    for profile in PROFILES {
        for note in [None, Some("## Coverage\n\nThrough 17 December only.\n")] {
            let build = || {
                built(profile, |root, _| {
                let path = root.join("Source.toml");
                let facts = fs::read_to_string(&path).unwrap();
                let old = facts.lines().find(|line| line.starts_with("rights = ")).unwrap();
                let rights = r#"rights = {retain="permitted", redistribute="permitted", attribution="required", evidence=[{statement="Reuse with credit", source="NOTICE", checked_on="2026-12-01", attribution="© Gazette  A&B"}]}"#;
                fs::write(path, format!("generate_provenance = true\n{}", facts.replace(old, rights))).unwrap();
                let page = root.join("inputs/PROVENANCE.md");
                match note {
                    Some(text) => fs::write(page, text).unwrap(),
                    None => fs::remove_file(page).unwrap(),
                }
            }).unwrap()
            };
            let package = build();
            assert_eq!(package, build());
            let page = std::str::from_utf8(&package["inputs/PROVENANCE.md"]).unwrap();
            assert!(page.lines().any(|line| line == "© Gazette  A&B"));
            assert!(page.ends_with(note.unwrap_or_default()));
            assert!(page.contains("Reuse with credit"));
            for line in std::str::from_utf8(&package["inputs/retrieval.toml"])
                .unwrap()
                .lines()
            {
                if let Some(("sha256", digest)) = line.split_once(" = ") {
                    assert!(page.contains(digest.trim_matches('"')));
                }
            }
        }
    }
}

#[test]
fn a_duty_to_name_the_publisher_needs_one_text_that_the_provenance_repeats() {
    let table = Value::parse(include_bytes!("attribution_cases.json")).unwrap();
    for case in table.get("cases").and_then(Value::array).unwrap() {
        let name = case.get("name").and_then(Value::text).unwrap();
        let rights = case.get("rights").unwrap();
        let provenance = case.get("provenance").and_then(Value::text);
        for profile in PROFILES {
            let package = built(profile, |root, _| {
                let path = root.join("Source.toml");
                let facts = fs::read_to_string(&path).unwrap();
                let old = facts.lines().find(|line| line.starts_with("rights = "));
                let new = format!("rights = {}", toml(rights));
                fs::write(&path, facts.replace(old.unwrap(), &new)).unwrap();
                let path = root.join("inputs/PROVENANCE.md");
                match provenance {
                    Some(text) => fs::write(path, text).unwrap(),
                    None => fs::remove_file(path).unwrap(),
                }
            });
            let valid = case.get("valid").and_then(Value::bool);
            assert_eq!(
                Some(package.is_ok()),
                valid,
                "{profile}, {name}: {package:?}"
            );
            match package {
                Ok(package) => {
                    let packed = Value::parse(&package["source.json"]).unwrap();
                    assert_eq!(packed.get("rights"), Some(rights), "{profile}, {name}");
                    let packed = package.get("inputs/PROVENANCE.md");
                    let text = provenance.map(|text| text.as_bytes().to_vec());
                    assert_eq!(packed, text.as_ref(), "{profile}, {name}");
                }
                Err(problem) => assert!(
                    problem.starts_with("Source.toml: rights.")
                        || problem.starts_with("wrong_type\t"),
                    "{profile}, {name}: {problem}"
                ),
            }
        }
    }
}

/// One value of the table, which is JSON, as inline TOML. The two write a text the same way.
fn toml(own: &Value) -> String {
    match own {
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(toml).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(members) => {
            let members = members
                .iter()
                .map(|(key, own)| format!("{key} = {}", toml(own)));
            format!("{{{}}}", members.collect::<Vec<_>>().join(", "))
        }
        own => own.line(),
    }
}

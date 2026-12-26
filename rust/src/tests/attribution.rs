//! A duty to name the publisher only counts with the text to repeat. The Engine, the Registry and
//! the CLI read the same table.

use super::*;

#[test]
fn a_duty_to_name_the_publisher_needs_one_text_that_the_provenance_repeats() {
    let table = Value::parse(include_bytes!("attribution_cases.json")).unwrap();
    for case in table.get("cases").and_then(Value::array).unwrap() {
        let name = case.get("name").and_then(Value::text).unwrap();
        let rights = case.get("rights").unwrap();
        let provenance = case.get("provenance").and_then(Value::text);
        for profile in PROFILES {
            let package = built(profile, |root, _| {
                let path = root.join("facts.json");
                let mut facts = Value::parse(&fs::read(&path).unwrap()).unwrap();
                facts.set("rights", rights.clone());
                fs::write(&path, facts.page()).unwrap();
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
                    problem.starts_with("facts.json: rights."),
                    "{profile}, {name}: {problem}"
                ),
            }
        }
    }
}

use super::*;
use crate::manifest::Manifest;

const SOURCE: &str = r#"
package = {name = "kites", version = "0.1.0", profile = "document", jurisdiction = "xx", register = "KITES"}
rights = {retain = "unknown", redistribute = "unknown", attribution = "unknown"}
documents = [{id = "X", kind = "notice", versions = [{language = "nl", rendition = "xml", snapshots = [["inputs/body.xml", "inputs/meta.xml"]]}]}]
[reader.document]
metadata = "facts/meta"
embedded = ["paper/meta"]
id = "key"
kind = "type"
scheme = "category"
kinds = ["notice"]
language = "lang"
published_on = "day"
issued_on = "issued"
text = ["paper/body"]
other = ["nr", "divisie", "wijzig-artikel", "wat", "i", "kop", "titel", "al"]
signal_inline = ["i"]
passage = [{path = "paper/body/art", number = "nr"}]
"#;

fn body(words: &str) -> String {
    format!(
        r#"<paper><meta name="key" content="X"/><meta name="day" content="2099-05-01"/><meta name="issued" content="2099-05-02"/><body><art><nr>1</nr>{words}</art></body></paper>"#
    )
}

#[test]
fn xml_dates_prefer_metadata_in_either_order_without_losing_other_roles_or_days() {
    let root = std::env::temp_dir().join(format!("checkable-dates-{}", std::process::id()));
    fs::create_dir_all(root.join("inputs")).unwrap();
    let meta = r#"<facts><meta name="key" content="X"/><meta name="type" scheme="category" content="notice"/><meta name="lang" content="nl"/><meta name="day" content="1 mei 2099"/><meta name="issued" content="2099-05-01"/></facts>"#;
    let mut rows = String::new();
    for (path, xml) in [
        ("inputs/body.xml", body("")),
        ("inputs/meta.xml", meta.into()),
    ] {
        fs::write(root.join(path), &xml).unwrap();
        rows.push_str(&row(path, xml.as_bytes(), ""));
    }
    fs::write(root.join("inputs/retrieval.toml"), rows).unwrap();
    for source in [
        SOURCE.to_string(),
        SOURCE.replace(
            r#""inputs/body.xml", "inputs/meta.xml""#,
            r#""inputs/meta.xml", "inputs/body.xml""#,
        ),
    ] {
        fs::write(root.join("Source.toml"), source).unwrap();
        let warnings = advice(&root, |_| {});
        assert!(warnings.iter().any(|(code, _)| code == "no_publisher_list"));
        assert!(
            warnings.contains(&(
                "dates_differ".into(),
                "dates differ\tnotice X nl xml\tissued_on 2099-05-01, 2099-05-02".into(),
            )),
            "{warnings:?}"
        );
        let answer = command(&root, &["lookup", "X"].map(String::from), |_| {}).unwrap_or_else(
            |e| match e {
                Failure::Usage(s) | Failure::Source(s) => panic!("{s}"),
            },
        );
        let answer = Value::parse(answer.as_bytes()).unwrap();
        let dates = answer.get("dates").unwrap().array().unwrap();
        let mut dates: Vec<_> = dates
            .iter()
            .map(|d| {
                (
                    d.get("date").unwrap().text().unwrap(),
                    d.get("as_written").unwrap().text().unwrap(),
                    d.get("stated_in")
                        .unwrap()
                        .get("path")
                        .unwrap()
                        .text()
                        .unwrap(),
                )
            })
            .collect();
        dates.sort();
        assert_eq!(
            dates,
            [
                ("issued_on", "2099-05-01", "inputs/meta.xml"),
                ("issued_on", "2099-05-02", "inputs/body.xml"),
                ("published_on", "1 mei 2099", "inputs/meta.xml")
            ]
        );
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn xml_repeated_dates_in_one_file_keep_the_first_location_and_each_day() {
    let manifest = Manifest::new(crate::tree::parse(SOURCE.as_bytes()).unwrap()).unwrap();
    let reader = manifest.reader.unwrap();
    let xml = body("").replace(
        "<body>",
        r#"<meta name="day" content="1 mei 2099"/><meta name="day" content="2099-05-03"/><body>"#,
    );
    let records = crate::document::read(reader.get("document").unwrap(), xml.as_bytes())
        .unwrap()
        .unwrap();
    let dates: Vec<_> = records[0]
        .dates
        .iter()
        .map(|(_, d)| d.value.as_str())
        .collect();
    assert_eq!(dates, ["2099-05-01", "2099-05-02", "2099-05-03"]);
}

#[test]
fn xml_signals_reject_missing_or_malformed_phrases() {
    for item in [
        "",
        r#"phrases = [" "]"#,
        r#"ordered = [["treedt"]]"#,
        r#"ordered = [["", "in werking"]]"#,
    ] {
        let source =
            format!("{SOURCE}[[reader.document.signal]]\npath = 'paper/body/art/divisie'\n{item}");
        let manifest = Manifest::new(crate::tree::parse(source.as_bytes()).unwrap()).unwrap();
        assert!(manifest.settings().is_err(), "{item}");
    }
}

fn signals(rules: &str, words: &str) -> Vec<Place> {
    let manifest =
        Manifest::new(crate::tree::parse(format!("{SOURCE}{rules}").as_bytes()).unwrap()).unwrap();
    manifest.settings().unwrap();
    let reader = manifest.reader.unwrap();
    let records = crate::document::read(reader.get("document").unwrap(), body(words).as_bytes())
        .unwrap()
        .unwrap();
    records
        .into_iter()
        .next()
        .unwrap()
        .text
        .unwrap()
        .commencement
}

#[test]
fn xml_signal_blocks_keep_words_apart() {
    let rules = r#"
[[reader.document.signal]]
path = "paper/body/art/divisie"
ordered = [["treedt", "in werking"]]
phrases = ["inwerkingtreding"]
"#;
    let legacy = r#"commencement = ["paper/body/art/divisie"]
phrases = ["treedt nu in werking", "inwerkingtreding"]"#;
    let mut counts = vec![];
    for rule in [rules, legacy] {
        for body in [
            "<nr>A</nr><titel>Treedt nu in werking</titel>",
            "<al>Dit treedt nu in werking</al><al>Olie</al>",
            "<kop><titel>LAMP IN</titel></kop><al>werkingtreding</al>",
            "<al>Inwer<i>king</i>treding</al>",
        ] {
            counts.push(signals(rule, &format!("<divisie>{body}</divisie>")).len());
        }
    }
    assert_eq!(counts, [1, 1, 0, 1, 1, 1, 0, 1]);
}

#[test]
fn xml_markup_does_not_insert_or_remove_word_boundaries() {
    let rules = r#"
[[reader.document.signal]]
path = "paper/body/art/divisie"
ordered = [["treedt", "in werking"]]
"#;
    let mismatches: Vec<_> = [
        ("over<![CDATA[treedt]]> in werking", 0),
        ("over<!--x-->treedt in werking", 0),
        ("treedt in werking<![CDATA[sgebied]]>", 0),
        ("tr<![CDATA[ee]]>dt in werking", 1),
        ("treedt in wer<i>king</i>", 1),
        ("<i>treedt</i> \n<i>in</i>&#32;werking", 1),
        ("treedt<![CDATA[.]]> in werking", 0),
    ]
    .into_iter()
    .filter(|(words, count)| signals(rules, &format!("<divisie>{words}</divisie>")).len() != *count)
    .collect();
    assert!(mismatches.is_empty(), "{mismatches:?}");
}

#[test]
fn xml_commencement_is_specific_to_the_path_and_sentence() {
    let rules = r#"
[[reader.document.signal]]
path = "paper/body/art/divisie"
phrases = ["inwerkingtreding"]
[[reader.document.signal]]
path = "paper/body/art/wijzig-artikel/wat"
ordered = [["treedt", "in werking"]]
"#;
    for (words, count) in [
        ("Treedt met ingang van 1 mei 2099 in werking.", 1),
        ("<i>treedt</i> morgen in werking.", 1),
        ("treedt <i>niet.</i> In werking", 0),
        ("treedt. In werking", 0),
        ("treedt? In werking", 0),
        ("treedt! In werking", 0),
        ("in werking treedt", 0),
        ("Overtreedt de voorschriften in werking.", 0),
        ("Treedt in werkingsgebied A op.", 0),
        ("inwerkingtreding", 0),
    ] {
        let xml = format!(
            "<divisie>treedt in werking</divisie><wijzig-artikel><wat>{words}</wat></wijzig-artikel>"
        );
        assert_eq!(signals(rules, &xml).len(), count, "{words}");
    }
    assert_eq!(
        signals(rules, "<divisie>Inwerkingtreding</divisie>").len(),
        1
    );
    let nested = rules.replace("art/wijzig-artikel", "art/divisie/wijzig-artikel");
    let passage = "<wat>Dit treedt in werking.</wat>";
    let xml = format!("<divisie><wijzig-artikel>{passage}</wijzig-artikel></divisie>");
    let places = signals(&nested, &xml);
    assert_eq!(places.len(), 1);
    let Place::Bytes { start, end } = places[0] else {
        panic!()
    };
    assert_eq!(&body(&xml)[start..end], passage);
    let legacy = r#"commencement = ["paper/body/art/divisie"]
phrases = ["treedt in werking"]"#;
    assert_eq!(
        signals(legacy, "<divisie>Treedt in werking</divisie>").len(),
        1
    );
    assert!(
        signals(
            &format!("{legacy}{rules}"),
            "<divisie>Treedt in werking</divisie>"
        )
        .is_empty()
    );
}

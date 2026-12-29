//! Links described in `[reader.relation]` with `format = "xml"`, through the commands a maker runs.

use checkable_source::{Value, sha256};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const READER: &str = r#"
[reader.relation]
format = "xml"
root = "sheet"
id = "key"
from = "about/number"
unread = [
  { path = "links/own", what = "the days of each link" },
  { path = "changes", what = "the subject of each change" },
]
link = [
  { path = "links/own/{*}/*", to = "key", reference = { element = "ref", attribute = "doc", scheme = "kite:", prefix = "kite:c:" } },
  { path = "changes/day/{source}/paper", to = "id", fields = { first = "sort", rest = ["year", "number"] } },
]
"#;
const FILE: &str = r#"<?xml version="1.0"?>
<sheet key="K1"><about><title>Kite act</title><number>K1</number></about>
<links><own><basis><kite key="K2" from="2030-01-01"><ref doc="kite:c:K2&amp;part=4">4</ref><ref doc="77">5</ref></kite><kite key="K3"/><kite>loose</kite></basis></own><parts><basis><kite key="K9"/></basis></parts></links>
<changes><day><subject>new</subject><source><paper id="stb-2031-5"/><paper sort="Stb"><year>2031</year><number>15</number></paper><paper sort="Stb"><year>2032</year></paper></source></day></changes></sheet>"#;
const CASES: &str = r#"
[[cases]]
title = "every link of the sheet"
id = "K1"
outcome = "links"
from_here = [
  ["kite:c:K2&part=4", "basis", "publisher"],
  ["K3", "basis", "publisher"],
  ["stb-2031-5", "source", "publisher"],
  ["Stb", "source", "publisher"],
]
to_here = []
[[cases]]
title = "a reference spread over fields"
id = "stb-2031-15"
outcome = "links"
from_here = []
to_here = [["K1", "source", "publisher"]]
[[cases]]
title = "a part that isn't read gives no link"
id = "K9"
outcome = "no_link_held"
from_here = []
to_here = []
"#;

struct Source(PathBuf);

impl Source {
    fn new(reader: &str, file: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("xml-{}-{number}", std::process::id()));
        fs::create_dir_all(root.join("inputs")).unwrap();
        fs::create_dir_all(root.join("tests")).unwrap();
        let facts = r#"
package = { name = "sheets", version = "0.1.0", profile = "relation", jurisdiction = "xx", register = "KITES" }
rights = { retain = "unknown", redistribute = "unknown", attribution = "unknown" }
link_sets = [{ id = "K1", kind = "sheet", snapshots = [["inputs/K1.WTI"]] }]
"#;
        fs::write(root.join("Source.toml"), format!("{facts}{reader}")).unwrap();
        fs::write(root.join("tests/cases.toml"), CASES).unwrap();
        let row = format!(
            "[[files]]\npath = 'inputs/K1.WTI'\nurl = 'https://example.invalid/K1.WTI'\nretrieved_at = '2026-01-01T00:00:00Z'\nbytes = {}\nsha256 = '{}'\n",
            file.len(),
            sha256(file.as_bytes())
        );
        fs::write(root.join("inputs/retrieval.toml"), row).unwrap();
        Source(root)
    }

    fn run(&self, words: &[&str], stream: &[u8]) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_checkable-source"))
            .current_dir(&self.0)
            .args(words)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(stream);
        child.wait_with_output().unwrap()
    }

    fn accepts(&self, words: &[&str], stream: &[u8]) -> String {
        let done = self.run(words, stream);
        assert!(done.status.success(), "{words:?}: {done:?}");
        String::from_utf8(done.stdout).unwrap()
    }

    fn refuses(&self, words: &[&str], stream: &[u8], why: &str) {
        let done = self.run(words, stream);
        let said = String::from_utf8_lossy(&done.stderr);
        assert!(!done.status.success() && said.contains(why), "{done:?}");
    }

    fn held(&self) -> PathBuf {
        self.0.join("inputs/K1.WTI")
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn stream(file: &str) -> Vec<u8> {
    format!("{}\tinputs/K1.WTI\n{file}", file.len()).into_bytes()
}

#[test]
fn a_described_xml_file_is_restored_under_its_own_name_and_built() {
    let source = Source::new(READER, FILE);
    let plan = source.accepts(&["restore-plan", "--json"], b"");
    let plan = Value::parse(plan.as_bytes()).unwrap();
    assert_eq!(plan.get("format").unwrap().offset(), Some(3));
    assert_eq!(plan.get("check_relations"), Some(&Value::Bool(true)));
    let one = ["restore-verify", "--id", "inputs/K1.WTI"];
    source.refuses(&one, FILE.as_bytes(), "whole dataset");
    let place = ["restore-check", "--place"];
    let damaged = stream(&FILE.replace("K3", "K4"));
    source.refuses(&place, &damaged, "own_digest_mismatch");
    assert!(!source.held().exists());
    source.accepts(&place, &stream(FILE));
    assert_eq!(fs::read_to_string(source.held()).unwrap(), FILE);

    let said = source.accepts(&["build-package", "out"], b"");
    let unread: Vec<&str> = said
        .lines()
        .filter_map(|line| line.strip_prefix("not read\tinputs/K1.WTI\t"))
        .collect();
    assert_eq!(
        unread,
        [
            "a part this description doesn't read: title",
            "the days of each link",
            "a link without a usable target in basis",
            "a part this description doesn't read: parts",
            "the subject of each change",
            "a link without a usable target in source",
        ]
    );
}

#[test]
fn an_archive_member_has_no_separate_download() {
    let source = Source::new(READER, FILE);
    let record = source.0.join("inputs/retrieval.toml");
    let row = format!(
        "[[files]]\npath = 'inputs/K1.WTI'\nbytes = {}\nsha256 = '{}'\n",
        FILE.len(),
        sha256(FILE.as_bytes())
    );
    fs::write(&record, &row).unwrap();
    let plan = source.accepts(&["restore-plan", "--json"], b"");
    let plan = Value::parse(plan.as_bytes()).unwrap();
    let missing = plan.get("missing").unwrap().array().unwrap();
    assert_eq!(missing[0].get("url").unwrap().text(), Some(""));
    source.accepts(&["restore-check", "--place"], &stream(FILE));
    assert_eq!(fs::read_to_string(source.held()).unwrap(), FILE);
    assert_eq!(fs::read_to_string(record).unwrap(), row);
}

#[test]
fn a_file_that_contradicts_itself_is_never_placed_or_built() {
    for (from, to, why) in [
        ("<number>K1<", "<number>K7<", "conflicting_identifiers"),
        ("kite:c:K2", "kite:c:K8", "conflicting_identifiers"),
        ("kite:c:K2", "kite:v:K2", "conflicting_identifiers"),
        (
            "</about>",
            "<number>K1</number></about>",
            "not_one_identifier",
        ),
        ("<number>K1</number>", "", "not_one_identifier"),
        (" key=\"K1\"", "", "not_one_identifier"),
        ("sheet", "page", "unsupported_root"),
        ("</changes>", "", "malformed_xml"),
    ] {
        let file = FILE.replace(from, to);
        assert_ne!(file, FILE);
        let source = Source::new(READER, &file);
        source.refuses(&["restore-check", "--place"], &stream(&file), why);
        assert!(!source.held().exists(), "{why}");
        fs::write(source.held(), &file).unwrap();
        source.refuses(&["build-package", "out"], b"", why);
        assert!(!source.0.join("out").exists(), "{why}");
    }
}

#[test]
fn what_stands_beside_the_described_places_is_named() {
    let file = FILE
        .replace("<sheet ", "<sheet edition=\"3\" ")
        .replace("<about>", "<about>loose words");
    let source = Source::new(READER, &file);
    fs::write(source.held(), &file).unwrap();
    let said = source.accepts(&["check-inputs"], b"");
    for name in ["sheet", "about"] {
        let line = format!("words or attributes this description doesn't read: {name}");
        assert!(said.contains(&line), "{said}");
    }
    let sheet = "words or attributes this description doesn't read: sheet";
    for (attribute, named) in [
        ("", false),
        ("xmlns=\"urn:abc\" ", false),
        ("xmlns:t=\"urn:abc\" ", false),
        ("xmlnsExtra=\"urn:abc\" ", true),
        ("xmlns-t=\"urn:abc\" ", true),
        ("edition=\"urn:abc\" ", true),
    ] {
        let file = FILE.replace("<sheet ", &format!("<sheet {attribute}"));
        let source = Source::new(READER, &file);
        fs::write(source.held(), &file).unwrap();
        let said = source.accepts(&["check-inputs"], b"");
        assert_eq!(said.contains(sheet), named, "{attribute}: {said}");
    }
}

#[test]
fn one_form_is_chosen_and_never_mixed() {
    let own = |from: &str, to: &str| {
        let reader = READER.replace(from, to);
        assert_ne!(reader, READER);
        reader
    };
    for (reader, why) in [
        (own("format = \"xml\"\n", ""), "format"),
        (own("\"xml\"", "\"csv\""), "format"),
        (
            own("id = \"key\"", "id = \"key\"\ncontext = \"x\""),
            "context",
        ),
        (own("\"xml\"", "\"odata\""), "root"),
        (own("{*}/*", "*/*"), "one {kind}"),
        (own("{source}/paper", "{source}/{paper}"), "one {kind}"),
        (
            own("changes/day/{source}/paper", "links/{own}/basis/kite"),
            "same place",
        ),
        (
            own("changes/day/{source}/paper", "links/own/basis/{kite}/x"),
            "same place",
        ),
        (own("path = \"changes\"", "path = \"others\""), "unread"),
        (
            own("from = \"about/number\"", "from = \"about//number\""),
            "path",
        ),
    ] {
        let source = Source::new(&reader, FILE);
        fs::write(source.held(), FILE).unwrap();
        for words in [&["check-inputs"][..], &["restore-plan", "--json"]] {
            source.refuses(words, b"", why);
        }
    }
    let program = "[reader.programs]\nrecords = [\"./reader\"]\n";
    let both = Source::new(&format!("{READER}{program}"), FILE);
    both.refuses(&["check-inputs"], b"", "no other reader");
}

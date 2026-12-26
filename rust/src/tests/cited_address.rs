//! The address the Engine cites is made from the edition's label, so a label the publisher doesn't
//! use sends a reader to another edition with other words.

use super::*;

const LABELS: [&str; 2] = ["2025-01-01_0", "2026-01-01_0"];
const PUBLISHER: &str = "https://repository.officiele-overheidspublicaties.nl/bwb/BWBR0047640";

/// The Dutch interest rate decree, invented words, as `facts.json` and `reader.conf` label it.
struct Rate {
    register: &'static str,
    country: &'static str,
    /// Where `reader.conf` takes the label from: `@label`, or the day in `@from`.
    label_from: &'static str,
    label: fn(&str) -> String,
    /// A change to a file in the Source.
    change: Option<(&'static str, &'static str, &'static str)>,
}

fn whole(label: &str) -> String {
    label.into()
}

fn day(label: &str) -> String {
    label[..10].into()
}

const RATE: Rate = Rate {
    register: "BWB",
    country: "nl",
    label_from: "@label",
    label: whole,
    change: None,
};

impl Rate {
    fn build(&self, ask: &str) -> Result<String, String> {
        let [first, second] = LABELS.map(self.label);
        let law = Dated {
            list: vec![
                ("2025-01-01_0", "2025-01-01", Some("2025-12-31")),
                ("2026-01-01_0", "2026-01-01", None),
            ],
            editions: vec![("2025-01-01_0", SINCE), ("2026-01-01_0", SINCE)],
            coverage: ("2025-01-01", "2026-06-30"),
            open_end: STATED,
            cases: vec![
                ("2025-12-31", None, "2025-01-01_0"),
                ("2026-01-01", None, "2026-01-01_0"),
            ],
        };
        let root = law.write("");
        let read = |file: &str| fs::read_to_string(root.join(file)).unwrap();
        let mut record = String::from("path\turl\tbytes\tsha256\n");
        let list = read("inputs/list.xml").replace("TIDE", "BWBR0047640");
        let list = list.replace("file='", "file='BWBR0047640_");
        fs::write(root.join("inputs/list.xml"), &list).unwrap();
        record += &format!(
            "inputs/list.xml\t\t{}\t{}\n",
            list.len(),
            sha256(list.as_bytes())
        );
        for label in LABELS {
            let old = root.join(format!("inputs/{label}.xml"));
            let text = fs::read_to_string(&old).unwrap();
            let text = text.replace("TIDE", "BWBR0047640").replace(
                &format!("edition='{label}'"),
                &format!("edition='{}'", (self.label)(label)),
            );
            fs::remove_file(old).unwrap();
            let name = format!("BWBR0047640_{label}.xml");
            fs::write(root.join("inputs").join(&name), &text).unwrap();
            record += &format!(
                "inputs/{name}\t{PUBLISHER}/{label}/xml/{name}\t{}\t{}\n",
                text.len(),
                sha256(text.as_bytes())
            );
        }
        fs::write(root.join("inputs/RETRIEVAL.tsv"), record).unwrap();
        for file in ["facts.json", "cases.json"] {
            let mut text = read(file).replace("TIDE\"", "BWBR0047640\"");
            for (label, own) in LABELS.iter().zip([&first, &second]) {
                text = text
                    .replace(
                        &format!("inputs/{label}"),
                        &format!("inputs/BWBR0047640_{label}"),
                    )
                    .replace(
                        &format!(r#""edition": "{label}""#),
                        &format!(r#""edition": "{own}""#),
                    );
            }
            fs::write(root.join(file), text).unwrap();
        }
        let made = "2026-07-01T12:00:00+02:00";
        swap(&root, "facts.json", "2025-01-01T12:00:00+01:00", made);
        swap(
            &root,
            "facts.json",
            r#""TIDES""#,
            &format!("\"{}\"", self.register),
        );
        swap(
            &root,
            "facts.json",
            r#""xx""#,
            &format!("\"{}\"", self.country),
        );
        let label = format!("list.edition = {}", self.label_from);
        swap(&root, "reader.conf", "list.edition = @label", &label);
        rebound(&root);
        if let Some((file, old, new)) = self.change {
            swap(&root, file, old, new);
        }
        let mut words = vec![ask.to_string()];
        if ask == "build-package" {
            words.push(root.join("package").display().to_string());
        }
        let said = command(&root, &words, |_| {});
        assert_eq!(
            root.join("package").exists(),
            said.is_ok() && ask == "build-package"
        );
        fs::remove_dir_all(&root).unwrap();
        said.map_err(|failure| match failure {
            Failure::Source(problem) | Failure::Usage(problem) => problem,
        })
    }
}

/// Works the byte offsets in `cases.json` out again, now that the file's first line changed.
fn rebound(root: &Path) {
    let cases = fs::read(root.join("cases.json")).unwrap();
    let cases = Value::parse(&cases).unwrap();
    let mut own = cases.array().unwrap().to_vec();
    for (case, label) in own.iter_mut().zip(LABELS) {
        let law = root.join(format!("inputs/BWBR0047640_{label}.xml"));
        let law = fs::read_to_string(law).unwrap();
        let text = case.get("text").and_then(Value::text).unwrap().to_string();
        let start = law.find(&text).unwrap();
        case.set("start", start.into());
        case.set("end", (start + text.len()).into());
    }
    fs::write(root.join("cases.json"), Value::Array(own).page()).unwrap();
}

#[test]
fn a_label_that_cites_another_address_than_the_publishers_is_refused() {
    let short = Rate {
        label_from: "@from",
        label: day,
        ..RATE
    };
    for ask in ["check-inputs", "build-package"] {
        assert_eq!(RATE.build(ask).err(), None);
        let problem = short.build(ask).unwrap_err();
        let lines: Vec<_> = problem.lines().collect();
        assert_eq!(lines.len(), 2, "{problem}");
        for (line, label) in lines.iter().zip(LABELS) {
            let day = day(label);
            let file = format!("BWBR0047640_{label}.xml");
            let start = format!("cited_address_differs\tinputs/{file}\t");
            assert!(line.starts_with(&start), "{line}");
            let cited = format!("{PUBLISHER}/{day}/xml/BWBR0047640_{day}.xml");
            assert!(line.contains(&cited), "{line}");
            assert!(line.contains(&format!("names {file}")), "{line}");
        }
    }
}

#[test]
fn the_download_has_to_come_from_the_cited_address_too() {
    let other = Rate {
        change: Some((
            "inputs/RETRIEVAL.tsv",
            "/2025-01-01_0/xml/",
            "/2023-01-01_0/xml/",
        )),
        ..RATE
    };
    let problem = other.build("build-package").unwrap_err();
    let start = "cited_address_differs\tinputs/BWBR0047640_2025-01-01_0.xml\t";
    assert!(problem.starts_with(start), "{problem}");
    assert!(problem.contains("/2023-01-01_0/xml/"), "{problem}");

    let own = "repository.officiele-overheidspublicaties.nl/bwb/BWBR0047640/2025-01-01_0";
    let whole = format!("https://{own}");
    for (address, passes) in [
        (format!("http://{own}"), true),
        (whole.replace("repository.officiele", "copy.example"), false),
        (whole.replace("nl/bwb/", "nl/bwb-test/"), false),
        (format!("https://copy.example/get?u={whole}"), false),
        (format!("ftp://{own}"), false),
        (own.into(), false),
    ] {
        let from = Rate {
            change: Some((
                "inputs/RETRIEVAL.tsv",
                "https://repository.officiele-overheidspublicaties.nl/bwb/BWBR0047640/2025-01-01_0",
                Box::leak(address.clone().into_boxed_str()),
            )),
            ..RATE
        };
        let built = from.build("check-inputs");
        assert_eq!(built.is_ok(), passes, "{address}: {built:?}");
        if let Err(problem) = built {
            assert!(problem.starts_with(start), "{problem}");
        }
    }
}

#[test]
fn an_edition_still_shown_has_no_last_day() {
    let far = Rate {
        change: Some((
            "facts.json",
            r#""shown": {"from": "2011-01-01"}"#,
            r#""shown": {"from": "2011-01-01", "until": "9999-12-31"}"#,
        )),
        ..RATE
    };
    let problem = far.build("check-inputs").unwrap_err();
    let start = "facts.json, BWBR0047640: leave 'until' out of 'shown' of 2025-01-01_0.";
    assert!(problem.starts_with(start), "{problem}");
}

#[test]
fn another_spelling_of_the_register_is_refused() {
    let small = Rate {
        register: "bwb",
        ..RATE
    };
    let problem = small.build("check-inputs").unwrap_err();
    let start = "facts.json: write 'register' as BWB";
    assert!(problem.starts_with(start), "{problem}");
}

/// The Engine makes no address for these, so a day can be the publisher's own label there.
#[test]
fn another_register_keeps_its_own_labels() {
    for (register, country) in [("TIDES", "xx"), ("BWB", "xx"), ("TIDES", "nl")] {
        for (label_from, label) in [("@from", day as fn(&str) -> String), ("@label", whole)] {
            let law = Rate {
                register,
                country,
                label_from,
                label,
                change: None,
            };
            assert_eq!(
                law.build("build-package").err(),
                None,
                "{register} {country}"
            );
        }
    }
}

//! What `Source.toml` says by itself: one package, a workspace, and what is refused.

use super::*;
use crate::manifest::{preview, preview_of};

const DAY: &str = "2018-07-01";

fn law() -> Dated {
    Dated {
        list: vec![("A", DAY, None)],
        editions: vec![("A", SINCE)],
        coverage: (DAY, DAY),
        open_end: "",
        cases: vec![(DAY, None, "A")],
    }
}

/// A workspace with these folders in `members`, and a package in `packages/en` and `packages/pt`.
struct Workspace(PathBuf);

impl Workspace {
    fn new(members: &[&str]) -> Self {
        let root = law().write("");
        fs::remove_dir_all(&root).unwrap();
        fs::create_dir_all(root.join("packages")).unwrap();
        let members: Vec<String> = members.iter().map(|own| format!("{own:?}")).collect();
        let text = format!("[workspace]\nmembers = [{}]\n", members.join(", "));
        fs::write(root.join("Source.toml"), text).unwrap();
        for name in ["en", "pt"] {
            let own = root.join("packages").join(name);
            fs::rename(law().write(""), &own).unwrap();
            let named = format!(r#"name = "tide-{name}""#);
            swap(&own, "Source.toml", r#"name = "tide""#, &named);
        }
        Workspace(root)
    }

    fn build(&self, member: &str) -> BTreeMap<PathBuf, Vec<u8>> {
        let out = self.0.join(format!("out-{member}"));
        let words = ["build-package".into(), out.display().to_string()];
        let folder = self.0.join("packages").join(member);
        assert!(command(&folder, &words, |_| {}).is_ok(), "{member}");
        let files = files(&out);
        fs::remove_dir_all(&out).unwrap();
        files
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(folder).unwrap().to_path_buf();
                found.insert(name, fs::read(&path).unwrap());
            }
        }
    }
    found
}

#[test]
fn every_row_of_the_shared_table_gets_the_answer_it_states() {
    let table = Value::parse(include_bytes!("manifest_cases.json")).unwrap();
    for case in table.get("cases").unwrap().array().unwrap() {
        let text = |key| case.get(key).and_then(Value::text).unwrap();
        let said = preview_of(text("source_toml").as_bytes());
        let wanted = case.get("expected").unwrap();
        assert_eq!(said.is_err(), wanted.get("errors").is_some());
        let (Ok(said) | Err(said)) = said;
        assert_eq!(said.line(), wanted.line(), "{}", text("name"));
    }
}

#[test]
fn a_workspace_names_each_package_in_the_order_of_members() {
    for members in [
        ["packages/en", "packages/pt"],
        ["packages/pt", "packages/en"],
    ] {
        let said = preview(&Workspace::new(&members).0).unwrap();
        assert_eq!(said.get("workspace"), Some(&true.into()));
        let packages = said.get("packages").unwrap().array().unwrap();
        let found: Vec<String> = packages
            .iter()
            .map(|own| {
                let text = |key| own.get(key).and_then(Value::text).unwrap();
                assert_eq!(text("name"), text("path").replace("packages/", "tide-"));
                text("path").into()
            })
            .collect();
        assert_eq!(found, members);
    }
}

#[test]
fn a_wrong_member_refuses_the_whole_workspace_and_is_named() {
    for wrong in [
        "packages/fr",
        "packages/en",
        "packages/en/",
        "./packages/pt",
        "packages//pt",
        "../packages/pt",
        "packages/../packages/pt",
        "/packages/pt",
        "packages/pt/Source.toml",
        ".",
        "",
    ] {
        let problem = preview(&Workspace::new(&["packages/en", wrong]).0).unwrap_err();
        let start = format!("wrong_member\t{wrong}\t");
        assert!(problem.starts_with(&start), "{wrong}: {problem}");
    }
    let none = preview(&Workspace::new(&[]).0).unwrap_err();
    assert!(none.starts_with("wrong_member\tSource.toml\t"), "{none}");
}

#[test]
fn a_member_is_a_whole_package_of_its_own() {
    type Change = fn(&Path);
    let changes: [(&str, Change); 5] = [
        ("wrong_member\tpackages/pt\thas the name of", |own| {
            swap(own, "Source.toml", "tide-pt", "tide-en");
        }),
        ("wrong_package\tpackages/pt/Source.toml\t", |own| {
            swap(own, "Source.toml", "1.0.0", "1.0");
        }),
        ("unknown_key\tpackages/pt/Source.toml, line 1\t", |own| {
            swap(own, "Source.toml", "version", "versoin");
        }),
        ("wrong_member\tpackages/pt\tis a workspace itself", |own| {
            fs::write(own.join("Source.toml"), "[workspace]\nmembers = [\"a\"]").unwrap();
        }),
        (
            "wrong_member\tpackages/pt\tformer_file: reader.conf",
            |own| {
                fs::write(own.join("reader.conf"), "").unwrap();
            },
        ),
    ];
    for (start, change) in changes {
        let workspace = Workspace::new(&["packages/en", "packages/pt"]);
        change(&workspace.0.join("packages/pt"));
        let problem = preview(&workspace.0).unwrap_err();
        assert!(problem.starts_with(start), "{start}: {problem}");
    }
    // The same name in two countries is two packages.
    let workspace = Workspace::new(&["packages/en", "packages/pt"]);
    let own = workspace.0.join("packages/pt");
    swap(&own, "Source.toml", "tide-pt", "tide-en");
    let country = |code: &str| format!(r#"jurisdiction = "{code}""#);
    swap(&own, "Source.toml", &country("xx"), &country("xy"));
    assert!(preview(&workspace.0).is_ok());
}

#[test]
#[cfg(unix)]
fn a_member_that_is_a_link_is_refused() {
    let workspace = Workspace::new(&["packages/en", "packages/fr"]);
    let packages = workspace.0.join("packages");
    std::os::unix::fs::symlink(packages.join("pt"), packages.join("fr")).unwrap();
    let problem = preview(&workspace.0).unwrap_err();
    assert!(
        problem.starts_with("wrong_member\tpackages/fr\tis a link"),
        "{problem}"
    );
}

#[test]
fn a_change_in_one_member_leaves_the_package_of_the_other_as_it_was() {
    let workspace = Workspace::new(&["packages/en", "packages/pt"]);
    let (en, pt) = (workspace.build("en"), workspace.build("pt"));
    assert_ne!(en, pt);
    let own = workspace.0.join("packages/pt");
    swap(&own, "Source.toml", "1.0.0", "1.1.0");
    assert_eq!(workspace.build("en"), en);
    assert_ne!(workspace.build("pt"), pt);
}

#[test]
fn a_workspace_holds_no_package_to_check_or_build() {
    let workspace = Workspace::new(&["packages/en", "packages/pt"]);
    let out = workspace.0.join("out").display().to_string();
    for words in [
        vec!["check-inputs".into()],
        vec!["build-package".into(), out],
    ] {
        let said = command(&workspace.0, &words, |_| {});
        assert!(matches!(said, Err(Failure::Source(_))), "{words:?}");
    }
    assert!(!workspace.0.join("out").exists());
}

#[test]
fn the_order_of_the_keys_never_changes_the_package() {
    let workspace = Workspace::new(&["packages/en", "packages/pt"]);
    let before = workspace.build("en");
    let own = workspace.0.join("packages/en");
    let header = r#"name = "tide-en", version = "1.0.0", jurisdiction = "xx", language = "en", register = "TIDES""#;
    let turned = r#"register = "TIDES", language = "en", version = "1.0.0", jurisdiction = "xx", name = "tide-en""#;
    swap(&own, "Source.toml", header, turned);
    let days = r#"in_force = {from = "2018-07-01"}, shown = {from = "2011-01-01"}"#;
    let turned = r#"shown = {from = "2011-01-01"}, in_force = {from = "2018-07-01"}"#;
    swap(&own, "Source.toml", days, turned);
    assert_eq!(workspace.build("en"), before);
}

#[test]
fn a_law_has_no_documents_link_sets_or_lists() {
    for more in ["documents = []", "link_sets = []", "lists = []"] {
        let problem = one_day(&["check-inputs"], |root, _| {
            swap(
                root,
                "Source.toml",
                "works = [",
                &format!("{more}\nworks = ["),
            );
        });
        let name = more.split(' ').next().unwrap();
        let problem = problem.unwrap_err();
        assert!(problem.contains(&format!("'{name}'")), "{more}: {problem}");
    }
}

/// Whoever sends this doesn't have to be the maker, so the answer has to come soon and stay small.
#[test]
fn a_file_full_of_mistakes_gives_the_first_hundred() {
    let keys: String = (0..100_000).map(|own| format!("k{own} = 1\n")).collect();
    let works = "[[works]]\nwork = 1\n".repeat(20_000);
    for text in [keys, works] {
        let said = preview_of(text.as_bytes()).unwrap_err();
        let errors = said.get("errors").unwrap().array().unwrap();
        assert_eq!(errors.len(), 100);
        let line = |at: usize| errors[at].get("line").and_then(Value::offset).unwrap();
        assert!(line(0) <= 2 && line(99) > line(98), "{}", line(99));
    }
}

/// Reads `file(size / 4)` and `file(size)`. Comparing every item with all before it takes 16 times as long for the
/// larger one. A limit in seconds would fail on a busy machine instead.
fn grows_with_its_size(
    name: &str,
    size: usize,
    file: &dyn Fn(usize) -> String,
    read: &dyn Fn(&str),
) {
    let files = [file(size / 4), file(size)];
    let mut fastest = [std::time::Duration::MAX; 2];
    for _ in 0..2 {
        for (text, fastest) in files.iter().zip(&mut fastest) {
            let start = std::time::Instant::now();
            read(text);
            *fastest = start.elapsed().min(*fastest);
        }
    }
    let [small, large] = fastest;
    assert!(large < small * 8, "{name}: {small:?}, then {large:?}");
}

/// A file without any mistake has to be quick too.
#[test]
fn many_words_for_a_status_take_no_time() {
    let words = |count: usize, more: &str| {
        let words: String = (0..count).map(|own| format!("\"w{own}\",")).collect();
        let current = format!("current = [{words}{more}]");
        CONF.replacen("current = [\"valid\"]", &current, 1)
    };
    let twice = settings(&words(8, "\"w7\"")).err().unwrap();
    assert!(twice.contains("gives one of its words twice"), "{twice}");
    grows_with_its_size("words", 200_000, &|count| words(count, ""), &|text| {
        assert!(settings(text).is_ok());
    });
}

/// None of these has a mistake, and each compared every item with all before it.
#[test]
fn a_long_list_takes_no_time() {
    let header = "[package]\nname = \"tide\"\nversion = \"0.1.0\"\njurisdiction = \"xx\"\nregister = \"R\"\n";
    let rights =
        "[rights]\nretain = \"unknown\"\nredistribute = \"unknown\"\nattribution = \"unknown\"\n";
    let law = |editions: usize, laws: usize| {
        let edition = |own| {
            format!(
                "[[works.editions]]\nedition = \"{own}\"\npublication_status = \"c\"\nheld = false\n\
                 in_force = {{ from = \"{DAY}\" }}\n"
            )
        };
        let editions: String = (0..editions).map(edition).collect();
        let work = |own| {
            format!(
                "[[works]]\nwork = \"{own}\"\ncoverage = {{ from = \"{DAY}\", until = \"{DAY}\" }}\n\
                 publisher_manifest = {{ path = \"inputs/l\", generated_at = \"2026-01-01T00:00:00+00:00\" }}\n{editions}"
            )
        };
        let works: String = (0..laws).map(work).collect();
        let reader = "[reader.programs]\nedition = [\"a\"]\nlist = [\"a\"]\nparts = [\"a\"]\n";
        format!("{header}language = \"en\"\n{rights}{reader}{works}")
    };
    let snapshot = "snapshots = [[\"a\"]]";
    let papers = format!("{header}profile = \"document\"\n{rights}");
    let document = |own| {
        format!(
            "[[documents]]\nid = \"{own}\"\nkind = \"k\"\nversions = [{{ language = \"en\", {snapshot} }}]\n"
        )
    };
    let documents = |count| papers.clone() + &(0..count).map(document).collect::<String>();
    let letter = |own: usize| char::from(b'a' + (own % 26) as u8);
    let version = |own: usize| {
        let code: String = [1, 26, 676, 17_576]
            .map(|size| letter(own / size))
            .iter()
            .collect();
        format!("{{ language = \"en-{code}\", {snapshot} }},")
    };
    let versions = |count: usize| {
        let id = "i".repeat(count * 16);
        let versions: String = (0..count).map(version).collect();
        format!("{papers}[[documents]]\nid = \"{id}\"\nkind = \"k\"\nversions = [{versions}]\n")
    };
    let read = |text: &str| assert!(preview_of(text.as_bytes()).is_ok(), "{} bytes", text.len());
    grows_with_its_size("editions", 35_000, &|count| law(count, 1), &read);
    grows_with_its_size("laws", 12_000, &|count| law(1, count), &read);
    grows_with_its_size("documents", 40_000, &documents, &read);
    grows_with_its_size("versions of a long id", 60_000, &versions, &read);
}

#[test]
fn a_document_is_there_once_unless_its_editions_differ() {
    let documents = |all: &[(&str, &str)]| {
        let one = |(kind, edition): &(&str, &str)| {
            format!(
                "[[documents]]\nid = \"a\"\nkind = \"{kind}\"\n{edition}\n\
                 versions = [{{ language = \"en\", snapshots = [[\"a\"]] }}]\n"
            )
        };
        let documents: String = all.iter().map(one).collect();
        preview_of(
            format!(
                "[package]\nname = \"tide\"\nversion = \"0.1.0\"\njurisdiction = \"xx\"\nregister = \"R\"\n\
                 profile = \"document\"\n[rights]\nretain = \"unknown\"\nredistribute = \"unknown\"\n\
                 attribution = \"unknown\"\n{documents}"
            )
            .as_bytes(),
        )
    };
    let (none, first, second) = ("", "edition = \"1\"", "edition = \"2\"");
    for (all, fits) in [
        (vec![("k", first), ("k", second)], true),
        (vec![("k", none), ("other", none)], true),
        (vec![("k", first), ("other", first)], true),
        (vec![("k", none), ("k", none)], false),
        (vec![("k", first), ("k", second), ("k", first)], false),
        (vec![("k", none), ("k", first)], false),
        (vec![("k", first), ("k", none)], false),
    ] {
        let said = documents(&all);
        assert_eq!(said.is_ok(), fits, "{all:?}");
        if let Err(problem) = said {
            assert!(problem.line().contains("\"wrong_contents\""), "{all:?}");
        }
    }
}

#[test]
fn a_language_code_has_at_most_35_characters() {
    for (length, fits) in [(35, true), (36, false)] {
        let code = format!("en-{}", "a".repeat(length - 3));
        assert_eq!(crate::records::is_language(&code), fits, "{code}");
    }
}

/// A disk takes no file with a name of more than 255 bytes, and the package adds to it.
#[test]
fn a_name_in_a_path_has_at_most_200_bytes() {
    for (key, old) in [("work", "work = \"TIDE\""), ("edition", "edition = \"A\"")] {
        for (name, fits) in [("é".repeat(100), true), ("é".repeat(100) + "x", false)] {
            let root = law().write("");
            swap(&root, "Source.toml", old, &format!("{key} = \"{name}\""));
            let said = preview(&root);
            fs::remove_dir_all(&root).unwrap();
            assert_eq!(said.is_ok(), fits, "{key}: {said:?}");
            if let Err(problem) = said {
                assert!(
                    problem.contains(&format!("'{key}' can't be longer than 200 bytes")),
                    "{problem}"
                );
            }
        }
    }
}

/// A language can stand beside one that shares its letters, and never beside a variant of itself.
#[test]
fn two_versions_never_answer_for_the_same_language() {
    let plain = |code: &str| format!("{{ language = \"{code}\", snapshots = [[\"a\"]] }}");
    let drawn = |code: &str, rendition: &str| {
        format!("{{ language = \"{code}\", rendition = \"{rendition}\", snapshots = [[\"a\"]] }}")
    };
    for (first, second, fits) in [
        (plain("en"), plain("nl"), true),
        (plain("en-GB"), plain("en-US"), true),
        (plain("en-GB"), plain("en-GBX"), true),
        (plain("en"), plain("en-GB"), false),
        (plain("en"), plain("en-GB-oed"), false),
        (plain("en-GB"), plain("en-gb"), false),
        (plain("en"), plain("en"), false),
        (drawn("en", "xml"), plain("en"), false),
        (drawn("en", "xml"), drawn("en", "xml"), false),
        (drawn("en", "xml"), drawn("en", "pdf"), true),
        (drawn("en-GB", "xml"), drawn("en-gb", "pdf"), false),
        (drawn("en", "xml"), drawn("en-GB", "pdf"), false),
    ] {
        for versions in [[&first, &second], [&second, &first]] {
            let text = format!(
                "[package]\nname = \"tide\"\nversion = \"0.1.0\"\nprofile = \"document\"\njurisdiction = \"xx\"\n\
                 register = \"R\"\n[rights]\nretain = \"unknown\"\nredistribute = \"unknown\"\nattribution = \"unknown\"\n\
                 [[documents]]\nid = \"1\"\nkind = \"k\"\nversions = [{}, {}]\n",
                versions[0], versions[1]
            );
            assert_eq!(preview_of(text.as_bytes()).is_ok(), fits, "{versions:?}");
        }
    }
}

#[test]
fn a_file_over_four_mebibytes_is_not_read() {
    for (size, code) in [(4 << 20, "wrong_contents"), ((4 << 20) + 1, "too_large")] {
        let said = preview_of(&vec![b'\n'; size]).unwrap_err();
        let errors = said.get("errors").unwrap().array().unwrap();
        let own = errors[0].get("code").and_then(Value::text).unwrap();
        assert_eq!(own == "too_large", code == "too_large", "{size}: {own}");
    }
}

#[test]
fn a_value_of_another_kind_is_refused_wherever_it_stands() {
    let whole = "file = {path = \"a\", size = \"1\", sha256 = \"b\"}";
    let observed =
        format!("[[works]]\n[[works.editions]]\n[[works.editions.observations]]\n{whole}");
    let programs = "[reader.programs]\nedition = [\"a\", 1]".to_string();
    let twice = "[reader]\narticle_looks_like = [\"9\", 9]".to_string();
    for (text, field) in [
        (
            observed.clone(),
            "works[].editions[].observations[].file.size",
        ),
        (
            observed.replace("\"1\"", "-1"),
            "works[].editions[].observations[].file.size",
        ),
        (
            observed.replace("\"1\"", "1.5"),
            "works[].editions[].observations[].file.size",
        ),
        (programs, "reader.programs.edition"),
        (twice, "reader.article_looks_like"),
        (
            "[[link_sets]]\nsnapshots = [\"a\"]".into(),
            "link_sets[].snapshots",
        ),
        (
            "[[link_sets]]\nsnapshots = [[\"a\", 1]]".into(),
            "link_sets[].snapshots",
        ),
    ] {
        let said = preview_of(text.as_bytes()).unwrap_err().line();
        assert!(
            said.contains("wrong_type") && said.contains(&format!("{field:?}")),
            "{text}: {said}"
        );
    }
}

#[test]
fn a_folder_without_a_manifest_and_one_inside_another_member_are_named() {
    let workspace = Workspace::new(&["packages/en", "packages/pt"]);
    fs::remove_file(workspace.0.join("Source.toml")).unwrap();
    let problem = preview(&workspace.0).unwrap_err();
    assert!(
        problem.starts_with("missing_file\tSource.toml\t"),
        "{problem}"
    );
    for members in [
        ["packages/en", "packages/en/more"],
        ["packages/en/more", "packages/en"],
    ] {
        let workspace = Workspace::new(&members);
        let packages = workspace.0.join("packages");
        fs::rename(packages.join("pt"), packages.join("en/more")).unwrap();
        let problem = preview(&workspace.0).unwrap_err();
        let start = format!(
            "wrong_member\t{}\tone of it and {} lies inside the other",
            members[1], members[0]
        );
        assert!(problem.starts_with(&start), "{problem}");
    }
    let workspace = Workspace::new(&["packages/en", "packages/en-gb"]);
    let packages = workspace.0.join("packages");
    fs::rename(packages.join("pt"), packages.join("en-gb")).unwrap();
    preview(&workspace.0).unwrap();
}

#[test]
fn a_case_takes_a_paragraph_as_text_or_none() {
    let day = |paragraph: &'static str| {
        one_day(&[], move |root, _| {
            swap(root, "tests/cases.toml", "paragraph = \"1\"", paragraph)
        })
    };
    assert!(day("paragraph = \"1\"").is_ok());
    for wrong in ["paragraph = 1", "paragraph = true", "paragraph = [\"1\"]"] {
        let problem = day(wrong).unwrap_err();
        assert!(
            problem.contains("'paragraph' isn't a text"),
            "{wrong}: {problem}"
        );
    }
}

#[test]
fn a_wrong_key_in_the_record_names_that_file() {
    let problem = one_day(&["check-inputs"], |root, _| {
        let path = root.join("inputs/retrieval.toml");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(path, format!("filez = 1\n{text}")).unwrap();
    });
    let problem = problem.unwrap_err();
    assert!(
        problem.contains("inputs/retrieval.toml") && !problem.contains("Source.toml"),
        "{problem}"
    );
}

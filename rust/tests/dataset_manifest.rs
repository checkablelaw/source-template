use checkable_source::Value;
use std::{fs, path::PathBuf, process::Command};

const ROOT: &str = r#"datasets = ["examplia"]
[package]
jurisdiction = "xx"
register = "EXAMPLIA"
language = "en"
[rights]
retain = "permitted"
redistribute = "permitted"
attribution = "permitted"
[reader]
article_looks_like = ["9a"]
"#;
const LOCAL: &str = "works = []\n[package]\nname = 'examplia'\nversion = '0.1.0'\n";
const FILE: &str = "datasets/examplia/Dataset.toml";

#[test]
fn stdin_resolves_only_the_supplied_declarations() {
    use std::{io::Write, process::Stdio};
    let source = Source::new("stdin");
    let run = |data: &str, success: bool| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_checkable-source"))
            .current_dir(&source.0)
            .args(["manifest", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(data.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(if success { 0 } else { 1 }),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        Value::parse(&out.stdout).unwrap()
    };
    let envelope = |files: Value| {
        Value::Object(vec![("format".into(), 1.into()), ("files".into(), files)]).line()
    };
    let mut files = Value::Object(vec![("Source.toml".into(), ROOT.into())]);
    let missing = run(&envelope(files.clone()), false);
    let error = &missing.get("errors").unwrap().array().unwrap()[0];
    assert_eq!(error.get("file"), Some(&FILE.into()));
    assert_eq!(error.get("code"), Some(&"missing_file".into()));
    files.set(FILE, LOCAL.into());
    files.set("datasets/other/Dataset.toml", "ignored".into());
    assert_eq!(
        run(&envelope(files.clone()), true),
        source.manifest().unwrap()
    );
    files.set(FILE, "# note\ninvalid = [".into());
    let invalid = run(&envelope(files.clone()), false);
    let error = &invalid.get("errors").unwrap().array().unwrap()[0];
    assert_eq!(error.get("file"), Some(&FILE.into()));
    assert_eq!(error.get("line"), Some(&2.into()));
    files.set(FILE, LOCAL.into());
    for bad in [
        "datasets/../Dataset.toml",
        "datasets/a/b/Dataset.toml",
        "/Source.toml",
        "Source.lock",
    ] {
        let mut wrong = files.clone();
        wrong.set(bad, "".into());
        run(&envelope(wrong), false);
    }
    files.set(
        "datasets/other/Dataset.toml",
        " ".repeat((4 << 20) + 1).into(),
    );
    run(&envelope(files), false);
    run(&format!("{{{}", " ".repeat(16 << 20)), false);
}

struct Source(PathBuf);

impl Source {
    fn new(test: &str) -> Self {
        let root = std::env::temp_dir().join(format!("dataset-{test}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let source = Source(root);
        source.write("Source.toml", ROOT);
        source.write(FILE, LOCAL);
        source
    }

    fn write(&self, name: &str, data: &str) {
        let file = self.0.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, data).unwrap();
    }

    fn manifest(&self) -> Result<Value, String> {
        let output = Command::new(env!("CARGO_BIN_EXE_checkable-source"))
            .current_dir(&self.0)
            .arg("manifest")
            .output()
            .unwrap();
        if !output.status.success() {
            assert!(output.stdout.is_empty());
            return Err(String::from_utf8(output.stderr).unwrap());
        }
        Ok(Value::parse(&output.stdout).unwrap())
    }

    fn packages(&self) -> Vec<Value> {
        let manifest = self.manifest().unwrap();
        assert_eq!(manifest.get("format"), Some(&1.into()));
        assert_eq!(manifest.get("workspace"), Some(&true.into()));
        manifest.get("packages").unwrap().array().unwrap().to_vec()
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn ordered_resolved_declarations_have_independent_digests() {
    let source = Source::new("ordered");
    let first = source.packages();
    assert_eq!(first.len(), 1);
    let pkg = &first[0];
    assert_eq!(pkg.get("path"), Some(&"datasets/examplia".into()));
    assert_eq!(pkg.get("dataset"), Some(&"examplia".into()));
    assert_eq!(pkg.get("register"), Some(&"EXAMPLIA".into()));
    assert_eq!(
        pkg.get("maker_paths").unwrap().get("dataset"),
        Some(&FILE.into())
    );
    assert_eq!(
        pkg.get("package_paths").unwrap().get("manifest"),
        Some(&"source.json".into())
    );
    let hash = pkg.get("reader_sha256").unwrap().text().unwrap();
    assert_eq!(hash.len(), 64);
    assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));

    let both = ROOT.replace("[\"examplia\"]", "['other', 'examplia']");
    source.write("Source.toml", &both);
    let other = LOCAL.replace("examplia", "other");
    source.write("datasets/other/Dataset.toml", &other);
    let pair = source.packages();
    assert_eq!(pair[0].get("dataset"), Some(&"other".into()));
    assert_eq!(&pair[1], pkg);
    source.write(
        "datasets/other/Dataset.toml",
        &other.replace("0.1.0", "0.2.0"),
    );
    let changed = source.packages();
    assert_ne!(
        changed[0].get("reader_sha256"),
        pair[0].get("reader_sha256")
    );
    assert_eq!(&changed[1], pkg);
    source.write("Source.toml", &both.replace("9a", "99"));
    for (before, after) in changed.iter().zip(source.packages()) {
        assert_ne!(before.get("reader_sha256"), after.get("reader_sha256"));
    }

    let (root, fields) = ROOT.split_once("[package]").unwrap();
    source.write("Source.toml", root);
    source.write(
        FILE,
        &format!(
            "{LOCAL}{}",
            fields.replace("jurisdiction = \"xx\"", "# moved\njurisdiction='xx'")
        ),
    );
    assert_eq!(source.packages(), first);
}

#[test]
fn legacy_previews_keep_their_shape_and_resolved_fields() {
    let source = Source::new("legacy");
    let mut resolved = source.packages().remove(0);
    let (shared, reader) = ROOT.split_once("[reader]").unwrap();
    source.write("Source.toml", shared);
    source.write(FILE, &format!("{LOCAL}[reader]{reader}"));
    assert_eq!(source.packages(), [resolved.clone()]);

    let (_, fields) = ROOT.split_once("[package]").unwrap();
    let standalone = format!("{LOCAL}{fields}");
    source.write("Source.toml", &standalone);
    let single = source.manifest().unwrap();
    assert_eq!(single.get("workspace"), Some(&false.into()));
    let Value::Object(fields) = &mut resolved else {
        panic!()
    };
    fields.retain(|(key, _)| {
        !matches!(
            key.as_str(),
            "dataset" | "reader_sha256" | "maker_paths" | "package_paths"
        )
    });
    resolved.set("path", ".".into());
    assert_eq!(
        single.get("packages").unwrap().array().unwrap(),
        std::slice::from_ref(&resolved)
    );
    source.write("Source.toml", "[workspace]\nmembers = ['one']");
    source.write("one/Source.toml", &standalone);
    resolved.set("path", "one".into());
    assert_eq!(source.packages(), [resolved]);
}

#[test]
fn commands_point_to_the_dataset_for_package_settings() {
    let source = Source::new("location");
    let out = Command::new(env!("CARGO_BIN_EXE_checkable-source"))
        .current_dir(&source.0)
        .arg("check-inputs")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("datasets/<name>"),
        "{out:?}"
    );
    source.write(FILE, &LOCAL.replace("version = '0.1.0'", ""));
    let error = source.manifest().unwrap_err();
    assert!(
        error.contains(FILE) && error.contains("version") && !error.contains("Source.toml"),
        "{error}"
    );
}

#[test]
fn no_shadowing_omissions_or_unsafe_names() {
    let source = Source::new("invalid");
    for bad in [
        format!("{LOCAL}language='en'"),
        format!("{LOCAL}language='nl'"),
        format!("{LOCAL}[reader]"),
        format!("{LOCAL}[rights]\nretain='permitted'"),
        LOCAL.replace("examplia", "other"),
        LOCAL.replace("version = '0.1.0'", ""),
        LOCAL.replace("works = []", ""),
        LOCAL.replace("works = []", "works = 42"),
    ] {
        source.write(FILE, &bad);
        assert!(source.manifest().unwrap_err().contains(FILE), "{bad}");
    }
    source.write(FILE, LOCAL);
    for bad in [
        ROOT.replace("[\"examplia\"]", "[]"),
        ROOT.replace("[\"examplia\"]", "['examplia','examplia']"),
        ROOT.replace("examplia", "../examplia"),
        ROOT.replace("examplia", "one/two"),
        ROOT.replace("examplia", "missing"),
        ROOT.replace("[package]", "[package]\nversion='0.1.0'"),
        format!("generate_provenance = true\n{ROOT}"),
        ROOT.split_once("[reader]").unwrap().0.into(),
        ROOT.replace("retain = \"permitted\"", ""),
    ] {
        source.write("Source.toml", &bad);
        assert!(source.manifest().is_err(), "{bad}");
    }
}

#[cfg(unix)]
#[test]
fn refuses_links_at_every_level() {
    use std::os::unix::fs::symlink;
    let source = Source::new("links");
    for name in ["Source.toml", "datasets", "datasets/examplia", FILE] {
        let path = source.0.join(name);
        let moved = source.0.join("moved");
        fs::rename(&path, &moved).unwrap();
        symlink(&moved, &path).unwrap();
        assert!(source.manifest().is_err(), "{name}");
        fs::remove_file(&path).unwrap();
        fs::rename(&moved, &path).unwrap();
    }
}

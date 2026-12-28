use checkable_source::{Json, JsonKind};
use std::{fs, path::Path, process::Command};

#[test]
fn diagnostics_are_separate_from_the_verdict_and_the_package() {
    let root = std::env::temp_dir().join(format!("diagnostics-{}", std::process::id()));
    let template = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let law = "inputs/EX-LANTERN";
    fs::create_dir_all(root.join(law)).unwrap();
    fs::create_dir_all(root.join("tests")).unwrap();
    for path in [
        "Source.toml",
        "tests/cases.toml",
        "outline.json",
        "inputs/PROVENANCE.md",
        "inputs/retrieval.toml",
    ] {
        fs::copy(template.join(path), root.join(path)).unwrap();
    }
    for file in fs::read_dir(template.join(law)).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), root.join(law).join(file.file_name())).unwrap();
    }
    let report = root.join("report.json");
    let run = |args: &[&str], target: &Path| {
        Command::new(env!("CARGO_BIN_EXE_checkable-source"))
            .current_dir(&root)
            .env("CHECKABLE_DIAGNOSTICS", target)
            .args(args)
            .output()
            .unwrap()
    };
    let check = |args: &[&str], exit, expected: &[(&str, &str, &str)]| {
        let output = run(args, &report);
        assert_eq!(output.status.code(), Some(exit));
        let json = Json::parse(&fs::read(&report).unwrap()).unwrap();
        fs::remove_file(&report).unwrap();
        assert_eq!(
            json.get("version").unwrap().kind,
            JsonKind::Number("1".into())
        );
        let rows = json.get("diagnostics").unwrap().items();
        assert_eq!(rows.len(), expected.len());
        for (row, &(severity, code, path)) in rows.iter().zip(expected) {
            let field = |key| row.get(key).unwrap().text().unwrap();
            assert_eq!(
                (
                    field("severity"),
                    field("code"),
                    row.get("path").and_then(Json::text).unwrap_or_default()
                ),
                (severity, code, path)
            );
            assert!(!field("message").is_empty());
            if severity == "warning" {
                let stream = if exit == 0 {
                    &output.stdout
                } else {
                    &output.stderr
                };
                assert!(
                    String::from_utf8_lossy(stream)
                        .lines()
                        .any(|line| line == field("message"))
                );
            }
        }
        output
    };
    let warning = (
        "warning",
        "edition_not_read",
        "inputs/EX-LANTERN/EX-LANTERN_2023-01-01.pdf",
    );
    let build = &["build-package", "out"];
    let plain = Command::new(env!("CARGO_BIN_EXE_checkable-source"))
        .current_dir(&root)
        .env_remove("CHECKABLE_DIAGNOSTICS")
        .args(build)
        .output()
        .unwrap();
    let out = root.join("out");
    let manifest = fs::read(out.join("source.json")).unwrap();
    fs::remove_dir_all(&out).unwrap();
    let reported = check(
        build,
        0,
        &[
            ("warning", "no_check_of_its_own", ""),
            warning,
            ("warning", "first_day_not_compared_with_the_file", ""),
            ("warning", "days_rest_on_your_statement", ""),
            (
                "warning",
                "absence_rests_on_parts_without_law",
                "inputs/EX-LANTERN/EX-LANTERN_2024-01-01.xml",
            ),
        ],
    );
    assert_eq!(reported, plain);
    assert_eq!(fs::read(out.join("source.json")).unwrap(), manifest);
    check(
        build,
        1,
        &[
            ("error", "output_not_empty", out.to_str().unwrap()),
            warning,
        ],
    );
    let path = "inputs/EX-LANTERN/EX-LANTERN_2024-01-01.xml";
    fs::write(root.join(path), b"changed").unwrap();
    check(
        &["check-inputs"],
        1,
        &[
            ("error", "own_digest_mismatch", path),
            ("error", "publisher_digest_mismatch", path),
        ],
    );
    let original = fs::read(out.join("source.json")).unwrap();
    run(build, &out.join("source.json"));
    assert_eq!(fs::read(out.join("source.json")).unwrap(), original);
    run(build, Path::new("report.json"));
    assert!(!report.exists());
    fs::remove_dir_all(root).unwrap();
}

//! `CHECKABLE_RUN_WITH`: another program around every program that `[reader.programs]` names.

use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn the_program_around_gets_the_whole_command_and_the_files_stay_as_they_are() {
    let template = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let root = std::env::temp_dir().join(format!("run-with-{}", std::process::id()));
    let law = "inputs/EX-LANTERN";
    fs::create_dir_all(root.join(law)).unwrap();
    fs::create_dir_all(root.join("tests")).unwrap();
    let files = [
        "tests/cases.toml",
        "outline.json",
        "inputs/PROVENANCE.md",
        "inputs/retrieval.toml",
    ];
    let editions = fs::read_dir(template.join(law)).unwrap();
    let editions =
        editions.map(|file| format!("{law}/{}", file.unwrap().file_name().to_str().unwrap()));
    for file in files.map(String::from).into_iter().chain(editions) {
        fs::copy(template.join(&file), root.join(&file)).unwrap();
    }
    let source = fs::read_to_string(template.join("Source.toml")).unwrap();
    let programs = "\n[reader.programs]\ninputs = [\"sh\", \"own.sh\"]\n";
    fs::write(root.join("Source.toml"), source + programs).unwrap();
    fs::write(
        root.join("own.sh"),
        "cat > seen\necho '{\"accepted\": true}'\n",
    )
    .unwrap();
    fs::write(
        root.join("around"),
        "#!/bin/sh\necho \"$@\" >> asked\nexec \"$@\"\n",
    )
    .unwrap();
    fs::write(root.join("refuses"), "#!/bin/sh\nexit 1\n").unwrap();
    for script in ["around", "refuses"] {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root.join(script), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let run = |around: &str| {
        let mut core = Command::new(env!("CARGO_BIN_EXE_checkable-source"));
        let core = core.arg("check-inputs").current_dir(&root);
        core.env("CHECKABLE_RUN_WITH", around).output().unwrap()
    };

    let done = run(root.join("around").to_str().unwrap());
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    assert_eq!(
        fs::read_to_string(root.join("asked")).unwrap(),
        "sh own.sh inputs\n"
    );
    let seen = fs::read(root.join("seen")).unwrap();
    assert!(String::from_utf8_lossy(&seen).contains(programs));

    // Without the program around it, nothing of the maker's may run.
    fs::remove_file(root.join("seen")).unwrap();
    let refuses = root.join("refuses");
    for around in [refuses.to_str().unwrap(), "/nowhere", "", "./around"] {
        assert!(!run(around).status.success(), "{around}");
        assert!(!root.join("seen").exists(), "{around}");
    }
    fs::remove_dir_all(&root).unwrap();
}

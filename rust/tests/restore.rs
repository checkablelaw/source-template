use checkable_source::{Value, sha256};
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn document_selection_precedes_download_and_checks_both_files_before_writing() {
    let root = std::env::temp_dir().join(format!("selection-{}", std::process::id()));
    fs::create_dir_all(root.join("inputs")).unwrap();
    let source = |id: &str| {
        fs::write(root.join("Source.toml"), format!(r#"
package = {{name='kites',version='0.1.0',profile='document',jurisdiction='xx',register='KITES'}}
rights = {{retain='unknown',redistribute='unknown',attribution='unknown'}}
documents = [{{id='{id}',kind='notice',versions=[{{language='nl',rendition='xml',snapshots=[['inputs/a.xml','inputs/b.xml']]}}]}}]
[reader.document]
metadata='facts/meta'
embedded=['paper/meta']
id='key'
kind='type'
scheme='category'
kinds=['notice']
language='lang'
published_on='day'
text=['paper/body']
other=['nr']
passage=[{{path='paper/body/art',number='nr'}}]
[reader.document.refuse]
ids=['X-12']
title='heading'
title_phrases=['private name']
"#)).unwrap()
    };
    let run = |args: &[&str], data: &[u8]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_checkable-source"))
            .current_dir(&root)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(data).unwrap();
        child.wait_with_output().unwrap()
    };
    let plan = ["restore-plan", "--json"];
    let build = ["build-package", "out"];
    for id in ["X-12", "X-12-n1", "X-12-b1"] {
        source(id);
        for args in [&plan[..], &build, &["check-inputs"]] {
            let out = run(args, b"");
            assert!(
                String::from_utf8_lossy(&out.stderr)
                    .contains(&format!("document_refused\t{id}\tid")),
                "{out:?}"
            );
        }
    }
    let good = "<meta name='heading' content='Lanterns'/>";
    let bad = "<meta name='heading' content='A prIVate&#10;  NaMeS list'/>";
    for (a, b, reason) in [
        (good, "", ""),
        ("", good, ""),
        (good, bad, "title"),
        (bad, good, "title"),
        ("", "", "missing_title"),
    ] {
        let mut rows = String::new();
        let mut stream = String::new();
        let files = [
            (
                "inputs/a.xml",
                format!(
                    "<facts><meta name='key' content='X-120'/><meta name='type' content='notice' scheme='category'/><meta name='lang' content='nl'/><meta name='day' content='2099-01-01'/>{a}</facts>"
                ),
            ),
            (
                "inputs/b.xml",
                format!(
                    "<paper><meta name='key' content='X-120'/>{b}<body><art><nr>1</nr>private name</art></body></paper>"
                ),
            ),
        ];
        for (path, xml) in &files {
            rows.push_str(&format!("[[files]]\npath='{path}'\nurl='https://example.invalid/{path}'\nretrieved_at='2026-01-01T00:00:00Z'\nbytes={}\nsha256='{}'\n",xml.len(),sha256(xml.as_bytes())));
            stream.push_str(&format!("{}\t{path}\n{xml}", xml.len()));
        }
        fs::write(root.join("inputs/retrieval.toml"), rows).unwrap();
        for id in ["X-11", "x-12", "X-120"] {
            source(id);
            let out = run(&plan, b"");
            assert!(out.status.success(), "{out:?}");
            let json = Value::parse(&out.stdout).unwrap();
            assert_eq!(json.get("format").unwrap().offset(), Some(2));
            assert_eq!(json.get("check_documents"), Some(&Value::Bool(true)));
        }
        let check = |args: &[&str], bytes: &[u8]| {
            let out = run(args, bytes);
            assert_eq!(out.status.success(), reason.is_empty(), "{out:?}");
            if !reason.is_empty() {
                let err = String::from_utf8(out.stderr).unwrap();
                assert!(
                    err.contains(&format!("document_refused\tX-120\t{reason}")),
                    "{err}"
                );
                assert!(!err.contains("NaMeS"));
            }
        };
        check(&["restore-check"], stream.as_bytes());
        let record = root.join("inputs/retrieval.toml");
        let saved = fs::read_to_string(&record).unwrap();
        if reason.is_empty() {
            for (index, from, to, refusal) in [
                (1, "body", "else", ""),
                (1, "body", "else", "file_names_another_document"),
                (0, "notice", "banned", "document kind not allowed"),
            ] {
                let (path, xml) = &files[index];
                let mut changed = xml.replace(from, to);
                if refusal == "file_names_another_document" {
                    changed = changed.replace("X-120", "X-121");
                }
                fs::write(
                    &record,
                    saved.replace(&sha256(xml.as_bytes()), &sha256(changed.as_bytes())),
                )
                .unwrap();
                let out = run(&["restore-check"], stream.replace(xml, &changed).as_bytes());
                assert_eq!(out.status.success(), refusal.is_empty(), "{out:?}");
                if !refusal.is_empty() {
                    let error = String::from_utf8_lossy(&out.stderr);
                    assert!(error.contains(path) && error.contains(refusal), "{error}");
                    for (name, original) in &files {
                        fs::write(
                            root.join(name),
                            if name == path { &changed } else { original },
                        )
                        .unwrap();
                    }
                    let out = run(&["check-inputs"], b"");
                    assert!(
                        !out.status.success()
                            && String::from_utf8_lossy(&out.stderr).contains(refusal),
                        "{out:?}"
                    );
                    for (name, _) in &files {
                        fs::remove_file(root.join(name)).unwrap();
                    }
                }
            }
            for (path, xml) in &files {
                let wrong = xml.replace("X-120", "X-121");
                fs::write(
                    &record,
                    saved.replace(&sha256(xml.as_bytes()), &sha256(wrong.as_bytes())),
                )
                .unwrap();
                let changed = stream.replace(xml, &wrong);
                let out = run(&["restore-check"], changed.as_bytes());
                assert!(!out.status.success(), "{path}");
                assert!(
                    String::from_utf8_lossy(&out.stderr)
                        .contains(&format!("file_names_another_document\t{path}")),
                    "{out:?}"
                );
            }
        }
        fs::write(&record, format!("{saved}[[files]]\npath='inputs/extra.xml'\nurl='https://example.invalid/extra.xml'\nretrieved_at='2026-01-01T00:00:00Z'\nbytes=4\nsha256='{}'\n",sha256(b"<a/>"))).unwrap();
        assert!(String::from_utf8_lossy(&run(&plan, b"").stderr).contains("file_in_no_document"));
        fs::write(record, saved).unwrap();
        assert!(
            !run(
                &["restore-check"],
                stream.replace("private name", "private game").as_bytes()
            )
            .status
            .success()
        );
        for (path, xml) in &files {
            assert!(!root.join(path).exists());
            fs::write(root.join(path), xml).unwrap();
        }
        check(&["restore-check"], b"");
        check(&["check-inputs"], b"");
        if !reason.is_empty() {
            check(&build, b"");
        }
        assert!(!root.join("out").exists());
        for (path, _) in files {
            fs::remove_file(root.join(path)).unwrap();
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn restore_only_missing_recorded_xml() {
    let root = std::env::temp_dir().join(format!("restore-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("inputs")).unwrap();
    fs::write(root.join("Source.toml"), include_str!("../../Source.toml")).unwrap();
    let id = "inputs/act/manifest.xml";
    let record = |name: &str| {
        fs::write(root.join("inputs/retrieval.toml"), format!(
        "[[files]]\npath = '{name}'\nurl = 'https://example.invalid/a.xml'\nretrieved_at = '2026-01-01T00:00:00Z'\nbytes = 4\nsha256 = '{}'\n", sha256(b"<a/>")
    )).unwrap()
    };
    let run = |args: &[&str], data: &[u8]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_checkable-source"))
            .current_dir(&root)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(data).unwrap();
        child.wait_with_output().unwrap()
    };
    let plan = || run(&["restore-plan", "--json"], b"");
    let put = |data: &[u8]| run(&["restore-verify", "--id", id], data);
    for name in [
        "inputs/../outside.xml",
        "inputs/.git/config.xml",
        "inputs/a\\b.xml",
        "inputs/a.txt",
    ] {
        record(name);
        assert!(!plan().status.success());
    }
    record(id);
    let answer = plan();
    assert!(answer.status.success(), "{answer:?}");
    let path = root.join("inputs/retrieval.toml");
    let dated = fs::read_to_string(&path).unwrap();
    fs::write(&path, dated.replace("2026-01-01T00:00:00Z", "invalid")).unwrap();
    assert!(!plan().status.success());
    let undated = dated.replace("retrieved_at = '2026-01-01T00:00:00Z'\n", "");
    fs::write(&path, &undated).unwrap();
    let without_time = plan();
    assert!(without_time.status.success(), "{without_time:?}");
    assert_eq!(without_time.stdout, answer.stdout);
    let json = Value::parse(&answer.stdout).unwrap();
    let missing = json.get("missing").unwrap().array().unwrap();
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].get("id").unwrap().text(), Some(id));
    assert!(
        run(&["restore-verify", "--id", id, "--check"], b"<a/>")
            .status
            .success()
    );
    assert!(!root.join(id).exists());
    for wrong in [b"<b/>".as_slice(), b"<a/>\n", b"<a"] {
        assert!(!put(wrong).status.success());
        assert!(!root.join(id).exists());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&root, root.join("inputs/act")).unwrap();
        assert!(!put(b"<a/>").status.success());
        assert!(!root.join("manifest.xml").exists());
        fs::remove_file(root.join("inputs/act")).unwrap();
    }
    assert!(put(b"<a/>").status.success());
    assert_eq!(fs::read(root.join(id)).unwrap(), b"<a/>");
    assert_eq!(fs::read_to_string(&path).unwrap(), undated);
    assert!(!put(b"<a/>").status.success());
    let complete = Value::parse(&plan().stdout).unwrap();
    assert!(complete.get("missing").unwrap().array().unwrap().is_empty());
    fs::write(root.join(id), b"<b/>").unwrap();
    assert!(!plan().status.success());
    assert!(!put(b"<a/>").status.success());
    assert_eq!(fs::read(root.join(id)).unwrap(), b"<b/>");
    fs::remove_dir_all(root).unwrap();
}

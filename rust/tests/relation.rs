use checkable_source::{Value, sha256};
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn described_links_check_every_set_before_restore_or_build() {
    let root = std::env::temp_dir().join(format!("relations-{}", std::process::id()));
    fs::create_dir_all(root.join("inputs")).unwrap();
    fs::create_dir_all(root.join("tests")).unwrap();
    let source = r#"
package = {name='links',version='0.1.0',profile='relation',jurisdiction='xx',register='KITES'}
rights = {retain='unknown',redistribute='unknown',attribution='unknown'}
link_sets = [
 {id='99001',kind='set',register='KITES',snapshots=[['inputs/a.json']]},
 {id='99002',kind='set',register='KITES',snapshots=[['inputs/b.json']]}
]
[reader.relation]
format='odata'
context='https://example.invalid/$metadata#Sheets'
number='Number'
kind='Type'
part='Part'
removed='Removed'
parents='Folders'
suffix='Suffix'
children='Cases'
decisions='Votes'
id='Id'
status='Status'
accepted='Final'
prefix='paper-'
"#;
    fs::write(root.join("Source.toml"), source).unwrap();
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
    let mut cases = String::new();
    for (id, number) in [("A", 99001), ("B", 99002)] {
        cases.push_str(&format!(
            r#"
[[cases]]
title='document {id}'
id='{id}'
outcome='links'
from_here=[['{number}','memo','publisher'],['case-{id}','Cases','publisher']]
to_here=[]
[[cases]]
title='resolved {id}'
id='paper-{number}-7'
outcome='links'
from_here=[]
to_here=[['{id}','memo','publisher']]
"#
        ));
    }
    fs::write(root.join("tests/cases.toml"), cases).unwrap();
    for number in [99003, 99002] {
        let mut rows = String::new();
        let mut stream = String::new();
        let mut files = Vec::new();
        for (name, id, parent) in [("a", "A", 99001), ("b", "B", number)] {
            let data = format!(
                r#"{{"@odata.context":"https://example.invalid/$metadata#Sheets","value":[{{"Number":"{id}","Type":"memo","Part":7,"Removed":false,"Folders":[{{"Number":{parent},"Suffix":null,"Removed":false}}],"Cases":[{{"Number":"case-{id}","Type":"case","Removed":false,"Votes":[]}}]}}]}}"#
            );
            let path = format!("inputs/{name}.json");
            rows.push_str(&format!("[[files]]\npath='{path}'\nurl='https://example.invalid/{name}'\nretrieved_at='2026-01-01T00:00:00Z'\nbytes={}\nsha256='{}'\n",data.len(),sha256(data.as_bytes())));
            stream.push_str(&format!("{}\t{path}\n{data}", data.len()));
            files.push((path, data));
        }
        fs::write(root.join("inputs/retrieval.toml"), rows).unwrap();
        let plan = run(&["restore-plan", "--json"], b"");
        assert!(plan.status.success(), "{plan:?}");
        let json = Value::parse(&plan.stdout).unwrap();
        assert_eq!(json.get("format").unwrap().offset(), Some(3));
        assert_eq!(json.get("check_relations"), Some(&Value::Bool(true)));
        assert!(
            !run(&["restore-check"], &stream.as_bytes()[..stream.len() - 1])
                .status
                .success()
        );
        assert!(
            !run(
                &["restore-check"],
                stream.replace("memo", "note").as_bytes()
            )
            .status
            .success()
        );
        let good = number == 99002;
        let check = |args: &[&str], bytes: &[u8]| {
            let out = run(args, bytes);
            assert_eq!(out.status.success(), good, "{out:?}");
            if !good {
                assert!(
                    String::from_utf8_lossy(&out.stderr).contains("file_names_another_document"),
                    "{out:?}"
                );
            }
        };
        check(&["restore-check"], stream.as_bytes());
        for (path, data) in &files {
            assert!(!root.join(path).exists());
            let args = ["restore-verify", "--id", path];
            assert!(
                run(
                    &["restore-verify", "--id", path, "--check"],
                    data.as_bytes()
                )
                .status
                .success()
            );
            assert!(!root.join(path).exists());
            assert!(!run(&args, data.as_bytes()).status.success());
        }
        let place = ["restore-check", "--place"];
        let damaged = stream.replace("case-B", "case-X");
        let refusal = run(&place, damaged.as_bytes());
        assert!(!refusal.status.success());
        assert!(
            String::from_utf8_lossy(&refusal.stderr).contains("own_digest_mismatch\tinputs/b.json")
        );
        assert!(files.iter().all(|(path, _)| !root.join(path).exists()));
        check(&place, stream.as_bytes());
        for (path, data) in &files {
            if !good {
                assert!(!root.join(path).exists());
                fs::write(root.join(path), data).unwrap();
            }
            assert_eq!(fs::read_to_string(root.join(path)).unwrap(), *data);
        }
        check(&["restore-check"], b"");
        check(&["check-inputs"], b"");
        check(&["build-package", "out"], b"");
        assert_eq!(root.join("out/source.json").exists(), good);
        if good {
            let (path, original) = &files[1];
            let rows = root.join("inputs/retrieval.toml");
            let saved = fs::read_to_string(&rows).unwrap();
            let stamp =
                |data: &str| format!("bytes={}\nsha256='{}'", data.len(), sha256(data.as_bytes()));
            for reason in [
                "empty_link_set",
                "unusable_removed",
                "not_one_set",
                "unknown_member",
                "further_page",
            ] {
                let data = match reason {
                    "empty_link_set" => format!(
                        "{}[]}}",
                        original.split_once("\"value\":").unwrap().0.to_owned() + "\"value\":"
                    ),
                    "unusable_removed" => original.replace("\"Removed\":false", "\"Removed\":null"),
                    "not_one_set" => original.replace(
                        "\"Folders\":[",
                        r#""Folders":[{"Number":99003,"Removed":false,"Suffix":null},"#,
                    ),
                    "unknown_member" => original
                        .replace("\"Votes\":[]", "\"Votes\":[],\"Votes@odata.nextLink\":null"),
                    _ => original.replacen('{', "{\"@odata.nextLink\":null,", 1),
                };
                fs::write(&rows, saved.replace(&stamp(original), &stamp(&data))).unwrap();
                fs::write(root.join(path), data).unwrap();
                if reason == "further_page" {
                    assert!(run(&["check-inputs"], b"").status.success());
                    fs::write(
                        root.join("Source.toml"),
                        format!("{source}refuse_next_page=true\n"),
                    )
                    .unwrap();
                }
                for args in [
                    &["restore-check"][..],
                    &["check-inputs"],
                    &["build-package", "partial"],
                ] {
                    let result = run(args, b"");
                    assert!(
                        !result.status.success()
                            && String::from_utf8_lossy(&result.stderr).contains(reason),
                        "{result:?}"
                    );
                }
                assert!(!root.join("partial").exists());
            }
        }
        for (path, _) in files {
            fs::remove_file(root.join(path)).unwrap();
        }
    }
    fs::remove_dir_all(root).unwrap();
}

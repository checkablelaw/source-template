use crate::command::standard_input;
use crate::json::{Value, object};
use crate::source::{OUR_RECORDS, frozen_problems, one_line};
use crate::{Inputs, read_file};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

pub fn plan(root: &Path, check: bool) -> Result<String, String> {
    let settings = Inputs::settings(root)?;
    let manifest = settings.manifest()?;
    let selection = manifest.reader.as_ref().and_then(|v| v.get("document"));
    let (documents, lists) = if let Some(config) = selection {
        manifest.settings()?;
        let (documents, lists) =
            crate::records::load_contents(&manifest.facts, crate::records::Profile::Document)?;
        crate::document::check_ids(config, &documents)?;
        (documents, lists)
    } else {
        (Vec::new(), Vec::new())
    };
    let inputs = settings.snapshot()?;
    if selection.is_some() {
        crate::source::refuse(crate::records::Records::misplaced(
            &documents,
            &lists,
            inputs.recorded()?,
        ))?;
    }
    for (code, place) in frozen_problems(&inputs)? {
        if code != "missing_file" {
            return Err(format!("{code}\t{place}"));
        }
    }
    let mut missing = Vec::new();
    let mut incoming = std::collections::BTreeMap::new();
    let mut stream = io::stdin().lock();
    for (id, row) in inputs.recorded()? {
        if !inputs.present().contains(id) {
            let (size, item) = row.restore_item(id)?;
            if check {
                let header = format!("{size}\t{id}\n");
                let mut actual = vec![0; header.len()];
                if stream.read_exact(&mut actual).is_err() || actual != header.as_bytes() {
                    return Err(format!("restore-check expected {id} ({size} bytes)"));
                }
                let mut data = vec![0; size];
                if stream.read_exact(&mut data).is_err() || !row.matches(&data) {
                    return Err(format!("own_digest_mismatch\t{id}"));
                }
                incoming.insert(id.as_str(), data);
            }
            missing.push(item);
        }
    }
    if check {
        let config = selection.ok_or("restore-check requires document selection")?;
        if !matches!(stream.read(&mut [0]), Ok(0)) {
            return Err("unexpected data after the last file".into());
        }
        let file = |path: &str| {
            inputs
                .get(path)
                .or_else(|| incoming.get(path).map(Vec::as_slice))
        };
        crate::document::check_titles(config, &documents, file)?;
        for document in &documents {
            for path in document
                .versions
                .iter()
                .flat_map(|v| &v.snapshots)
                .flat_map(|s| &s.files)
            {
                let data = file(path).ok_or_else(|| format!("missing_file\t{path}"))?;
                let _reading = crate::document::read_for(config, data, Some(&document.id))
                    .map_err(|reason| format!("{}\t{path}", crate::source::one_line(&reason)))?;
            }
        }
        return Ok("checked documents".into());
    }
    // Old clients must stop rather than skip the package-wide check.
    let mut plan = object([
        (
            "format",
            Value::Number(if selection.is_some() { "2" } else { "1" }.into()),
        ),
        ("missing", Value::Array(missing)),
    ]);
    if selection.is_some() {
        plan.set("check_documents", Value::Bool(true));
    }
    Ok(plan.line())
}

pub fn verify(root: &Path, id: &str, check: bool) -> Result<String, String> {
    let inputs = Inputs::settings(root)?;
    let recorded = Inputs::parse_record(&read_file(root, &inputs.local_path(OUR_RECORDS[1]))?)?;
    let row = recorded
        .get(id)
        .ok_or_else(|| format!("unlisted_file\t{}", one_line(id)))?;
    let (size, _) = row.restore_item(id)?;
    let data = standard_input(size + 1)?;
    if !row.matches(&data) {
        return Err(format!(
            "own_digest_mismatch\t{id}: expected {size} bytes and SHA-256 {}. Supply the original bytes from an earlier package",
            row.sha256
        ));
    }
    if check {
        return Ok(format!("verified {id}"));
    }
    place(root, &inputs.local_path(id), &data).map_err(|error| format!("{id}: {error}"))?;
    Ok(format!("restored {id}"))
}

// Keep each parent open on Linux, so replacing it with a link cannot redirect the write.
fn place(root: &Path, id: &str, data: &[u8]) -> io::Result<()> {
    let mut folder = root.to_owned();
    #[cfg(target_os = "linux")]
    let mut parents = Vec::new();
    let mut parts = id.split('/');
    let name = parts.next_back().unwrap();
    for part in parts {
        folder.push(part);
        if let Err(error) = fs::create_dir(&folder) {
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error);
            }
        }
        if !folder.symlink_metadata()?.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
            // O_DIRECTORY | O_NOFOLLOW on the two Linux release targets.
            let parent = File::options()
                .read(true)
                .custom_flags(if cfg!(any(target_arch = "aarch64", target_arch = "arm")) {
                    0x4000 | 0x8000
                } else {
                    0o200000 | 0o400000
                })
                .open(&folder)?;
            folder = format!("/proc/self/fd/{}", parent.as_raw_fd()).into();
            parents.push(parent);
        }
    }
    let path = folder.join(name);
    let mut file = File::create_new(&path)?;
    file.write_all(data).inspect_err(|_| {
        let _ = fs::remove_file(&path);
    })
}

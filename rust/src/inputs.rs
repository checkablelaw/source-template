//! The bytes that one command works on.

use crate::Readers;
use crate::json::Value;
use crate::source::{OUR_RECORDS, Row, files_below, one_line, retrieval};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, Metadata};
use std::io::{Error, Read};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

pub type Bytes = Rc<Vec<u8>>;

const SETTINGS: [&str; 4] = ["facts.json", "cases.json", "outline.json", "reader.conf"];

/// A Source's files as they were when the command started. Each is read once and never again, so
/// the bytes that were checked are the bytes in the package, whatever happens on disk.
pub struct Inputs {
    root: PathBuf,
    files: BTreeMap<String, Result<Bytes, String>>,
    present: BTreeSet<String>,
    recorded: Result<BTreeMap<String, Row>, String>,
}

impl Inputs {
    /// Only the files beside `inputs/`.
    pub(crate) fn settings(root: &Path) -> Result<Self, String> {
        let mut files = BTreeMap::new();
        for name in SETTINGS {
            let data = read_file(root, name);
            // One that isn't there can be fine, but a link or a pipe never counts as absent.
            if data
                .as_ref()
                .is_err_and(|error| *error == not_regular(name))
            {
                return Err(not_regular(name));
            }
            files.insert(name.to_string(), data.map(Rc::new));
        }
        Ok(Inputs {
            root: root.into(),
            files,
            present: BTreeSet::new(),
            recorded: Err("inputs/ wasn't read".into()),
        })
    }

    /// The same settings with every recorded file, after the Source's own check of them.
    pub(crate) fn checked(&self, readers: &Readers) -> Result<Self, String> {
        let mut files = self.files.clone();
        let mut present = BTreeSet::new();
        files_below(&self.root, "inputs", &mut present)?;
        for name in OUR_RECORDS.iter().filter(|name| present.contains(**name)) {
            files.insert(name.to_string(), Ok(Rc::new(read_file(&self.root, name)?)));
        }
        let recorded = match files.get("inputs/RETRIEVAL.tsv") {
            Some(record) => record.clone().and_then(|record| retrieval(&record)),
            None => Err("inputs/RETRIEVAL.tsv isn't there".into()),
        };
        for path in recorded.iter().flat_map(BTreeMap::keys) {
            if present.contains(path) && !files.contains_key(path) {
                files.insert(path.clone(), Ok(Rc::new(read_file(&self.root, path)?)));
            }
        }
        let inputs = Inputs {
            root: self.root.clone(),
            files,
            present,
            recorded,
        };
        if let Some(check) = &readers.inputs {
            check(&inputs).map_err(|error| one_line(&error))?;
        }
        Ok(inputs)
    }

    /// One file by its path from the Source's folder, such as `facts.json` or `inputs/act.xml`.
    /// `None` when it isn't there, or when `inputs/RETRIEVAL.tsv` doesn't record it.
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        let data = self.files.get(path)?.as_ref().ok()?;
        Some(data)
    }

    /// Every file that `get` gives.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        let files = self.files.iter().filter(|(_, data)| data.is_ok());
        files.map(|(path, _)| path.as_str())
    }

    /// All of them in one stream: `<bytes>\t<path>\n` and then that many bytes, for each file. Text
    /// around the bytes, such as Base64, would cost a program in Rust a dependency.
    pub(crate) fn stream(&self) -> Vec<u8> {
        let mut all = Vec::new();
        for path in self.paths() {
            let data = self.get(path).unwrap_or_default();
            all.extend(format!("{}\t{path}\n", data.len()).into_bytes());
            all.extend(data);
        }
        all
    }

    pub(crate) fn bytes(&self, path: &str) -> Result<Bytes, String> {
        let missing = || format!("{}: isn't a recorded file", one_line(path));
        self.files.get(path).ok_or_else(missing)?.clone()
    }

    pub(crate) fn json(&self, name: &str) -> Result<Value, String> {
        Value::parse(&self.bytes(name)?).map_err(|problem| format!("{name}: {problem}"))
    }

    /// Every path below `inputs/`, recorded or not.
    pub(crate) fn present(&self) -> &BTreeSet<String> {
        &self.present
    }

    /// The rows of `inputs/RETRIEVAL.tsv` by path.
    pub(crate) fn recorded(&self) -> Result<&BTreeMap<String, Row>, String> {
        self.recorded.as_ref().map_err(String::clone)
    }
}

pub(crate) fn not_regular(name: &str) -> String {
    format!("not_a_regular_file\t{}", one_line(name))
}

/// The bytes of a regular file by its path below `folder`, such as `items/1`. A link, also in place
/// of a folder on the way, a named pipe or anything else is refused as `not_a_regular_file`, without
/// waiting. `folder` itself can be reached through a link.
pub fn read_file(folder: &Path, name: &str) -> Result<Vec<u8>, String> {
    let mut parts = Path::new(name).components();
    if !parts.all(|part| matches!(part, Component::Normal(_))) {
        return Err(format!("not_below_the_folder\t{}", one_line(name)));
    }
    read_regular(folder, Path::new(name), name)
}

/// The bytes of a file that someone names on the command line. Only the file itself can't be a link:
/// the way to it is theirs, and on macOS even `/tmp` is one.
pub(crate) fn read_path(root: &Path, path: &str) -> Result<Vec<u8>, String> {
    let whole = root.join(path);
    match (whole.parent(), whole.file_name()) {
        (Some(folder), Some(name)) => read_regular(folder, Path::new(name), path),
        _ => Err(not_regular(path)),
    }
}

/// Something else can take a file's place at any moment, so what was opened is what gets checked.
fn read_regular(root: &Path, name: &Path, shown: &str) -> Result<Vec<u8>, String> {
    let wrong = |error: Error| format!("{}: {error}", one_line(shown));
    let path = root.join(name);
    // `Path` drops the end of `act.xml/` and `act.xml/.`, which name a folder.
    let last = path.file_name().and_then(|last| last.to_str());
    if !last.is_some_and(|last| shown.ends_with(last)) {
        return Err(not_regular(shown));
    }
    let mut file = open(&path).map_err(|error| {
        // Such as a link to nothing, which would otherwise pass for a file that isn't there.
        let other = std::fs::symlink_metadata(&path).is_ok_and(|there| !there.is_file());
        if other {
            not_regular(shown)
        } else {
            wrong(error)
        }
    })?;
    let opened = file.metadata().map_err(wrong)?;
    let own = root.canonicalize().map_err(wrong)?.join(name);
    let linked = path.canonicalize().map_err(wrong)? != own;
    let there = std::fs::symlink_metadata(own).map_err(wrong)?;
    if linked || !opened.is_file() || !there.is_file() || !same_file(&opened, &there) {
        return Err(not_regular(shown));
    }
    let mut data = Vec::new();
    file.read_to_end(&mut data).map_err(wrong)?;
    Ok(data)
}

/// Doesn't wait for someone to write when it's a named pipe.
#[cfg(unix)]
fn open(path: &Path) -> Result<File, Error> {
    use std::os::unix::fs::OpenOptionsExt;
    // O_NONBLOCK, which the standard library doesn't name.
    let no_wait = match cfg!(any(target_os = "linux", target_os = "android")) {
        true => 0o4000,
        false => 4,
    };
    File::options().read(true).custom_flags(no_wait).open(path)
}

#[cfg(not(unix))]
fn open(path: &Path) -> Result<File, Error> {
    File::open(path)
}

#[cfg(unix)]
fn same_file(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (a.dev(), a.ino()) == (b.dev(), b.ino())
}

#[cfg(not(unix))]
fn same_file(_: &Metadata, _: &Metadata) -> bool {
    true
}

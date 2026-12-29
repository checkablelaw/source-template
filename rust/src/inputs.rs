//! The bytes that one command works on.

use crate::Readers;
use crate::json::{Json, JsonKind, Value};
use crate::manifest::{Fault, Manifest, lines, members, rows};
use crate::source::{OUR_RECORDS, Row, files_below, one_line, retrieval};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, Metadata};
use std::io::{Error, Read};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

pub type Bytes = Rc<Vec<u8>>;

const SETTINGS: [&str; 3] = ["Source.toml", "tests/cases.toml", "outline.json"];

/// What a Source had before `Source.toml`. Beside it, nobody could tell which of the two counts.
const FORMER: [&str; 4] = [
    "facts.json",
    "reader.conf",
    "cases.json",
    "inputs/RETRIEVAL.tsv",
];

/// A Source's files as they were when the command started. Each is read once and never again, so
/// the bytes that were checked are the bytes in the package, whatever happens on disk.
#[derive(Clone)]
pub struct Inputs {
    pub(crate) diagnostics: crate::diagnostics::Diagnostics,
    dataset: Option<Rc<Manifest>>,
    root: PathBuf,
    files: BTreeMap<String, Result<Bytes, String>>,
    present: BTreeSet<String>,
    recorded: Result<BTreeMap<String, Row>, String>,
}

impl Inputs {
    /// Resolve the declaration once, before any reader runs.
    pub(crate) fn settings(root: &Path) -> Result<Self, String> {
        only_new_files(root)?;
        let mut files = BTreeMap::new();
        let dataset = root
            .join("Dataset.toml")
            .try_exists()
            .map_err(|e| e.to_string())?
            .then(|| crate::manifest::dataset_manifest(root))
            .transpose()?
            .map(|(manifest, data)| {
                files.insert("Dataset.toml".into(), Ok(Rc::new(data)));
                Rc::new(manifest)
            });
        for name in SETTINGS {
            if dataset.is_some() && name == "Source.toml" {
                continue;
            }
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
            diagnostics: Default::default(),
            dataset,
            root: root.into(),
            files,
            present: BTreeSet::new(),
            recorded: Err("inputs/ wasn't read".into()),
        })
    }

    /// The same settings with every recorded file, after the Source's own check of them.
    pub(crate) fn checked(&self, readers: &Readers) -> Result<Self, String> {
        // Restore has already frozen the existing files and added verified bytes from stdin.
        let mut inputs = if self.recorded.is_ok() {
            self.clone()
        } else {
            self.snapshot()?
        };
        if let Some(check) = &readers.inputs {
            check(&inputs).map_err(|error| one_line(&error))?;
        }
        let manifest = self.manifest()?;
        if manifest.generate_provenance {
            let name = OUR_RECORDS[0];
            let page = crate::source::provenance(&manifest.facts, &inputs)?;
            inputs.files.insert(name.into(), Ok(Rc::new(page)));
            inputs.present.insert(name.into());
        }
        Ok(inputs)
    }

    pub(crate) fn include(&mut self, path: String, bytes: Vec<u8>) {
        self.present.insert(path.clone());
        self.files.insert(path, Ok(Rc::new(bytes)));
    }

    pub(crate) fn snapshot(&self) -> Result<Self, String> {
        let mut files = self.files.clone();
        let mut present = BTreeSet::new();
        if self.dataset.is_some() {
            let mut originals = BTreeSet::new();
            if self.root.join("originals").symlink_metadata().is_ok() {
                files_below(&self.root, "originals", &mut originals)?;
            }
            for file in originals {
                let id = file.replacen("originals/", "inputs/", 1);
                if OUR_RECORDS.contains(&id.as_str()) {
                    return Err(format!("unlisted_file\t{file}"));
                }
                present.insert(id);
            }
            for id in OUR_RECORDS {
                if self.root.join(maker_path(id)).symlink_metadata().is_ok() {
                    present.insert(id.into());
                }
            }
        } else {
            files_below(&self.root, "inputs", &mut present)?;
        }
        let read = |id: &str| read_file(&self.root, &self.local_path(id));
        for name in OUR_RECORDS.iter().filter(|name| present.contains(**name)) {
            files.insert(name.to_string(), Ok(Rc::new(read(name)?)));
        }
        let recorded = match files.get(OUR_RECORDS[1]) {
            Some(record) => record
                .clone()
                .and_then(|record| Self::parse_record(&record)),
            None => Err(format!("{} isn't there", OUR_RECORDS[1])),
        };
        for path in recorded.iter().flat_map(BTreeMap::keys) {
            if present.contains(path) && !files.contains_key(path) {
                files.insert(path.clone(), Ok(Rc::new(read(path)?)));
            }
        }
        Ok(Inputs {
            diagnostics: self.diagnostics.clone(),
            dataset: self.dataset.clone(),
            root: self.root.clone(),
            files,
            present,
            recorded,
        })
    }

    pub(crate) fn local_path(&self, id: &str) -> String {
        if self.dataset.is_some() {
            maker_path(id)
        } else {
            id.to_owned()
        }
    }

    pub(crate) fn parse_record(record: &[u8]) -> Result<BTreeMap<String, Row>, String> {
        let name = OUR_RECORDS[1];
        retrieval(&rows(toml(name, record)?, name)?)
    }

    /// One file by its path from the Source's folder, such as `Source.toml` or `inputs/act.xml`.
    /// `None` when it isn't there, or when `inputs/retrieval.toml` doesn't record it.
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

    /// What `outline.json` states, `None` without that file.
    pub(crate) fn outlines(&self) -> Result<Option<Value>, String> {
        let name = "outline.json";
        let Some(data) = self.get(name) else {
            return Ok(None);
        };
        let stated = Value::parse(data).map_err(|problem| format!("{name}: {problem}"));
        stated.map(Some)
    }

    /// The facts and the reader in `Source.toml`.
    pub(crate) fn manifest(&self) -> Result<Manifest, String> {
        if let Some(dataset) = &self.dataset {
            return Ok((**dataset).clone());
        }
        let name = "Source.toml";
        let data = self.bytes(name)?;
        let source = toml(name, &data)?;
        if source.get("datasets").is_some() {
            return Err("Run this command in datasets/<name>. Run manifest in the Source root to list the datasets.".into());
        }
        let all = |faults: Vec<Fault>| lines(&faults, name, &data);
        if members(&source).map_err(all)?.is_some() {
            return Err(
                "Source.toml is the one of a workspace. Run this in the folder of one of its members".into(),
            );
        }
        Manifest::new(source).map_err(all)
    }

    /// The cases in `tests/cases.toml`, with `null` where they say `false`: TOML has no null, and no
    /// answer that a case can ask for is true or false.
    pub(crate) fn cases(&self) -> Result<Vec<Value>, String> {
        let name = "tests/cases.toml";
        let source = toml(name, &self.bytes(name)?)?;
        let JsonKind::Object(members) = source.kind else {
            return Ok(Vec::new());
        };
        match <[_; 1]>::try_from(members) {
            Ok([(key, cases)]) if key == "cases" => match with_null(cases.into()) {
                Value::Array(cases) => Ok(cases),
                _ => Err(format!("{name}: 'cases' isn't a list of tables")),
            },
            _ => Err(format!("{name} has [[cases]] and nothing else")),
        }
    }

    /// Every path below `inputs/`, recorded or not.
    pub(crate) fn present(&self) -> &BTreeSet<String> {
        &self.present
    }

    /// The rows of `inputs/retrieval.toml` by path.
    pub(crate) fn recorded(&self) -> Result<&BTreeMap<String, Row>, String> {
        self.recorded.as_ref().map_err(String::clone)
    }
}

/// Retrieval records and answers keep the original package identifiers byte for byte.
pub(crate) fn maker_path(id: &str) -> String {
    if OUR_RECORDS.contains(&id) {
        id.trim_start_matches("inputs/").to_owned()
    } else {
        id.replacen("inputs/", "originals/", 1)
    }
}

fn toml(name: &str, data: &[u8]) -> Result<Json, String> {
    crate::tree::parse(data).map_err(|fault| fault.line(name, data))
}

fn with_null(own: Value) -> Value {
    match own {
        Value::Bool(false) => Value::Null,
        Value::Array(items) => Value::Array(items.into_iter().map(with_null).collect()),
        Value::Object(members) => {
            let members = members.into_iter();
            Value::Object(members.map(|(key, own)| (key, with_null(own))).collect())
        }
        own => own,
    }
}

/// macOS and Windows open `source.toml` as `Source.toml`, and Linux doesn't.
pub(crate) fn only_new_files(folder: &Path) -> Result<(), String> {
    let wrong = |error: Error| format!("{}: {error}", one_line(&folder.to_string_lossy()));
    for entry in std::fs::read_dir(folder).map_err(wrong)? {
        let name = entry.map_err(wrong)?.file_name();
        if name != "Source.toml" && name.eq_ignore_ascii_case("Source.toml") {
            return Err(format!(
                "wrong_name\t{}\twrite it as Source.toml",
                one_line(&name.to_string_lossy())
            ));
        }
    }
    let former = |name: &&&str| std::fs::symlink_metadata(folder.join(name)).is_ok();
    match FORMER.iter().find(former) {
        Some(name) => Err(format!(
            "former_file\t{name}\tthis core reads Source.toml, tests/cases.toml and inputs/retrieval.toml instead. Move \
             what it says there and remove it"
        )),
        None => Ok(()),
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

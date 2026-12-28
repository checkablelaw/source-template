//! A Source with an ordered list of datasets. Only the declarations are needed, not the inputs.

use super::{
    Json, Keys, Manifest, NAME, READER, RIGHTS, SOURCE, Table, Text, Texts, Value, answer, check,
    lines, object, one_line, only_new_files, parse, read_file,
};
use crate::digest::sha256;
use std::collections::HashSet;
use std::path::Path;

const SHARED: Keys = &[
    ("datasets", Texts),
    (
        "package",
        Table(&[
            ("profile", Text),
            ("jurisdiction", Text),
            ("language", Text),
            ("register", Text),
        ]),
    ),
    ("rights", Table(RIGHTS)),
    ("reader", Table(READER)),
];

struct Dataset {
    name: String,
    manifest: Manifest,
    data: Vec<u8>,
}

impl Dataset {
    fn preview(self) -> Value {
        let path = format!("datasets/{}", self.name);
        let mut package = self.manifest.preview(&path);
        // The resolved declaration is already in schema order. Neither where a key was
        // written nor which other datasets share it changes this digest.
        let declaration = object([
            (
                "generate_provenance",
                self.manifest.generate_provenance.into(),
            ),
            ("facts", self.manifest.facts),
            ("reader", self.manifest.reader.unwrap_or(Value::Null)),
        ]);
        package.set("dataset", self.name.into());
        package.set(
            "reader_sha256",
            sha256(declaration.line().as_bytes()).into(),
        );
        package.set(
            "maker_paths",
            object([
                ("source", NAME.into()),
                ("dataset", format!("{path}/Dataset.toml").into()),
                ("originals", format!("{path}/originals").into()),
                ("retrieval", format!("{path}/retrieval.toml").into()),
                ("provenance", format!("{path}/PROVENANCE.md").into()),
                ("cases", format!("{path}/tests/cases.toml").into()),
                ("outline", format!("{path}/outline.json").into()),
            ]),
        );
        package.set(
            "package_paths",
            object([
                ("manifest", "source.json".into()),
                ("inputs", "inputs".into()),
                ("retrieval", "inputs/retrieval.toml".into()),
                ("provenance", "inputs/PROVENANCE.md".into()),
            ]),
        );
        package
    }
}

pub(super) fn preview(root: &Path, source: Json, data: &[u8]) -> Result<Value, String> {
    let datasets = resolve(source, data, |path| disk(root, path)).map_err(|e| e.text)?;
    Ok(packages(datasets))
}

fn packages(datasets: Vec<Dataset>) -> Value {
    answer(true, datasets.into_iter().map(Dataset::preview).collect())
}

struct Problem {
    text: String,
    errors: Vec<Value>,
}

impl Problem {
    fn at(file: &str, data: &[u8], faults: &[super::Fault]) -> Self {
        let errors = faults
            .iter()
            .map(|f| {
                let mut error = f.json(data);
                error.set("file", file.into());
                error
            })
            .collect();
        Self {
            text: lines(faults, file, data),
            errors,
        }
    }

    fn new(code: &'static str, file: &str, says: impl Into<String>) -> Self {
        Self::at(file, &[], &[super::fault(code, None, "", says.into())])
    }

    fn json(self) -> Value {
        object([("format", 1.into()), ("errors", self.errors.into())])
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 57
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(super) fn message(data: &[u8]) -> Result<Value, Value> {
    let reject = |code, file: &str| Problem::new(code, file, "").json();
    if data.len() > super::MAX_MESSAGE {
        return Err(reject("too_large", ""));
    }
    let message = Value::parse(data).map_err(|_| reject("malformed_json", ""))?;
    let files = message
        .get("files")
        .filter(|_| {
            message.get("format") == Some(&1.into()) && message.object().unwrap().len() == 2
        })
        .and_then(Value::object)
        .ok_or_else(|| reject("wrong_format", ""))?;
    let mut declarations = std::collections::HashMap::new();
    for (path, value) in files {
        if path != NAME
            && !path
                .strip_prefix("datasets/")
                .and_then(|s| s.strip_suffix("/Dataset.toml"))
                .is_some_and(valid_name)
        {
            return Err(reject("wrong_path", ""));
        }
        let text = value.text().ok_or_else(|| reject("wrong_format", path))?;
        if text.len() > crate::tree::LARGEST {
            return Err(reject("too_large", path));
        }
        declarations.insert(path.as_str(), text.as_bytes());
    }
    let read = |path: &str| {
        declarations
            .get(path)
            .copied()
            .ok_or_else(|| Problem::new("missing_file", path, ""))
    };
    let root = read(NAME).map_err(Problem::json)?;
    let source = parse(root).map_err(|f| Problem::at(NAME, root, &[f]).json())?;
    resolve(source, root, |path| read(path).map(<[u8]>::to_vec))
        .map(packages)
        .map_err(Problem::json)
}

/// Starting from a dataset (including the current directory), validate the same whole
/// declaration as `manifest` and require the folder to be a listed member.
pub(crate) fn dataset_manifest(folder: &Path) -> Result<(Manifest, Vec<u8>), String> {
    let folder = std::path::absolute(folder).map_err(|e| e.to_string())?;
    let wrong = "wrong_member\tDataset.toml\texpected datasets/<name>/Dataset.toml";
    let parent = folder.parent().ok_or(wrong)?;
    let root = parent.parent().ok_or(wrong)?;
    if parent.file_name() != Some("datasets".as_ref()) || parent.is_symlink() || folder.is_symlink()
    {
        return Err(wrong.into());
    }
    only_new_files(root)?;
    let data = read_file(root, NAME)?;
    let source = parse(&data).map_err(|fault| fault.line(NAME, &data))?;
    resolve(source, &data, |path| disk(root, path))
        .map_err(|e| e.text)?
        .into_iter()
        .find(|dataset| folder.file_name() == Some(dataset.name.as_ref()))
        .map(|dataset| (dataset.manifest, dataset.data))
        .ok_or_else(|| {
            "wrong_member\tDataset.toml\tthis dataset isn't listed in Source.toml".into()
        })
}

fn resolve(
    source: Json,
    data: &[u8],
    read: impl Fn(&str) -> Result<Vec<u8>, Problem>,
) -> Result<Vec<Dataset>, Problem> {
    let mut faults = Vec::new();
    check(&source, SHARED, "", &mut faults);
    if !faults.is_empty() {
        return Err(Problem::at(NAME, data, &faults));
    }
    let shared = Value::from(source);
    let names = shared
        .get("datasets")
        .and_then(Value::array)
        .unwrap_or_default();
    if names.is_empty() {
        return Err(Problem::new(
            "wrong_member",
            NAME,
            "'datasets' needs at least one name",
        ));
    }
    let mut seen = HashSet::new();
    let mut ordered = Vec::new();
    for item in names {
        let name = item.text().unwrap();
        if !valid_name(name) {
            return Err(Problem::new(
                "wrong_member",
                NAME,
                format!("'{}' isn't a dataset name", one_line(name)),
            ));
        }
        if !seen.insert(name) {
            return Err(Problem::new(
                "wrong_member",
                NAME,
                format!("'{name}' is in 'datasets' twice"),
            ));
        }
        ordered.push(name);
    }
    ordered
        .into_iter()
        .map(|name| {
            let path = format!("datasets/{name}/Dataset.toml");
            dataset(name, &shared, &path, read(&path)?)
        })
        .collect()
}

fn disk(root: &Path, path: &str) -> Result<Vec<u8>, Problem> {
    let disk_error = |text| Problem {
        text,
        errors: Vec::new(),
    };
    let data = read_file(root, path).map_err(disk_error)?;
    let folder = root.join(Path::new(path).parent().unwrap());
    only_new_files(&folder).map_err(disk_error)?;
    for other in [NAME, "Source.lock", "inputs"] {
        if folder.join(other).symlink_metadata().is_ok() {
            return Err(Problem::new(
                "wrong_member",
                path,
                format!("remove {other} from this dataset"),
            ));
        }
    }
    Ok(data)
}

fn dataset(name: &str, shared: &Value, path: &str, data: Vec<u8>) -> Result<Dataset, Problem> {
    let problem = |fault| Problem::at(path, &data, &[fault]);
    let local = parse(&data).map_err(problem)?;
    let mut faults = Vec::new();
    check(&local, SOURCE, "", &mut faults);
    if !faults.is_empty() {
        return Err(Problem::at(path, &data, &faults));
    }
    let mut local = Value::from(local);
    let mut package = local.get("package").cloned().unwrap_or(Value::Null);
    if package.get("name").and_then(Value::text) != Some(name) {
        return Err(Problem::new(
            "wrong_package",
            path,
            format!("package.name must be '{name}', the folder name"),
        ));
    }
    if package.get("version").is_none() {
        return Err(Problem::new(
            "wrong_package",
            path,
            "[package] needs a version",
        ));
    }
    let duplicate = |key: &str| {
        Problem::new(
            "wrong_member",
            path,
            format!("{key} is also in Source.toml; state it only once"),
        )
    };
    if let Some(fields) = shared.get("package").and_then(Value::object) {
        for (key, value) in fields {
            if package.get(key).is_some() {
                return Err(duplicate(&format!("package.{key}")));
            }
            package.set(key, value.clone());
        }
    }
    local.set("package", package);
    for key in ["rights", "reader"] {
        if let Some(table) = shared.get(key) {
            if local.get(key).is_some() {
                return Err(duplicate(&format!("[{key}]")));
            }
            local.set(key, table.clone());
        }
    }
    let manifest =
        Manifest::from_checked(local).map_err(|faults| Problem::at(path, &data, &faults))?;
    manifest.check().map_err(problem)?;
    Ok(Dataset {
        name: name.into(),
        manifest,
        data,
    })
}

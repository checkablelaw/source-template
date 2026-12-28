use crate::json::{Value, object};
use std::{cell::RefCell, fs::File, io::Write, path::Path, rc::Rc};

#[derive(Clone, Default)]
pub(crate) struct Diagnostics(Option<Rc<RefCell<Vec<Value>>>>);

pub(crate) enum Issue<'a> {
    OwnDigest(&'a str),
    PublisherDigest(&'a str),
    Occupied(&'a Path),
}

impl Diagnostics {
    pub fn enabled() -> Self {
        Self(Some(Rc::default()))
    }

    pub fn warning(&self, code: &'static str, path: Option<&str>, message: String) -> String {
        if let Some(rows) = &self.0 {
            let mut row = object([
                ("severity", "warning".into()),
                ("code", code.into()),
                ("message", message.as_str().into()),
            ]);
            if let Some(path) = path {
                row.set("path", path.into());
            }
            rows.borrow_mut().push(row);
        }
        message
    }

    pub fn record(&self, issue: Issue<'_>) {
        let Some(rows) = &self.0 else { return };
        let absolute;
        let (code, message, path) = match issue {
            Issue::OwnDigest(path) => (
                "own_digest_mismatch",
                "The file differs from the retrieval record.",
                path,
            ),
            Issue::PublisherDigest(path) => (
                "publisher_digest_mismatch",
                "The file differs from the publisher's digest.",
                path,
            ),
            Issue::Occupied(out) => {
                absolute = std::path::absolute(out).ok();
                let Some(path) = absolute.as_deref().and_then(Path::to_str) else {
                    return;
                };
                (
                    "output_not_empty",
                    "The output is not an empty folder.",
                    path,
                )
            }
        };
        rows.borrow_mut().push(object([
            ("severity", "error".into()),
            ("code", code.into()),
            ("message", message.into()),
            ("path", path.into()),
        ]));
    }

    pub fn write(self, path: &Path, failure: Option<&str>, dataset: bool) -> std::io::Result<()> {
        let Some(rows) = self.0 else { return Ok(()) };
        let mut rows = rows.take();
        if dataset {
            for row in &mut rows {
                if let Some(id) = row
                    .get("path")
                    .and_then(Value::text)
                    .filter(|id| id.starts_with("inputs/"))
                {
                    row.set("path", crate::inputs::maker_path(id).into());
                }
            }
        }
        if let Some(message) = failure
            && !rows
                .iter()
                .any(|row| row.get("severity").and_then(Value::text) == Some("error"))
        {
            rows.insert(
                0,
                object([
                    ("severity", "error".into()),
                    ("code", "source_error".into()),
                    ("message", message.into()),
                ]),
            );
        }
        let report = object([
            ("version", 1usize.into()),
            ("diagnostics", Value::Array(rows)),
        ]);
        writeln!(File::create_new(path)?, "{}", report.line())
    }
}

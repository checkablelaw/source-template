//! Checks a Source's frozen files, tries its reader and builds its package offline.
//!
//! Every rule about what a package may say is in `source.rs` for laws, and in `records.rs` for
//! documents and links, whatever language the reader is in.

mod absence;
mod answer;
mod command;
mod conf;
mod date;
mod diagnostics;
mod digest;
mod document;
mod inputs;
mod json;
mod law_format;
mod manifest;
mod mapping;
mod more;
mod program;
mod proof;
mod record;
mod record_answer;
mod record_program;
mod records;
mod relation;
mod relation_xml;
mod restore;
mod scan;
mod source;
#[cfg(test)]
mod tests;
mod tree;
pub mod xml;
mod zip;

pub use command::run;
pub use digest::sha256;
pub use inputs::{Inputs, read_file};
pub use json::{Json, JsonKind, Value};
pub use law_format::check_law_format;
pub use record::{
    Applies, Basis, DateRole, Detail, Extent, Link, MadeBy, Mark, Passage, Place, ReadPage,
    ReadRecords, Record, Region, Resolved, Stated, Text, Unread,
};
pub use record_program::records_json;
pub use scan::Part;

use conf::Settings;
use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

/// What the publisher marks an article or paragraph as in this edition. It doesn't say whether the
/// text applies to a case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    /// Only when the article itself has this mark. A paragraph follows its article.
    Current,
    NotYetInForce,
    Repealed,
    /// The file doesn't say. Never guess `Current`.
    Unknown,
}

impl Status {
    pub(crate) const ALL: [Status; 4] = [
        Status::Current,
        Status::NotYetInForce,
        Status::Repealed,
        Status::Unknown,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Status::Current => "current",
            Status::NotYetInForce => "not_yet_in_force",
            Status::Repealed => "repealed",
            Status::Unknown => "unknown",
        }
    }

    pub(crate) fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.name() == name)
    }

    /// The older field that the package keeps beside the status.
    pub(crate) fn repealed(self) -> Option<bool> {
        match self {
            Status::Current | Status::NotYetInForce => Some(false),
            Status::Repealed => Some(true),
            Status::Unknown => None,
        }
    }
}

/// One article, or one paragraph of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub article: String,
    /// `None` for a whole article.
    pub paragraph: Option<String>,
    /// Different for every unit in the file.
    pub path: String,
    pub parents: Vec<String>,
    /// Byte offsets into the untouched file, `end` not included.
    pub start: usize,
    pub end: usize,
    pub status: Status,
    /// `effective_from`, `retroactive_amendments`, `headings` and `references`, for a reader that
    /// can state them. When one unit has any, each needs the first two.
    pub more: Vec<(String, Value)>,
}

/// A text outside the articles that somebody can ask about, such as a preamble or an annex.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherText {
    pub kind: Option<String>,
    /// Different from every other path in the file.
    pub path: String,
    pub start: usize,
    pub end: usize,
    pub status: Status,
    /// `effective_from` and `retroactive_amendments`.
    pub more: Vec<(String, Value)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// As the file itself states it, `None` only when it doesn't.
    pub work: Option<String>,
    pub edition: Option<String>,
    pub units: Vec<Unit>,
    /// `None` for a reader that doesn't look for them.
    pub texts: Option<Vec<OtherText>>,
}

/// One edition as one row of the publisher's list states it. Never combine rows or fill in what a
/// row leaves out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub work: String,
    pub edition: String,
    pub from: String,
    pub until: Option<String>,
    pub file: Option<String>,
    /// The full address of the file, or of the archive it's in. `None` when the row states none.
    pub address: Option<String>,
    /// 128 lowercase hex digits.
    pub sha512: Option<String>,
    /// Whether the row marks the edition as one the publisher took back. `None` when it doesn't say.
    pub withdrawn: Option<bool>,
}

/// What the publisher's list of digests states about one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Digest {
    pub file: String,
    /// 128 lowercase hex digits.
    pub sha512: String,
}

/// Why a file can't be read in full. It never holds the publisher's text, because a CI log can be
/// public.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    pub reason: Cow<'static, str>,
    pub at: usize,
}

pub fn unreadable(reason: &'static str, at: usize) -> Unreadable {
    let reason = Cow::Borrowed(reason);
    Unreadable { reason, at }
}

/// The digest a list states, refused unless it's a whole SHA-512.
pub fn sha512(stated: &str, at: usize) -> Result<String, Unreadable> {
    let digest = stated.to_ascii_lowercase();
    match digest.len() == 128 && digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        true => Ok(digest),
        false => Err(unreadable("unsupported_digest", at)),
    }
}

type CheckInputs = dyn Fn(&Inputs) -> Result<(), String>;
type ReadEdition = dyn Fn(&[u8]) -> Result<Result<Reading, Unreadable>, String>;
type ReadList = dyn Fn(&[u8]) -> Result<Result<Vec<Listed>, Unreadable>, String>;
type ReadDigests = dyn Fn(&[u8]) -> Result<Result<Vec<Digest>, Unreadable>, String>;
type ReadParts = dyn Fn(&[u8]) -> Result<Option<Vec<Part>>, String>;

/// How a Source reads its files. The outer error of each says that the reader itself is broken.
pub struct Readers {
    /// Your own check of the files, before the core's. What it sees is what goes into the package,
    /// so take every file from it and none from disk. It switches none of the core's checks off.
    pub inputs: Option<Box<CheckInputs>>,
    pub edition: Box<ReadEdition>,
    pub list: Box<ReadList>,
    proof_list: Option<Rc<mapping::ListMapping>>,
    /// For a publisher that states its digests in another list than its editions.
    pub digests: Box<ReadDigests>,
    /// Every part of the file, found by another route than `edition`, or `None` without one.
    pub parts: Box<ReadParts>,
    /// For the profiles `document` and `relation`, which use none of the others.
    pub records: Box<ReadRecords>,
    /// For places on a page of a PDF. Without it nothing confirms them, so there's no package.
    pub page: Option<Box<ReadPage>>,
    /// Who makes the second reading, for whoever has to judge how independent it is.
    pub second: String,
    runs: bool,
    /// Whether the same command reads an edition both times.
    one_program: bool,
    /// The command of the Source's own check, whose word nobody else has checked.
    own_check: Option<String>,
    /// The names in `second.no_law` that no file read so far has. `None` for a second reading that
    /// something else makes.
    unmet: Rc<RefCell<Option<Vec<String>>>>,
    /// Why an article can have no status, from the description in `[reader]`. `None` for a
    /// reading that something else makes.
    without_status: Rc<RefCell<Option<String>>>,
}

impl Readers {
    /// Refuses what no reader may take, and asks the Source's own reader for the rest.
    pub(crate) fn read_edition(&self, data: &[u8]) -> Result<Result<Reading, Unreadable>, String> {
        match check_law_format(data) {
            Ok(()) => (self.edition)(data),
            // The Source's reader can say what the file is instead, such as a PDF. When it stops on
            // the file, the other editions still have to answer.
            Err(refusal) if refusal.reason == "law_is_not_well_formed" => {
                Ok(match (self.edition)(data) {
                    Ok(Err(own)) => Err(own),
                    _ => Err(refusal),
                })
            }
            Err(refusal) => Ok(Err(refusal)),
        }
    }

    /// The readers that `[reader]` describes. With `programs` off, the ones it leaves to a
    /// program are read from the description too.
    pub fn new(settings: Settings, programs: bool) -> Self {
        let [edition, list, parts, digests, inputs] = settings
            .programs
            .map(|command| command.filter(|_| programs));
        let own_check = inputs.as_ref().map(|command| command.join(" "));
        let unmet = Rc::new(RefCell::new(None));
        let still_unmet = unmet.clone();
        let without_status = Rc::new(RefCell::new(None));
        let described = without_status.clone();
        let mapping = settings.list.map(Rc::new);
        Readers {
            inputs: inputs.map(|command| -> Box<CheckInputs> {
                Box::new(move |inputs| {
                    let answer = program::ask(&command, "inputs", &inputs.stream())?;
                    answer::inputs(&answer).ok_or(format!(
                        "'{} inputs' gave no {{\"accepted\": true}} and no {{\"refused\": \"<reason>\"}}",
                        command.join(" ")
                    ))?
                })
            }),
            page: None,
            records: match settings.records.filter(|_| programs) {
                Some(command) => Box::new(move |data| {
                    crate::xml::parse(data).map_err(|why| format!("invalid XML: {why}"))?;
                    let reply = program::ask(&command, "records", data)?;
                    record_program::records(&reply).map(Ok).ok_or_else(|| "invalid records response".into())
                }),
                None => Box::new(|_| {
                    Err("this Source has no reader for its profile: set `reader.programs.records` or `readers.records` in main.rs".into())
                }),
            },
            unmet,
            without_status,
            runs: settings.runs,
            one_program: edition.is_some() && edition == parts,
            own_check,
            second: match &parts {
                Some(command) => format!("'{}'", command.join(" ")),
                None => "the core's own tag scan".into(),
            },
            edition: match (edition, settings.edition) {
                (Some(command), _) => {
                    Box::new(move |data| answer::edition(&program::ask(&command, "edition", data)?))
                }
                (None, Some(mapping)) => Box::new(move |data| {
                    *described.borrow_mut() = Some(mapping.without_status());
                    Ok(mapping.read(data))
                }),
                _ => Box::new(|_| Err("Source.toml has no [reader.edition], and no program that reads an edition".into())),
            },
            proof_list: mapping.clone().filter(|m| m.checks_size()),
            list: match (list, mapping) {
                (Some(command), _) => {
                    Box::new(move |data| answer::list(&program::ask(&command, "list", data)?))
                }
                (None, Some(mapping)) => Box::new(move |data| Ok(mapping.read(data))),
                _ => Box::new(|_| {
                    Err("Source.toml has no [reader.list], and no program that reads the publisher's list".into())
                }),
            },
            digests: match digests {
                Some(command) => {
                    Box::new(move |data| answer::digests(&program::ask(&command, "digests", data)?))
                }
                None => {
                    Box::new(|_| {
                        Err("Source.toml names no 'digests' in [reader.programs] to read the 'digest_list'".into())
                    })
                }
            },
            parts: match (parts, settings.second) {
                (Some(command), _) => {
                    Box::new(move |data| answer::parts(&program::ask(&command, "parts", data)?))
                }
                (None, Some(scan)) => Box::new(move |data| {
                    let mut unmet = still_unmet.borrow_mut();
                    let unmet = unmet.get_or_insert_with(|| scan.no_law.clone());
                    unmet.retain(|name| !scan::occurs(data, name));
                    let parts = scan.parts(data);
                    parts
                        .map(Some)
                        .map_err(|problem| format!("the second reading stopped: {problem}"))
                }),
                _ => Box::new(|_| Ok(None)),
            },
        }
    }
}

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} at byte {}", self.reason, self.at)
    }
}

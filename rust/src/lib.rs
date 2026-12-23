//! Checks a Source's frozen files, tries its reader and builds its package. Offline, without any
//! dependency.
//!
//! Every rule about what a package may say is in `source.rs`, whatever language the reader is in.

mod absence;
mod answer;
mod command;
mod conf;
mod date;
mod digest;
mod json;
mod mapping;
mod program;
mod scan;
mod source;
#[cfg(test)]
mod tests;
pub mod xml;

pub use command::run;
pub use scan::Part;

use conf::Settings;
use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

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
    /// `None` when the file doesn't say. Never guess `Some(false)`.
    pub repealed: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// As the file itself states it, `None` only when it doesn't.
    pub work: Option<String>,
    pub edition: Option<String>,
    pub units: Vec<Unit>,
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
    /// 128 lowercase hex digits.
    pub sha512: Option<String>,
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

type ReadEdition = dyn Fn(&[u8]) -> Result<Result<Reading, Unreadable>, String>;
type ReadList = dyn Fn(&[u8]) -> Result<Result<Vec<Listed>, Unreadable>, String>;
type ReadParts = dyn Fn(&[u8]) -> Result<Option<Vec<Part>>, String>;

/// How a Source reads its files. The outer error of each says that the reader itself is broken.
pub struct Readers {
    pub edition: Box<ReadEdition>,
    pub list: Box<ReadList>,
    /// Every part of the file, found by another route than `edition`, or `None` without one.
    pub parts: Box<ReadParts>,
    /// Who makes the second reading, for whoever has to judge how independent it is.
    pub second: String,
    described: Rc<RefCell<Described>>,
}

/// What the readings that `reader.conf` describes were told to look for. Empty for a reading that
/// something else makes.
#[derive(Default)]
struct Described {
    repealed: Option<String>,
    /// The names in `second.no_law` that no file read so far has.
    unmet: Option<Vec<String>>,
}

impl Readers {
    /// The readers that `reader.conf` describes. With `programs` off, the ones it leaves to a
    /// program are read from the description too.
    pub fn new(settings: Settings, programs: bool) -> Self {
        let [edition, list, parts] = settings
            .programs
            .map(|command| command.filter(|_| programs));
        let described = Rc::new(RefCell::new(Described::default()));
        let (first, second) = (described.clone(), described.clone());
        Readers {
            described,
            second: match &parts {
                Some(command) => format!("'{}'", command.join(" ")),
                None => "the core's own tag scan".into(),
            },
            edition: match (edition, settings.edition) {
                (Some(command), _) => {
                    Box::new(move |data| answer::edition(&program::ask(&command, "edition", data)?))
                }
                (None, Some(mapping)) => Box::new(move |data| {
                    first.borrow_mut().repealed = mapping.repealed_value();
                    Ok(mapping.read(data))
                }),
                _ => Box::new(|_| Err("reader.conf doesn't say how to read an edition".into())),
            },
            list: match (list, settings.list) {
                (Some(command), _) => {
                    Box::new(move |data| answer::list(&program::ask(&command, "list", data)?))
                }
                (None, Some(mapping)) => Box::new(move |data| Ok(mapping.read(data))),
                _ => Box::new(|_| {
                    Err("reader.conf doesn't say how to read the publisher's list".into())
                }),
            },
            parts: match (parts, settings.second) {
                (Some(command), _) => {
                    Box::new(move |data| answer::parts(&program::ask(&command, "parts", data)?))
                }
                (None, Some(scan)) => Box::new(move |data| {
                    let mut described = second.borrow_mut();
                    let unmet = described.unmet.get_or_insert_with(|| scan.no_law.clone());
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

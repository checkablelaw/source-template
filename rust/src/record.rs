//! What a reader says about a document, or about a set of links. This is the interface for the
//! profiles `document` and `relation`; `PROFILES.md` explains it.
//!
//! A reader only says what stands in the file, each with its own place. The core compares every
//! value with the bytes there, so nothing worked out from something else gets through.

use crate::Unreadable;
use crate::json::{Json, JsonKind};
use crate::xml::{Element, plain};

/// A box on one page of a PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    /// Counted from 1 in the file, whatever number is printed on the page.
    pub page: u32,
    /// Left, top, right and bottom in tenths of a PDF point, from the top left of the MediaBox.
    pub tenths: [u32; 4],
}

impl Region {
    /// The same in points, as `pdftotext -bbox` gives them.
    pub fn points(page: u32, points: [f64; 4]) -> Region {
        let tenths = points.map(|point| (point * 10.0).round() as u32);
        Region { page, tenths }
    }
}

/// Where something stands in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// Byte offsets, `end` not included: one whole element of XML, one whole object of JSON, or a
    /// value inside.
    Bytes { start: usize, end: usize },
    /// For a PDF, whose words aren't in its bytes: the boxes in reading order, more than one when
    /// it runs over a page or column, and the words the reader found there.
    Page { regions: Vec<Region>, words: String },
}

impl Place {
    /// The place of a whole element.
    pub fn of(element: &Element) -> Place {
        let (start, end) = (element.start, element.end);
        Place::Bytes { start, end }
    }

    /// The place of a whole JSON object.
    pub fn object(json: &Json) -> Place {
        let (start, end) = (json.start, json.end);
        Place::Bytes { start, end }
    }
}

/// A value the file states, and the place that states it: an attribute's value or a JSON text
/// without its quotes, the words in an element without its tags, or the words in a box on a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stated {
    pub value: String,
    pub at: Place,
}

impl Stated {
    /// The value in these bytes of an XML file, without the spaces around it.
    pub fn bytes(data: &[u8], start: usize, end: usize) -> Option<Stated> {
        let raw = data.get(start..end)?;
        let start = start + raw.len() - raw.trim_ascii_start().len();
        let end = start + raw.trim_ascii().len();
        let value = plain(std::str::from_utf8(data.get(start..end)?).ok()?)?;
        let at = Place::Bytes { start, end };
        (!value.is_empty()).then_some(Stated { value, at })
    }

    /// The value of this attribute.
    pub fn attribute(data: &[u8], element: &Element, name: &str) -> Option<Stated> {
        let (start, end) = element.attribute_place(data, name)?;
        Stated::bytes(data, start, end)
    }

    /// The words directly in this element, `None` when it holds anything else.
    pub fn text(data: &[u8], element: &Element) -> Option<Stated> {
        let (start, end) = element.inside(data)?;
        let words = !data[start..end].contains(&b'<');
        words.then(|| Stated::bytes(data, start, end)).flatten()
    }

    /// A text or number in a JSON file, `None` for any other value and an empty text.
    pub fn json(json: &Json) -> Option<Stated> {
        let (value, start, end) = match &json.kind {
            JsonKind::Text(text) => (text, json.start + 1, json.end - 1),
            JsonKind::Number(number) => (number, json.start, json.end),
            _ => return None,
        };
        let at = Place::Bytes { start, end };
        let value = value.clone();
        (!value.trim().is_empty()).then_some(Stated { value, at })
    }

    /// The words in these boxes of a PDF.
    pub fn on_page(words: &str, regions: Vec<Region>) -> Stated {
        let (value, words) = (words.to_string(), words.to_string());
        let at = Place::Page { regions, words };
        Stated { value, at }
    }
}

/// What a date says. None of them says that something is in force: the profile `law` has that, and
/// there is no way from here to there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DateRole {
    /// The date of issue, in those words or a field such as `DCTERMS.issued`, when nothing says what
    /// happened on that day.
    IssuedOn,
    SignedOn,
    /// The day of a ruling or decision, or the day an opinion was delivered.
    DecidedOn,
    /// The day a treaty was concluded, which isn't the day it binds anyone. It's about the treaty
    /// the publisher files the publication under, and the printed text can be a later amendment.
    ConcludedOn,
    /// The day of a sitting or meeting.
    HeldOn,
    SubmittedOn,
    PublishedOn,
    IdentifierCreatedOn,
    TextModifiedOn,
    /// The last change to the metadata or the text, when the publisher doesn't say which.
    RecordModifiedOn,
}

impl DateRole {
    pub fn name(self) -> &'static str {
        match self {
            DateRole::IssuedOn => "issued_on",
            DateRole::SignedOn => "signed_on",
            DateRole::DecidedOn => "decided_on",
            DateRole::ConcludedOn => "concluded_on",
            DateRole::HeldOn => "held_on",
            DateRole::SubmittedOn => "submitted_on",
            DateRole::PublishedOn => "published_on",
            DateRole::IdentifierCreatedOn => "identifier_created_on",
            DateRole::TextModifiedOn => "text_modified_on",
            DateRole::RecordModifiedOn => "record_modified_on",
        }
    }
}

/// How sure it is that a number is the document's own. A ruling that is quoted brings its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// The publisher marks it.
    Marked,
    /// It only stands in the right order.
    Order,
    Unclear,
}

/// What the place of a passage covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extent {
    Whole,
    /// It also holds numbers that don't belong to it.
    HoldsOthers,
    /// The number is only printed, so nothing marks where the passage ends. As with
    /// `EndNotCertain`, `lookup` gives its place and never its words.
    OpeningOnly,
    /// One XML element without its last part, such as the heading of the next passage. Both places
    /// are a start and end in bytes. `left_out` runs from the end of the passage to the end of
    /// `element`, and starts with an element. Only you say that this part doesn't belong to it.
    Shortened {
        element: (usize, usize),
        left_out: (usize, usize),
    },
    /// One whole element where the passage certainly begins, and nothing shows where it ends: earlier
    /// in that element, or in a later one. `Passage::reasons` has to say why.
    EndNotCertain,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    /// The numbers a person asks with, outermost first: `["II", "1"]`, or `["2.2.1"]`.
    pub labels: Vec<String>,
    pub at: Place,
    pub basis: Basis,
    pub extent: Extent,
    /// The language of this passage, when the file marks another one than its own.
    pub language: Option<Stated>,
    /// Why its number or its end isn't certain, in your own words. Never the publisher's text.
    pub reasons: Vec<String>,
}

impl Passage {
    pub(crate) fn is_shortened(&self) -> bool {
        matches!(self.extent, Extent::Shortened { .. })
    }

    pub(crate) fn has_certain_end(&self) -> bool {
        matches!(self.extent, Extent::Whole | Extent::HoldsOthers)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    /// The element that holds it, `None` when that is the whole file.
    pub inside: Option<(usize, usize)>,
    pub passages: Vec<Passage>,
    /// Every paragraph, heading, cell and note with words in it, numbered or not, in the order of
    /// the file. Each is one whole element, and none lies in another. Leave it empty when you don't
    /// give them. In XML the core refuses a list that leaves out words of this text. What stands
    /// beside the text, such as a summary by the publisher, may be in it too.
    pub paragraphs: Vec<Place>,
    /// Where the words speak of an entry into force. They're quoted, and no day is ever taken from
    /// them.
    pub commencement: Vec<Place>,
}

/// A part of the file that the reader saw and couldn't read. Every answer names it, because what it
/// holds isn't known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread {
    /// Your own words, such as `annex 2`. Never the publisher's text.
    pub what: String,
    /// `None` when even its place isn't known.
    pub at: Option<Place>,
}

/// A first day on which the document itself says it applies, and to whom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applies {
    /// The day as the file writes it.
    pub from: Stated,
    /// The words that say to whom.
    pub condition: Stated,
}

/// Who says that there is a link. Whoever passes it on is the publisher of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MadeBy {
    /// The publisher of this file, in a field of its own.
    Publisher,
    /// Another publisher, by this name. This file holds a copy, so it never confirms the original.
    Another(String),
    /// A program found it in running text, the publisher's or yours.
    Machine,
    /// The file doesn't say. Never guess.
    NotStated,
}

/// The identifier that a reference such as `90002 nr. B` leads to. The file doesn't state it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// Made of the numbers in the reference: `kst-90002-B`.
    ByNumber(String),
    /// The same, when the file spreads the reference over fields. `to` is the first, such as
    /// `90002`, and `rest` has the others in their order, such as `B`.
    ByFields { id: String, rest: Vec<Stated> },
}

/// What a link says about one of its ends, beside the reference itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    /// The edition of `to` that it goes to, such as the first day of a wording.
    ToEdition,
    /// The day on which that edition is looked at, such as `z=` in a Juriconnect reference. Later
    /// corrections aren't in it.
    ToAsKnownOn,
    /// A date of `from`, such as the day of a ruling.
    FromDate(DateRole),
    /// Who gave `from`, such as a court.
    FromIssuedBy,
}

impl Detail {
    /// The end it's about, and what it says.
    pub(crate) fn names(self) -> [&'static str; 2] {
        match self {
            Detail::ToEdition => ["to", "edition"],
            Detail::ToAsKnownOn => ["to", "as_known_on"],
            Detail::FromDate(role) => ["from", role.name()],
            Detail::FromIssuedBy => ["from", "issued_by"],
        }
    }
}

/// A link in the direction the file states it. The core never adds the way back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// `None` for the document itself. A set of links has to state it.
    pub from: Option<Stated>,
    /// In the publisher's own word.
    pub kind: Stated,
    /// The reference as the file writes it, with any edition or article in it. When it's spread over
    /// fields, this is the first of them and `Resolved::ByFields` has the others.
    pub to: Stated,
    pub resolved: Option<Resolved>,
    pub made_by: MadeBy,
    /// The code in the file that shows who made it. `Another` needs one.
    pub maker: Option<Stated>,
    /// What the file says about either end in the same place. A link to another edition is another
    /// link.
    pub details: Vec<(Detail, Stated)>,
    /// Everything that states it, more than one when it's spread over rows. `from`, `kind`, `to` and
    /// every detail each stand in one of these.
    pub at: Vec<Place>,
}

impl Link {
    /// The fields after `to` that belong to the same reference.
    pub(crate) fn rest(&self) -> &[Stated] {
        match &self.resolved {
            Some(Resolved::ByFields { rest, .. }) => rest,
            _ => &[],
        }
    }

    /// The whole reference, with a space between its fields.
    pub(crate) fn reference(&self) -> String {
        let fields = std::iter::once(&self.to).chain(self.rest());
        let fields: Vec<&str> = fields.map(|field| field.value.as_str()).collect();
        fields.join(" ")
    }

    pub(crate) fn resolved_id(&self) -> Option<&str> {
        match self.resolved.as_ref()? {
            Resolved::ByNumber(id) | Resolved::ByFields { id, .. } => Some(id),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Withdrawn,
    /// The identifier was replaced by another one. A correction beside a text isn't this.
    Replaced,
}

/// What one file says about one document, or one row of a publisher's list. Leave out what the file
/// doesn't state: `Record { id, ..Record::default() }`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Record {
    /// The publisher's identifier. A printed number that two documents share isn't one.
    pub id: Option<Stated>,
    pub kind: Option<Stated>,
    /// The publisher's own name for the edition, such as `2019`.
    pub edition: Option<Stated>,
    /// The language of the text, as a code such as `en` or `pt-PT`.
    pub language: Option<Stated>,
    /// The name of the file this is about, when that is another file.
    pub file: Option<Stated>,
    /// The SHA-256 or SHA-512 the publisher states for that other file.
    pub digest: Option<Stated>,
    /// Where it can be found in print, such as `Stb. 2026, 34`. Not an address and no identifier.
    pub places: Vec<Stated>,
    pub dates: Vec<(DateRole, Stated)>,
    pub applies: Vec<Applies>,
    pub mark: Option<(Mark, Stated)>,
    pub text: Option<Text>,
    pub unread: Vec<Unread>,
    pub links: Vec<Link>,
}

/// One record for a file of a document, one for each row of a publisher's list.
pub type ReadRecords = dyn Fn(&[u8]) -> Result<Result<Vec<Record>, Unreadable>, String>;

/// The words in one box of a PDF, found by another route than `ReadRecords`, such as recognising
/// the letters in a picture of the page.
pub type ReadPage = dyn Fn(&[u8], &Region) -> Result<String, String>;

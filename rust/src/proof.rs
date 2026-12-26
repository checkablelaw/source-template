//! Compares what a reader says about a document or link with the file, place by place.

use crate::date::is_day;
use crate::json::Value;
use crate::record::{
    Detail, Extent, MadeBy, Place, ReadPage, Record, Region, Stated, Text, Unread,
};
use crate::records::{Profile, is_language};
use crate::scan::{elements, html_elements};
use crate::source::{Finding, one_line};
use crate::xml::plain;
use std::collections::HashSet;

/// What the first bytes of a file say it is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Markup,
    Json,
    Pdf,
    Other,
}

impl Format {
    pub fn of(data: &[u8]) -> Format {
        let start = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
        match start.trim_ascii_start().first() {
            Some(b'<') => Format::Markup,
            Some(b'{' | b'[') => Format::Json,
            _ if data.starts_with(b"%PDF-") => Format::Pdf,
            _ => Format::Other,
        }
    }
}

/// The letters and digits of a text. Two routes to a page never agree on its spaces and hyphens.
pub fn letters(words: &str) -> String {
    let own = words.chars().filter(|c| c.is_alphanumeric());
    own.flat_map(char::to_lowercase).collect()
}

/// Each month in English and Dutch.
const MONTHS: [[&str; 2]; 12] = [
    ["january", "januari"],
    ["february", "februari"],
    ["march", "maart"],
    ["april", "april"],
    ["may", "mei"],
    ["june", "juni"],
    ["july", "juli"],
    ["august", "augustus"],
    ["september", "september"],
    ["october", "oktober"],
    ["november", "november"],
    ["december", "december"],
];

/// A day written as `4 maart 2031` or `4 March 2031`, with the whole name of the month.
fn day_in_words(written: &str) -> Option<String> {
    let words: Vec<&str> = written.split_whitespace().collect();
    let [day, month, year] = words[..] else {
        return None;
    };
    let month = month.to_lowercase();
    let month = MONTHS.iter().position(|own| own.contains(&&*month))? + 1;
    let day = (day.len() <= 2).then(|| format!("{year}-{month:02}-{day:0>2}"))?;
    is_day(&day).then_some(day)
}

/// The day a publisher's date names. A form in which day and month could change places isn't one.
pub fn day_of(written: &str) -> Option<String> {
    if let Some(day) = day_in_words(written) {
        return Some(day);
    }
    let cut = |from: usize, to: usize| written.get(from..to);
    let marks = |mark: &str| cut(2, 3) == Some(mark) && cut(5, 6) == Some(mark);
    let day = match written.len() {
        8 => format!("{}-{}-{}", cut(0, 4)?, cut(4, 6)?, cut(6, 8)?),
        10 if marks(".") || marks("-") => {
            format!("{}-{}-{}", cut(6, 10)?, cut(3, 5)?, cut(0, 2)?)
        }
        10 => written.into(),
        _ if cut(10, 11) == Some("T") => cut(0, 10)?.into(),
        _ => return None,
    };
    is_day(&day).then_some(day)
}

/// Whether a value is a whole word, so that `stb-2099-1` isn't read in `stb-2099-1-n1`.
fn stands_alone(data: &[u8], start: usize, end: usize) -> bool {
    let word = |at: Option<usize>| {
        let byte = at.and_then(|at| data.get(at)).copied();
        byte.is_some_and(|b| b.is_ascii_alphanumeric() || b >= 0x80)
    };
    let mark = |at: Option<usize>, marks: &[u8]| {
        let byte = at.and_then(|at| data.get(at)).copied();
        byte.is_some_and(|b| marks.contains(&b))
    };
    let joined = |next: Option<usize>, after: Option<usize>| {
        word(next) || mark(next, b"-_") || (mark(next, b".:") && word(after))
    };
    !joined(start.checked_sub(1), start.checked_sub(2)) && !joined(Some(end), Some(end + 1))
}

/// Whether an identifier, after a first part without digits such as `kst`, holds only words of the
/// reference, in their order, and leaves out no number, letter or Roman numeral of it.
fn has_its_numbers(reference: &str, id: &str) -> bool {
    let parts = |text: &str| -> Vec<String> {
        let parts = text.split(|c: char| !c.is_alphanumeric());
        let parts = parts.filter(|part| !part.is_empty());
        parts.map(str::to_string).collect()
    };
    let (stated, own) = (parts(reference), parts(id));
    let has_digit = |part: &String| part.contains(|c: char| c.is_ascii_digit());
    let own = match own.first() {
        Some(first) if !has_digit(first) => &own[1..],
        _ => &own[..],
    };
    let same = |a: &String, b: &String| a.to_lowercase() == b.to_lowercase();
    let counts = |word: &&String| has_digit(word) || !word.contains(char::is_lowercase);
    let mut numbers = stated.iter().filter(counts);
    let mut words = stated.iter();
    let none_left_out = numbers.all(|word| own.iter().any(|part| same(part, word)));
    let in_order = own.iter().all(|part| words.any(|word| same(word, part)));
    own.iter().any(has_digit) && none_left_out && in_order
}

struct Proof<'a> {
    path: String,
    data: &'a [u8],
    format: Format,
    elements: HashSet<(usize, usize)>,
    page: Option<&'a ReadPage>,
    findings: Vec<Finding>,
}

/// Everything in a file's records that the file doesn't bear out. Values aren't printed, because
/// they come from the file and a CI log can be public.
pub fn unproven(
    path: &str,
    data: &[u8],
    records: &[Record],
    profile: Profile,
    page: Option<&ReadPage>,
) -> Result<Vec<Finding>, String> {
    let format = Format::of(data);
    let mut proof = Proof {
        path: one_line(path),
        data,
        format,
        elements: match format {
            Format::Markup => {
                let xml = elements(data);
                xml.or_else(|| html_elements(data)).unwrap_or_default()
            }
            _ => HashSet::new(),
        },
        page,
        findings: Vec::new(),
    };
    if format == Format::Json && Value::parse(data).is_err() {
        proof.findings.push(("json_not_whole", proof.path.clone()));
    }
    for record in records {
        proof.record(record, profile)?;
    }
    Ok(proof.findings)
}

impl Proof<'_> {
    fn wrong(&mut self, code: &'static str, what: &str, at: &Place) {
        let place = match at {
            Place::Bytes { start, end } => format!("{start} {end}"),
            Place::Page { regions, .. } => {
                let pages = regions.iter().map(|region| region.page.to_string());
                format!("page {}", pages.collect::<Vec<_>>().join(", "))
            }
        };
        let detail = format!("{}\t{what} {place}", self.path);
        self.findings.push((code, detail));
    }

    /// Whether these bytes are one whole element or object. Plain text has no such mark, and a PDF
    /// has its words nowhere in its bytes.
    fn whole(&self, start: usize, end: usize) -> bool {
        let Some(raw) = self.data.get(start..end).filter(|raw| !raw.is_empty()) else {
            return false;
        };
        match self.format {
            Format::Markup => self.elements.contains(&(start, end)),
            Format::Json => {
                let object = raw.starts_with(b"{") && raw.ends_with(b"}");
                object && Value::parse(raw).is_ok()
            }
            Format::Pdf => false,
            Format::Other => true,
        }
    }

    /// The words the reader found on a page have to be there for whoever looks a second time.
    fn page(&mut self, what: &str, at: &Place) -> Result<bool, String> {
        let Place::Page { regions, words } = at else {
            return Ok(true);
        };
        let boxed = |region: &Region| {
            let [left, top, right, bottom] = region.tenths;
            region.page > 0 && left < right && top < bottom
        };
        if self.format != Format::Pdf {
            self.wrong("page_in_a_file_without_pages", what, at);
            return Ok(false);
        }
        if regions.is_empty() || !regions.iter().all(boxed) || letters(words).is_empty() {
            self.wrong("region_not_a_box_with_words", what, at);
            return Ok(false);
        }
        let Some(read) = self.page else {
            return Ok(true);
        };
        let mut found = String::new();
        for region in regions {
            found += &read(self.data, region).map_err(|error| one_line(&error))?;
        }
        let same = letters(&found) == letters(words);
        if !same {
            self.wrong("page_has_other_words", what, at);
        }
        Ok(same)
    }

    fn stated(&mut self, what: &str, stated: &Stated) -> Result<(), String> {
        let right = match &stated.at {
            Place::Page { words, .. } => {
                if !self.page(what, &stated.at)? {
                    return Ok(());
                }
                *words == stated.value
            }
            Place::Bytes { start, end } => {
                let raw = self.data.get(*start..*end);
                let raw = raw.and_then(|raw| std::str::from_utf8(raw).ok());
                let own = raw.and_then(|raw| match self.format {
                    Format::Markup => plain(raw),
                    Format::Json => match Value::parse(format!("\"{raw}\"").as_bytes()) {
                        Ok(Value::String(value)) => Some(value),
                        _ => None,
                    },
                    Format::Pdf => None,
                    Format::Other => Some(raw.to_string()),
                });
                let same = own.is_some_and(|own| own == stated.value && !own.trim().is_empty());
                same && stands_alone(self.data, *start, *end)
            }
        };
        if !right {
            self.wrong("not_stated_there", what, &stated.at);
        }
        Ok(())
    }

    /// A passage or a link: one whole element, or a place on a page.
    fn piece(&mut self, code: &'static str, what: &str, at: &Place) -> Result<(), String> {
        match at {
            Place::Bytes { start, end } if !self.whole(*start, *end) => self.wrong(code, what, at),
            _ => {
                self.page(what, at)?;
            }
        }
        Ok(())
    }

    fn record(&mut self, record: &Record, profile: Profile) -> Result<(), String> {
        for (what, value) in [
            ("id", &record.id),
            ("kind", &record.kind),
            ("edition", &record.edition),
            ("language", &record.language),
            ("file", &record.file),
            ("digest", &record.digest),
        ] {
            if let Some(value) = value {
                self.stated(what, value)?;
            }
        }
        for place in &record.places {
            self.stated("place", place)?;
        }
        if let Some((_, value)) = &record.mark {
            self.stated("mark", value)?;
        }
        for (role, value) in &record.dates {
            self.stated(role.name(), value)?;
            if day_of(&value.value).is_none() {
                self.wrong("date_not_understood", role.name(), &value.at);
            }
        }
        for applies in &record.applies {
            self.stated("first day", &applies.from)?;
            self.stated("condition", &applies.condition)?;
        }
        for unread in &record.unread {
            if unread.what.trim().is_empty() {
                let detail = format!("{}\tan unread part has no name", self.path);
                self.findings.push(("unread_without_name", detail));
            }
            if let Some(at @ Place::Bytes { start, end }) = &unread.at
                && !self.whole(*start, *end)
            {
                self.wrong("unread_is_not_one_element", "unread", at);
            }
        }
        self.links(record, profile)?;
        self.text(record)
    }

    fn links(&mut self, record: &Record, profile: Profile) -> Result<(), String> {
        for link in &record.links {
            let whole = link.to.at.clone();
            for at in &link.at {
                self.piece("link_is_not_one_element", "link", at)?;
            }
            let ends = [
                ("link from", link.from.as_ref()),
                ("link kind", Some(&link.kind)),
                ("link to", Some(&link.to)),
                ("link maker", link.maker.as_ref()),
            ];
            let rest = link.rest().iter().map(|field| ("link to", Some(field)));
            let details = link.details.iter();
            let details = details.map(|(detail, value)| (detail.names()[1], Some(value)));
            for (what, value) in ends.into_iter().chain(rest).chain(details) {
                let Some(value) = value else { continue };
                self.stated(what, value)?;
                if !link.at.iter().any(|at| lies_in(&value.at, at)) {
                    self.wrong("link_stated_elsewhere", what, &value.at);
                }
            }
            for (detail, value) in &link.details {
                let is_day = matches!(detail, Detail::FromDate(_) | Detail::ToAsKnownOn);
                if is_day && day_of(&value.value).is_none() {
                    self.wrong("date_not_understood", detail.names()[1], &value.at);
                }
            }
            if link.from.is_none() && profile == Profile::Relation {
                self.wrong("link_without_from", "link", &whole);
            }
            if let MadeBy::Another(name) = &link.made_by
                && (name.trim().is_empty() || link.maker.is_none())
            {
                self.wrong("copied_link_without_its_maker", "link", &whole);
            }
            if let Some(id) = link.resolved_id()
                && !has_its_numbers(&link.reference(), id)
            {
                self.wrong("resolved_to_another_number", "link", &whole);
            }
        }
        Ok(())
    }

    /// The passage and what was left out make up the element again, in that order and without a gap.
    /// Whether the cut is in the right place, nothing here can tell.
    fn shortened(&mut self, at: &Place, element: (usize, usize), left_out: (usize, usize)) {
        let parts = match at {
            Place::Bytes { start, end } if self.format == Format::Markup => (*start, *end),
            _ => return self.wrong("shortened_outside_xml", "passage", at),
        };
        if (parts.0, left_out.1) != element || parts.1 != left_out.0 {
            return self.wrong("parts_are_not_the_element", "passage", at);
        }
        let begins = |&(start, end): &(usize, usize)| {
            start == left_out.0 && element.0 < start && end <= element.1
        };
        if !self.elements.iter().any(begins) {
            return self.wrong("cut_is_not_before_an_element", "passage", at);
        }
        let empty = |(start, end)| !has_words(&self.data[start..end]);
        if empty(parts) || empty(left_out) {
            self.wrong("shortened_part_without_words", "passage", at);
        }
    }

    /// Whoever reads the paragraphs takes them for the whole text, so no word may be missing.
    fn paragraphs(&mut self, text: &Text, unread: &[Unread]) -> Result<(), String> {
        let mut last = 0;
        for at in &text.paragraphs {
            self.piece("paragraph_is_not_one_element", "paragraph", at)?;
            if let Place::Bytes { start, end } = at {
                if *start < last {
                    self.wrong("paragraphs_not_in_order", "paragraph", at);
                }
                let own = self.data.get(*start..*end).unwrap_or_default();
                if self.format == Format::Markup && !has(own, |c| !c.is_whitespace()) {
                    self.wrong("paragraph_without_words", "paragraph", at);
                }
                last = *end;
            }
        }
        if text.paragraphs.is_empty() || self.format != Format::Markup {
            return Ok(());
        }
        let named = unread.iter().filter_map(|part| part.at.as_ref());
        let known: Vec<&Place> = text.paragraphs.iter().chain(named).collect();
        for (start, end) in words_outside(self.data, text.inside, &known) {
            let at = Place::Bytes { start, end };
            self.wrong("words_outside_every_paragraph", "text", &at);
        }
        Ok(())
    }

    fn text(&mut self, record: &Record) -> Result<(), String> {
        let Some(text) = &record.text else {
            return Ok(());
        };
        if let Some((start, end)) = text.inside
            && !self.whole(start, end)
        {
            let at = Place::Bytes { start, end };
            self.wrong("text_is_not_one_element", "text", &at);
        }
        self.paragraphs(text, &record.unread)?;
        let around = text.inside.map(|(start, end)| Place::Bytes { start, end });
        let mut places: Vec<Place> = text.commencement.clone();
        for passage in &text.passages {
            places.push(match passage.extent {
                Extent::Shortened { element, left_out } => {
                    self.shortened(&passage.at, element, left_out);
                    let (start, end) = element;
                    Place::Bytes { start, end }
                }
                _ => passage.at.clone(),
            });
        }
        for at in &places {
            self.piece("passage_is_not_one_element", "passage", at)?;
            if around.as_ref().is_some_and(|around| !lies_in(at, around)) {
                self.wrong("passage_outside_the_text", "passage", at);
            }
        }
        for passage in &text.passages {
            let blank = passage.labels.iter().any(|label| label.trim().is_empty());
            if blank || passage.labels.is_empty() {
                self.wrong("passage_without_number", "passage", &passage.at);
            }
            if let Some(language) = &passage.language {
                self.stated("language", language)?;
                if !is_language(&language.value) {
                    self.wrong("not_a_language_code", "language", &language.at);
                }
            }
            if passage.reasons.iter().any(|own| own.trim().is_empty()) {
                self.wrong("reason_without_words", "passage", &passage.at);
            }
            if passage.extent == Extent::EndNotCertain && passage.reasons.is_empty() {
                self.wrong("uncertain_end_without_reason", "passage", &passage.at);
            }
        }
        Ok(())
    }
}

/// The parts of a text in XML with words that stand in none of these places.
pub fn words_outside(
    data: &[u8],
    inside: Option<(usize, usize)>,
    places: &[&Place],
) -> Vec<(usize, usize)> {
    let (mut at, end) = inside.unwrap_or((0, data.len()));
    let own = places.iter().filter_map(|place| match place {
        Place::Bytes { start, end } => Some((*start, *end)),
        Place::Page { .. } => None,
    });
    let mut own: Vec<_> = own.filter(|(start, _)| (at..end).contains(start)).collect();
    own.sort();
    own.push((end, end));
    let mut found = Vec::new();
    for (start, stop) in own {
        if data.get(at..start).is_some_and(has_words) {
            found.push((at, start));
        }
        at = at.max(stop);
    }
    found
}

/// Whether a piece of XML, whole or not, has a letter or digit outside its tags and comments.
fn has_words(raw: &[u8]) -> bool {
    has(raw, char::is_alphanumeric)
}

/// Whether a piece of XML has such a character outside its tags and comments.
fn has(raw: &[u8], wanted: fn(char) -> bool) -> bool {
    let raw = String::from_utf8_lossy(raw);
    let mut rest = &*raw;
    loop {
        let (text, markup) = rest.split_at(rest.find('<').unwrap_or(rest.len()));
        // `&#160;` is a space, whatever digits it's written with.
        let words = plain(text).unwrap_or(text.into());
        if words.chars().any(wanted) {
            return true;
        }
        let end = match markup {
            "" => return false,
            markup if markup.starts_with("<!--") => "-->",
            markup if markup.starts_with("<![CDATA[") => {
                let (inside, after) = markup[9..].split_once("]]>").unwrap_or((&markup[9..], ""));
                if inside.chars().any(wanted) {
                    return true;
                }
                rest = after;
                continue;
            }
            _ => ">",
        };
        rest = markup.split_once(end).map_or("", |(_, rest)| rest);
    }
}

pub fn lies_in(inner: &Place, outer: &Place) -> bool {
    match (inner, outer) {
        (Place::Bytes { start, end }, Place::Bytes { start: a, end: b }) => a <= start && end <= b,
        (Place::Page { regions: inner, .. }, Place::Page { regions: outer, .. }) => {
            let holds = |a: &Region, b: &Region| {
                let [left, top, right, bottom] = a.tenths;
                let [l, t, r, b_] = b.tenths;
                a.page == b.page && left <= l && top <= t && r <= right && b_ <= bottom
            };
            inner
                .iter()
                .all(|own| outer.iter().any(|around| holds(around, own)))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Json;
    use crate::record::{Basis, Link, Passage, Resolved};

    fn codes(data: &[u8], record: Record, page: Option<&ReadPage>) -> Vec<&'static str> {
        let findings = unproven("a", data, &[record], Profile::Document, page).unwrap();
        findings.into_iter().map(|(code, _)| code).collect()
    }

    fn passage(at: Place) -> Record {
        let passage = Passage {
            labels: vec!["1".into()],
            at,
            basis: Basis::Marked,
            extent: Extent::Whole,
            language: None,
            reasons: Vec::new(),
        };
        let text = Text {
            inside: None,
            passages: vec![passage],
            paragraphs: Vec::new(),
            commencement: Vec::new(),
        };
        Record {
            text: Some(text),
            ..Record::default()
        }
    }

    #[test]
    fn a_value_or_passage_moved_by_one_byte_is_refused() {
        let data = b"<a id='stb-1-n1'><p>One.</p></a>";
        for (start, end, right) in [
            (17, 28, true),
            (17, 27, false),
            (18, 28, false),
            (0, 32, true),
        ] {
            let found = codes(data, passage(Place::Bytes { start, end }), None);
            assert_eq!(found.is_empty(), right, "{start} {end}: {found:?}");
        }
        for (start, end, right) in [(7, 15, true), (7, 12, false), (8, 15, false)] {
            let value = String::from_utf8(data[start..end].to_vec()).unwrap();
            let at = Place::Bytes { start, end };
            let id = Some(Stated { value, at });
            let found = codes(
                data,
                Record {
                    id,
                    ..Record::default()
                },
                None,
            );
            assert_eq!(found.is_empty(), right, "{start} {end}: {found:?}");
        }
    }

    #[test]
    fn an_uncertain_end_needs_a_reason_in_words() {
        let data = b"<a><p>One.</p></a>";
        let check = |extent, reasons: &[&str]| {
            let mut record = passage(Place::Bytes { start: 3, end: 14 });
            let own = &mut record.text.as_mut().unwrap().passages[0];
            own.extent = extent;
            own.reasons = reasons.iter().map(|own| own.to_string()).collect();
            codes(data, record, None)
        };
        let none: [&str; 0] = [];
        assert_eq!(check(Extent::EndNotCertain, &["a heading"]), none);
        assert_eq!(check(Extent::Whole, &["may be quoted"]), none);
        assert_eq!(
            check(Extent::EndNotCertain, &[]),
            ["uncertain_end_without_reason"]
        );
        for extent in [Extent::EndNotCertain, Extent::Whole] {
            assert_eq!(check(extent, &["one", " "]), ["reason_without_words"]);
        }
    }

    /// The Court's HTML pages leave `META`, `LINK` and `BR` open, as HTML allows, and close every `P`.
    #[test]
    fn a_closed_paragraph_is_one_element_in_html_with_open_void_elements() {
        let html = "<HTML><HEAD><META charset=UTF-8><LINK HREF='a.css'></HEAD><BODY><P>1  One<BR>lantern.</P><P>2  Two.</P></BODY></HTML>";
        let start = html.find("<P>1").unwrap();
        let end = html.find("<P>2").unwrap();
        let found = codes(html.as_bytes(), passage(Place::Bytes { start, end }), None);
        assert!(found.is_empty(), "{found:?}");
        for (from, to) in [
            ("<HTML>", "<PAGE>"),
            ("One<BR>lantern", "One<P>lantern"),
            ("</P></BODY>", "</BODY>"),
        ] {
            let broken = html.replacen(from, to, 1).replace(
                "</HTML>",
                if to == "<PAGE>" { "</PAGE>" } else { "</HTML>" },
            );
            let start = broken.find("<P>1").unwrap();
            let end = broken.find("<P>2").unwrap();
            let found = codes(
                broken.as_bytes(),
                passage(Place::Bytes { start, end }),
                None,
            );
            assert_eq!(found, ["passage_is_not_one_element"], "{to}");
        }
        for (start, end) in [(start, end - 1), (start + 1, end), (start, end + 1)] {
            let found = codes(html.as_bytes(), passage(Place::Bytes { start, end }), None);
            assert_eq!(found, ["passage_is_not_one_element"], "{start} {end}");
        }
    }

    #[test]
    fn a_shortened_passage_and_its_rest_make_up_one_element() {
        let xml = "<t><s><n>1</n><p>One, and <i>on</i>.</p><p> </p><h><p>Next</p></h><p/></s><s>Two</s></t>";
        let place = |text: &str| xml.find(text).unwrap();
        let (start, end) = (place("<s>"), place("<s>Two"));
        let (cut, blank, whole) = (place("<h>"), place("<p> "), (start, end));
        let check = |at: (usize, usize), element, left_out| {
            let (start, end) = at;
            let mut record = passage(Place::Bytes { start, end });
            let text = record.text.as_mut().unwrap();
            text.passages[0].extent = Extent::Shortened { element, left_out };
            codes(xml.as_bytes(), record, None)
        };
        let none: [&str; 0] = [];
        assert_eq!(check((start, cut), whole, (cut, end)), none);
        // Right in form. Only a case can show that the blank line, or the text, was left out.
        assert_eq!(check((start, blank), whole, (blank, end)), none);
        assert_eq!(
            check((start, place("<p>One")), whole, (place("<p>One"), end)),
            none
        );

        let parts = ["parts_are_not_the_element"];
        for (name, at, element, left_out) in [
            ("swapped", (cut, end), whole, (start, cut)),
            ("gap", (start, blank), whole, (cut, end)),
            ("overlap", (start, cut), whole, (blank, end)),
            ("no rest", (start, cut), whole, (cut, cut)),
            ("rest too short", (start, cut), whole, (cut, end - 1)),
            ("rest too long", (start, cut), whole, (cut, end + 1)),
            ("starts too late", (start + 3, cut), whole, (cut, end)),
        ] {
            assert_eq!(check(at, element, left_out), parts, "{name}");
        }
        for (name, cut) in [
            ("in a word", place("ext")),
            ("before a word", place("Next")),
            ("in a tag", cut + 1),
            ("before an end tag", place("</h>")),
            ("nothing left", end),
        ] {
            let found = check((start, cut), whole, (cut, end));
            assert_eq!(found, ["cut_is_not_before_an_element"], "{name}");
        }
        let around = (start, xml.len() - 4);
        assert_eq!(
            check((start, end), around, (end, around.1)),
            ["passage_is_not_one_element"],
            "two elements beside each other"
        );
        let number = place("<n>");
        for cut in [number, place("<p/>")] {
            let found = check((start, cut), whole, (cut, end));
            assert_eq!(found, ["shortened_part_without_words"], "{cut}");
        }
        // The same bytes called whole stay refused.
        let end = cut;
        let whole = codes(xml.as_bytes(), passage(Place::Bytes { start, end }), None);
        assert_eq!(whole, ["passage_is_not_one_element"]);
    }

    #[test]
    fn only_xml_has_a_shortened_passage() {
        for data in [&br#"{"a": {"b": "c"}}"#[..], b"%PDF-1.4 a", b"plain words"] {
            let mut record = passage(Place::Bytes { start: 0, end: 6 });
            record.text.as_mut().unwrap().passages[0].extent = Extent::Shortened {
                element: (0, data.len()),
                left_out: (6, data.len()),
            };
            let found = codes(data, record, None);
            assert!(found.contains(&"shortened_outside_xml"), "{found:?}");
        }
    }

    #[test]
    fn a_link_over_two_rows_needs_every_end_in_its_own_rows() {
        let data = r#"[{"a": "x"}, {"b": "café"}, {"c": "y"}]"#.as_bytes();
        let rows = Json::parse(data).unwrap();
        let [one, two, three] = rows.items() else {
            panic!("three rows");
        };
        let stated = |row: &Json, name| Stated::json(row.get(name).unwrap()).unwrap();
        let link = |at: Vec<Place>| Link {
            from: Some(stated(one, "a")),
            kind: stated(two, "b"),
            to: stated(three, "c"),
            resolved: None,
            made_by: MadeBy::NotStated,
            maker: None,
            details: Vec::new(),
            at,
        };
        let record = |at| Record {
            links: vec![link(at)],
            ..Record::default()
        };
        let all = [one, two, three].map(Place::object);
        assert!(codes(data, record(all.to_vec()), None).is_empty());
        assert_eq!(
            codes(data, record(all[..2].to_vec()), None),
            ["link_stated_elsewhere"]
        );
        let (start, end) = (one.start, two.end);
        let across = vec![Place::Bytes { start, end }, all[2].clone()];
        assert_eq!(
            codes(data, record(across), None),
            ["link_is_not_one_element"]
        );
    }

    #[test]
    fn a_reference_over_two_fields_needs_both_of_them() {
        let data = br#"[{"kind": "annex to", "file": "90002"}, {"number": "B"}]"#;
        let rows = Json::parse(data).unwrap();
        let [first, second] = rows.items() else {
            panic!("two rows");
        };
        let stated = |row: &Json, name| Stated::json(row.get(name).unwrap()).unwrap();
        let link = |id: &str, rest: Vec<Stated>, at: &[&Json]| Record {
            links: vec![Link {
                from: None,
                kind: stated(first, "kind"),
                to: stated(first, "file"),
                resolved: Some(Resolved::ByFields {
                    id: id.into(),
                    rest,
                }),
                made_by: MadeBy::Publisher,
                maker: None,
                details: Vec::new(),
                at: at.iter().map(|row| Place::object(row)).collect(),
            }],
            ..Record::default()
        };
        let number = || vec![stated(second, "number")];
        let both = [first, second];
        let mut moved = stated(second, "number");
        moved.value = "C".into();
        for (record, wanted) in [
            (link("kst-90002-B", number(), &both), None),
            (
                link("kst-90002-B", vec![], &both),
                Some("resolved_to_another_number"),
            ),
            (
                link("kst-90002", number(), &both),
                Some("resolved_to_another_number"),
            ),
            (
                link("kst-B-90002", number(), &both),
                Some("resolved_to_another_number"),
            ),
            (
                link("kst-90002-B", number(), &both[..1]),
                Some("link_stated_elsewhere"),
            ),
            (
                link("kst-90002-C", vec![moved], &both),
                Some("not_stated_there"),
            ),
        ] {
            assert_eq!(codes(data, record, None), Vec::from_iter(wanted));
        }
    }

    #[test]
    fn an_identifier_has_every_number_of_its_reference() {
        for (reference, id, right) in [
            ("90002 nr. B", "kst-90002-B", true),
            ("90003 VIII nr. 13", "kst-90003-VIII-13", true),
            ("90003 VIII nr. 13", "kst-90003-13", false),
            ("90001 nr. 7 B", "kst-90001-7", false),
            ("90001 nr. 7 en 8", "kst-90001-7", false),
            ("90001 nr. 7", "kst-90001-8", false),
            ("90001 nr. 7", "kst-7-90001", false),
            ("90001 nr. 7", "kst", false),
            ("nr. 7", "90001-7", false),
        ] {
            assert_eq!(has_its_numbers(reference, id), right, "{reference} {id}");
        }
    }

    #[test]
    fn words_on_a_page_have_to_be_read_there_again() {
        let place = |right| Place::Page {
            regions: vec![
                Region::points(1, [72.0, 130.0, right, 145.0]),
                Region::points(2, [72.0, 50.0, 90.0, 60.0]),
            ],
            words: "A kite has a tail.".into(),
        };
        let second = |_: &[u8], region: &Region| -> Result<String, String> {
            Ok(match region.page {
                1 => "A kite has".into(),
                _ => " a tail .".into(),
            })
        };
        let other = |_: &[u8], _: &Region| -> Result<String, String> { Ok("A kite".into()) };
        let pdf = b"%PDF-1.4 1. A kite has a tail.";
        assert!(codes(pdf, passage(place(180.0)), Some(&second)).is_empty());
        assert_eq!(
            codes(pdf, passage(place(180.0)), Some(&other)),
            ["page_has_other_words"]
        );
        assert_eq!(
            codes(pdf, passage(place(72.0)), Some(&second)),
            ["region_not_a_box_with_words"]
        );
        assert_eq!(
            codes(b"<a/>", passage(place(180.0)), None),
            ["page_in_a_file_without_pages"]
        );
        let bytes = Place::Bytes { start: 9, end: 30 };
        assert_eq!(
            codes(pdf, passage(bytes), None),
            ["passage_is_not_one_element"]
        );
    }
}

//! A second reading that shares no code with `xml.rs` and `mapping.rs`.
//!
//! It walks over the tags without building a tree, takes its labels from `[reader.second]` in
//! `Source.toml`, and says what every byte of the file is.

use crate::Status;
use crate::conf::{ArticleSpan, Marks, Section, is_name};
use std::collections::HashSet;

/// A part of a file as the second reading sees it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Part {
    pub start: usize,
    pub end: usize,
    pub article: Option<String>,
    pub paragraph: Option<String>,
    /// True only when nobody could ask for anything in it, such as markup or a title. Never for an
    /// annex.
    pub no_law: bool,
    /// Of an article or paragraph, worked out again from the file. `Unknown` for any other part.
    pub status: Status,
}

#[derive(Debug)]
pub struct Scan {
    pub article: String,
    span: Option<ArticleSpan>,
    /// `@number`, or the name of the first element inside that holds the number.
    pub article_number: Vec<String>,
    pub paragraph: Option<(String, Vec<String>)>,
    pub marks: Option<Marks>,
    pub no_law: Vec<String>,
    /// Elements whose articles belong to another text.
    pub skip: Vec<String>,
}

/// Where every element of a file starts and ends, or `None` when its tags don't pair up. It checks
/// the places of a reader that nobody read again.
pub fn elements(data: &[u8]) -> Option<HashSet<(usize, usize)>> {
    paired(data, &[])
}

/// As `elements`, for a page in HTML that isn't XML too: `<br>` and the other elements that HTML
/// never closes stand alone. Every other tag still has to pair up.
pub fn html_elements(data: &[u8]) -> Option<HashSet<(usize, usize)>> {
    const NEVER_CLOSED: [&str; 13] = [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source",
        "track", "wbr",
    ];
    let mut at = 0;
    while let Some((start, end)) = markup_at(data, at)? {
        let tag = &data[start..end];
        if !tag.starts_with(b"<!") && !tag.starts_with(b"<?") {
            let html = name_in(tag).eq_ignore_ascii_case(b"html");
            return html.then(|| paired(data, &NEVER_CLOSED)).flatten();
        }
        at = end;
    }
    None
}

fn paired(data: &[u8], alone: &[&str]) -> Option<HashSet<(usize, usize)>> {
    let stands_alone = |name: &[u8]| {
        alone
            .iter()
            .any(|a| name.eq_ignore_ascii_case(a.as_bytes()))
    };
    let mut found = HashSet::new();
    let mut open: Vec<(&[u8], usize)> = Vec::new();
    let mut at = 0;
    while let Some((start, end)) = markup_at(data, at)? {
        at = end;
        let rest = &data[start..end];
        if rest.starts_with(b"<!") || rest.starts_with(b"<?") {
            continue;
        }
        let name = name_in(rest);
        if rest.starts_with(b"</") {
            let (_, start) = open.pop().filter(|(own, _)| *own == name)?;
            found.insert((start, end));
        } else if rest.ends_with(b"/>") || stands_alone(name) {
            found.insert((start, end));
        } else {
            open.push((name, start));
        }
    }
    (open.is_empty() && !found.is_empty()).then_some(found)
}

/// Whether an element with this name is in the file.
pub fn occurs(data: &[u8], name: &str) -> bool {
    let mut at = 0;
    while let Some(Some((start, end))) = markup_at(data, at) {
        if name_in(&data[start..end]) == name.as_bytes() {
            return true;
        }
        at = end;
    }
    false
}

/// The next markup from `at`, as `Some(None)` at the end of the file and `None` when it's unclosed.
#[allow(clippy::option_option)]
pub fn markup_at(data: &[u8], at: usize) -> Option<Option<(usize, usize)>> {
    let Some(start) = position(data, at, b"<") else {
        return Some(None);
    };
    let end = match &data[start..] {
        [b'<', b'!', b'-', b'-', ..] => position(data, start + 4, b"-->")? + 3,
        [b'<', b'!', b'[', ..] => position(data, start, b"]]>")? + 3,
        [b'<', b'?', ..] => position(data, start, b"?>")? + 2,
        _ => tag_end(data, start)?,
    };
    Some(Some((start, end)))
}

pub fn name_in(tag: &[u8]) -> &[u8] {
    let name = &tag[1 + usize::from(tag.starts_with(b"</"))..tag.len() - 1];
    let length = name.iter().take_while(|b| !b" \t\r\n/".contains(b)).count();
    &name[..length]
}

struct Open<'a> {
    name: &'a [u8],
    start: usize,
    inside: usize,
    number: Option<String>,
    /// The publisher's mark in its opening tag.
    mark: Option<&'a [u8]>,
    /// Something in it is a part of its own.
    divided: bool,
    holds_units: bool,
    children: usize,
    content: std::ops::Range<usize>,
    /// The words directly in it.
    words: Vec<(usize, usize)>,
}

impl Scan {
    /// `[reader.second]`.
    pub fn new(own: &Section, span: Option<ArticleSpan>) -> Result<Self, String> {
        let unit = |at: Section| {
            let numbers = at.need_texts("number")?;
            let place = |number: &String| match is_name(number.strip_prefix('@').unwrap_or(number))
            {
                true => Ok(()),
                false => Err(format!(
                    "'{}.number': '{number}' isn't an attribute such as \"@number\", or the name of the first element inside",
                    at.name
                )),
            };
            numbers.iter().try_for_each(place)?;
            Ok::<_, String>((at.need_name("element")?, numbers))
        };
        let (article, article_number) = unit(own.need_section("article")?)?;
        Ok(Scan {
            article,
            span,
            article_number,
            paragraph: own.section("paragraph").map(unit).transpose()?,
            marks: own.marks()?,
            no_law: own.names("no_law")?,
            skip: own.names("skip")?,
        })
    }

    /// Every part of the file, or what stopped it.
    pub fn parts(&self, data: &[u8]) -> Result<Vec<Part>, String> {
        let mut parts = Vec::new();
        let mut open: Vec<Open> = Vec::new();
        // How many elements are open around the one whose inside is passed over.
        let mut closed_off: Option<usize> = None;
        let (mut at, mut words_from) = (0, 0);
        loop {
            let next = markup_at(data, at).ok_or("unclosed markup")?;
            let Some((start, end)) = next else { break };
            let rest = &data[start..end];
            at = end;
            if closed_off.is_none()
                && self.span.is_some()
                && open
                    .last()
                    .is_some_and(|parent| parent.name == self.article.as_bytes())
                && (!data[words_from..start].trim_ascii().is_empty()
                    || rest.starts_with(b"<!")
                    || rest.starts_with(b"<?"))
            {
                return Err(format!(
                    "unexpected content beside article children at byte {words_from}"
                ));
            }
            if rest.starts_with(b"<![") {
                continue;
            }
            if let Some(around) = open.last_mut()
                && !data[words_from..start].trim_ascii().is_empty()
            {
                around.words.push((words_from, start));
            }
            words_from = end;
            if rest.starts_with(b"<!") || rest.starts_with(b"<?") {
                // A DOCTYPE isn't a part, so it stays unaccounted for.
                if closed_off.is_none() && (rest.starts_with(b"<!--") || rest.starts_with(b"<?")) {
                    parts.push(markup(start, end));
                    if let Some(around) = open.last_mut() {
                        around.divided = true;
                    }
                }
                continue;
            }
            let closing = rest.starts_with(b"</");
            let name = name_in(rest);
            let self_closing = !closing && rest.ends_with(b"/>");
            if !closing {
                if let Some(span) = &self.span
                    && name == span.metadata.as_bytes()
                    && open.iter().rev().skip(1).any(|ancestor| {
                        ancestor.name == self.article.as_bytes()
                            && (1..=span.content.len()).contains(&ancestor.children)
                    })
                {
                    return Err(format!("metadata inside article content at byte {start}"));
                }
                let mut metadata = false;
                if let Some(around) = open.last_mut() {
                    if closed_off.is_none()
                        && around.name == self.article.as_bytes()
                        && let Some(span) = &self.span
                    {
                        let expected = span.content.get(around.children);
                        metadata = around.children == span.content.len();
                        if around.children > span.content.len()
                            || name != expected.unwrap_or(&span.metadata).as_bytes()
                        {
                            return Err(format!("unexpected article child at byte {start}"));
                        }
                        if around.children == 0 {
                            around.content.start = start;
                        }
                        around.children += 1;
                    }
                    around.divided = true;
                    around.holds_units |=
                        self.is_paragraph(name) || name == self.article.as_bytes();
                }
                open.push(Open {
                    name,
                    start,
                    inside: end,
                    number: None,
                    mark: self
                        .marks
                        .as_ref()
                        .and_then(|marks| in_tag(rest, &marks.attribute)),
                    divided: false,
                    holds_units: false,
                    children: 0,
                    content: 0..0,
                    words: Vec::new(),
                });
                let passed = metadata
                    || self.is_paragraph(name)
                    || self.no_law.iter().any(|n| n.as_bytes() == name)
                    || self.skip.iter().any(|n| n.as_bytes() == name);
                if closed_off.is_none() {
                    let numbers = match () {
                        _ if name == self.article.as_bytes() => &self.article_number[..],
                        _ if self.is_paragraph(name) => self
                            .paragraph
                            .as_ref()
                            .map_or(&[][..], |(_, numbers)| numbers),
                        _ => &[],
                    };
                    let number = numbers
                        .iter()
                        .find_map(|n| label(data, start, end, n, &self.paragraph));
                    if let Some(this) = open.last_mut() {
                        this.number = number;
                    }
                    if passed {
                        closed_off = Some(open.len());
                    }
                }
            }
            if closing || self_closing {
                let depth = open.len();
                let this = open.pop().filter(|open| open.name == name);
                let this = this.ok_or(format!("a closing tag that fits no tag at byte {start}"))?;
                let tag = if self_closing { end } else { start };
                match closed_off {
                    Some(around) if depth > around => {}
                    _ => {
                        closed_off = None;
                        if let Some(parent) = open.last_mut()
                            && parent.name == self.article.as_bytes()
                            && let Some(span) = &self.span
                        {
                            if parent.children > span.content.len() {
                                parts.push(markup(this.start, end));
                                continue;
                            }
                            parent.content.end = end;
                        }
                        self.close(&open, this, tag, end, &mut parts)?;
                    }
                }
            }
        }
        match open.is_empty() {
            true => Ok(parts),
            false => Err("the file ends inside an element".into()),
        }
    }

    fn is_paragraph(&self, name: &[u8]) -> bool {
        let paragraph = self.paragraph.as_ref();
        paragraph.is_some_and(|(element, _)| element.as_bytes() == name)
    }

    /// Goes down from the outermost element to the unit. A mark that takes text out of force holds
    /// for everything below it, and one that says current only for the article that has it.
    fn status(&self, around: &[Open], this: &Open) -> Result<Status, String> {
        let Some(marks) = &self.marks else {
            return Ok(Status::Unknown);
        };
        let (mut repealed, mut later, mut current) = (false, false, false);
        for open in around.iter().chain([this]) {
            let is_article = open.name == self.article.as_bytes();
            current &= !is_article;
            let Some(mark) = open.mark else { continue };
            match marks.status(mark) {
                Some(Status::Repealed) => repealed = true,
                Some(Status::NotYetInForce) => later = true,
                Some(_) => current |= is_article,
                None => {
                    let at = open.start;
                    return Err(format!(
                        "a status [reader.second] doesn't have at byte {at}"
                    ));
                }
            }
        }
        Ok(match (repealed, later, current) {
            (true, ..) => Status::Repealed,
            (_, true, _) => Status::NotYetInForce,
            (.., true) => Status::Current,
            _ => Status::Unknown,
        })
    }

    fn close(
        &self,
        around: &[Open],
        this: Open,
        tag: usize,
        end: usize,
        parts: &mut Vec<Part>,
    ) -> Result<(), String> {
        let whole = |article: Option<String>, paragraph, status| Part {
            start: this.start,
            end,
            article,
            paragraph,
            no_law: false,
            status,
        };
        if self.no_law.iter().any(|name| name.as_bytes() == this.name) {
            parts.push(markup(this.start, end));
            return Ok(());
        }
        if self.is_paragraph(this.name) {
            let article = around.iter().rfind(|o| o.name == self.article.as_bytes());
            let article = article.and_then(|article| article.number.clone());
            let labels = article.zip(this.number.clone());
            let status = match labels {
                Some(_) => self.status(around, &this)?,
                None => Status::Unknown,
            };
            let (article, paragraph) = labels.unzip();
            parts.push(whole(article, paragraph, status));
            return Ok(());
        }
        if this.divided && !self.skip.iter().any(|name| name.as_bytes() == this.name) {
            parts.push(markup(this.start, this.inside));
            if tag < end {
                parts.push(markup(tag, end));
            }
            // Beside an article or paragraph they stay unaccounted for: that could be a unit whose
            // element has another name.
            if !this.holds_units {
                parts.extend(this.words.iter().map(|&(start, end)| Part {
                    no_law: false,
                    ..markup(start, end)
                }));
            }
        }
        if this.name == self.article.as_bytes() {
            let status = match this.number {
                Some(_) => self.status(around, &this)?,
                None => Status::Unknown,
            };
            let mut article = whole(this.number.clone(), None, status);
            if let Some(span) = &self.span {
                if this.children != span.content.len() + 1 {
                    return Err(format!("missing article child at byte {tag}"));
                }
                article.start = this.content.start;
                article.end = this.content.end;
            }
            parts.push(article);
        } else if !around.is_empty() {
            parts.push(whole(None, None, Status::Unknown));
        }
        Ok(())
    }
}

fn markup(start: usize, end: usize) -> Part {
    Part {
        start,
        end,
        article: None,
        paragraph: None,
        no_law: true,
        status: Status::Unknown,
    }
}

pub fn position(data: &[u8], from: usize, wanted: &[u8]) -> Option<usize> {
    let found = data[from..].windows(wanted.len()).position(|w| w == wanted);
    found.map(|at| from + at)
}

/// The byte after a tag's `>`. One inside quotes doesn't end it.
fn tag_end(data: &[u8], start: usize) -> Option<usize> {
    let mut quote = None;
    for (at, &byte) in data.iter().enumerate().skip(start + 1) {
        match quote {
            Some(open) if byte == open => quote = None,
            Some(_) => {}
            None if byte == b'>' => return Some(at + 1),
            None if byte == b'"' || byte == b'\'' => quote = Some(byte),
            None => {}
        }
    }
    None
}

/// The value of this attribute as it stands in the tag.
fn in_tag<'a>(tag: &'a [u8], attribute: &str) -> Option<&'a [u8]> {
    let mut from = 0;
    loop {
        let at = position(tag, from, attribute.as_bytes())?;
        let after = tag[at + attribute.len()..].trim_ascii_start();
        let quotes = tag[..at].iter().filter(|b| **b == b'"').count();
        if tag[at - 1].is_ascii_whitespace() && after.starts_with(b"=") && quotes % 2 == 0 {
            let value = after[1..].trim_ascii_start();
            let length = value[1..].iter().position(|b| *b == value[0])?;
            return Some(&value[1..=length]);
        }
        from = at + 1;
    }
}

/// The number of the unit whose opening tag is `data[start..end]`.
fn label(
    data: &[u8],
    start: usize,
    end: usize,
    number: &str,
    paragraph: &Option<(String, Vec<String>)>,
) -> Option<String> {
    let raw = match number.strip_prefix('@') {
        Some(attribute) => in_tag(&data[start..end], attribute)?,
        None => {
            let opening = |name: &str| {
                let mut from = end;
                loop {
                    let at = position(data, from, format!("<{name}").as_bytes())?;
                    if b" \t\r\n/>".contains(data.get(at + 1 + name.len())?) {
                        break Some(at);
                    }
                    from = at + 1;
                }
            };
            let name = std::str::from_utf8(&data[start + 1..end]).ok()?;
            let name = name.split([' ', '\t', '\r', '\n', '/', '>']).next()?;
            let at = opening(number)?;
            // The number stands before the unit ends, and an article's before its first paragraph.
            let close = position(data, end, format!("</{name}").as_bytes())?;
            let first = paragraph.as_ref().filter(|(element, _)| element != name);
            let first = first.and_then(|(element, _)| opening(element));
            if at > close || first.is_some_and(|first| at > first) {
                return None;
            }
            let from = tag_end(data, at)?;
            &data[from..position(data, from, format!("</{number}").as_bytes())?]
        }
    };
    let text = without_instructions(raw)?;
    let text = text.trim();
    // A reference or an element inside a number isn't this reading's to work out.
    (!text.is_empty() && !text.contains(['&', '<'])).then(|| text.to_string())
}

fn without_instructions(raw: &[u8]) -> Option<String> {
    let mut text = std::str::from_utf8(raw).ok()?.to_string();
    while let Some(start) = text.find("<?") {
        let end = start + text[start..].find("?>")? + 2;
        text.replace_range(start..end, "");
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(file: &str) -> Vec<(&str, Option<String>, bool)> {
        let scan = Scan {
            article: "article".into(),
            span: None,
            article_number: vec!["@number".into()],
            paragraph: Some(("para".into(), vec!["@number".into()])),
            marks: None,
            no_law: vec!["title".into()],
            skip: Vec::new(),
        };
        let mut parts = scan.parts(file.as_bytes()).unwrap();
        parts.sort_by_key(|part| (part.start, usize::MAX - part.end));
        let parts = parts.into_iter();
        parts
            .map(|part| (&file[part.start..part.end], part.article, part.no_law))
            .collect()
    }

    #[test]
    fn words_beside_other_elements_are_a_part_of_their_own() {
        let file =
            "<act><article number='1'><p>Tea <i>is</i> hot.<?break?> Very.</p></article></act>";
        let own = read(file)
            .into_iter()
            .filter(|(_, article, no_law)| article.is_none() && !no_law);
        let own: Vec<&str> = own.map(|(text, ..)| text).collect();
        let whole = "<p>Tea <i>is</i> hot.<?break?> Very.</p>";
        assert_eq!(own, [whole, "Tea ", "<i>is</i>", " hot.", " Very."]);
    }

    #[test]
    fn words_beside_articles_or_paragraphs_stay_unaccounted_for() {
        for file in [
            "<act>loose<article number='1'><para number='1'>Tea.</para></article></act>",
            "<act><article number='1'>loose<para number='1'>Tea.</para></article></act>",
        ] {
            assert!(
                read(file).iter().all(|(text, ..)| *text != "loose"),
                "{file}"
            );
        }
    }
}

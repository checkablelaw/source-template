//! Whether an edition of a law is XML of the publisher's own. A browser gives HTML, SVG and MathML
//! a meaning that the bytes don't show, such as hidden words, so no law is read from them.

use std::collections::{HashMap, HashSet};

use crate::scan::{markup_at, name_in, position};
use crate::xml::plain;
use crate::{Unreadable, unreadable};

const SHOWN_BY_A_BROWSER: [&str; 3] = [
    "http://www.w3.org/1999/xhtml",
    "http://www.w3.org/2000/svg",
    "http://www.w3.org/1998/Math/MathML",
];

/// Refuses a page in HTML, an element in the namespace of XHTML, SVG or MathML, a stylesheet, a
/// DOCTYPE, any encoding other than UTF-8, declared or used, and a file that isn't exactly one XML
/// element, such as plain text. A namespace that no element uses is allowed, and so is a bare name
/// such as `body` in the law.
///
/// The core asks this before `readers.edition`, so a reader doesn't have to. Call it yourself only
/// when you decide on a file outside the core's commands.
pub fn check_law_format(data: &[u8]) -> Result<(), Unreadable> {
    // UTF-16 without a byte order mark can be valid UTF-8, with a zero beside each letter.
    let stop = match std::str::from_utf8(data) {
        Ok(_) => data.iter().position(|b| *b == 0),
        Err(error) => Some(error.valid_up_to()),
    };
    if let Some(at) = stop {
        return Err(unreadable("law_is_not_utf8", at));
    }
    let first = if data.starts_with(b"\xef\xbb\xbf") {
        3
    } else {
        0
    };
    // The first place where the file isn't one element. Another reason to refuse it goes before.
    let mut broken: Option<usize> = data
        .iter()
        .position(|b| *b < b' ' && !b"\t\r\n".contains(b))
        .or_else(|| position(data, 0, "\u{fffe}".as_bytes()))
        .or_else(|| position(data, 0, "\u{ffff}".as_bytes()));
    let mut open: Vec<(&[u8], usize)> = Vec::new();
    let has_words = |from: usize, to: usize| {
        let mut words = data[from..to].iter();
        words
            .position(|b| !b" \t\r\n".contains(b))
            .map(|at| from + at)
    };
    // Each declared prefix with how deep it was declared, and per prefix whether each of its
    // declarations names one of the three, the innermost last.
    let mut declared: Vec<(&[u8], usize)> = Vec::new();
    let mut shown: HashMap<&[u8], Vec<bool>> = HashMap::new();
    let (mut at, mut is_first) = (first, true);
    while let Some(start) = position(data, at, b"<") {
        let here = &data[start..];
        let is_cdata = here.starts_with(b"<![CDATA[");
        let is_passed_over = here.starts_with(b"<!--") || is_cdata;
        if open.is_empty() {
            let outside = has_words(at, start).or(is_cdata.then_some(start));
            broken = broken.or(outside);
        } else if stands_for(&data[at..start])
            .is_none_or(|_| position(&data[at..start], 0, b"]]>").is_some())
        {
            broken = broken.or(Some(at));
        }
        // Before its end is looked for: a system ID can hold a `<` or a quote.
        if here.starts_with(b"<!") && !is_passed_over {
            const DOCTYPE: &[u8] = b"<!DOCTYPE";
            let (mark, root) = here.split_at(DOCTYPE.len().min(here.len()));
            let root = root.trim_ascii_start();
            let length = root.iter().take_while(|b| b.is_ascii_alphanumeric());
            let is_html = root[..length.count()].eq_ignore_ascii_case(b"html");
            let reason = match mark.eq_ignore_ascii_case(DOCTYPE) && is_html {
                true => "law_is_html",
                // It can add elements and namespaces that the tags don't show.
                false => "doctype_in_law",
            };
            return Err(unreadable(reason, start));
        }
        // XML allows no `<` inside a tag, not even in a quoted value.
        let is_tag = !here.starts_with(b"<!") && !here.starts_with(b"<?");
        let limit = match position(data, start + 1, b"<") {
            Some(next) if is_tag => next,
            _ => data.len(),
        };
        // Where a lenient reader sees a broken tag end is a guess, and so is what follows it.
        let closed = markup_at(&data[..limit], start).flatten();
        let Some((_, end)) =
            closed.filter(|&(_, end)| is_passed_over || is_named(&data[start..end]))
        else {
            broken = broken.or(Some(start));
            break;
        };
        at = end;
        let tag = &data[start..end];
        // Some readers end a comment at `--!>`.
        if tag.starts_with(b"<!--") && position(tag, 4, b"--") != Some(tag.len() - 3) {
            broken = broken.or(Some(start));
        }
        // Without data, an instruction's target runs up to the closing `?>`.
        let name = name_in(tag);
        let name = name.strip_suffix(b"?").unwrap_or(name);
        if name == b"?xml-stylesheet" {
            return Err(unreadable("stylesheet_in_law", start));
        }
        if name == b"?xml" {
            broken = broken.or((start > first).then_some(start));
            let Some(stated) = attributes(&tag[1 + name.len()..tag.len() - 2]) else {
                broken = broken.or(Some(start));
                break;
            };
            let is_other = |(own, value): &(&[u8], &[u8])| {
                let read = [&b"utf-8"[..], b"us-ascii"];
                *own == b"encoding" && !read.iter().any(|own| value.eq_ignore_ascii_case(own))
            };
            if stated.iter().any(is_other) {
                return Err(unreadable("law_is_not_utf8", start));
            }
            // In XML 1.1 two characters outside ASCII end a line, and so a tag's name.
            if stated
                .iter()
                .any(|(own, value)| *own == b"version" && *value != b"1.0")
            {
                return Err(unreadable("law_is_not_xml_1_0", start));
            }
            let mut order = [&b"version"[..], b"encoding", b"standalone"].into_iter();
            let in_order = stated.iter().all(|(own, _)| order.any(|name| name == *own));
            let is_odd = |(own, value): &(&[u8], &[u8])| {
                *own == b"standalone" && ![&b"yes"[..], b"no"].contains(value)
            };
            if !in_order
                || stated.first().is_none_or(|(own, _)| *own != b"version")
                || stated.iter().any(is_odd)
            {
                broken = broken.or(Some(start));
            }
        }
        if tag.starts_with(b"<?") || tag.starts_with(b"<!") {
            continue;
        }
        if tag.starts_with(b"</") {
            let is_its_end = open.pop().is_some_and(|(own, _)| own == name)
                && has_words(start + 2 + name.len(), end - 1).is_none();
            broken = broken.or((!is_its_end).then_some(start));
        } else {
            let (prefix, local) = parted(name);
            if is_first && is_page(local) {
                return Err(unreadable("law_is_html", start));
            }
            if open.is_empty() && !is_first {
                broken = broken.or(Some(start));
            }
            is_first = false;
            open.push((name, start));
            let depth = open.len();
            let inside = &tag[1 + name.len()..tag.len() - 1];
            let Some(stated) = attributes(inside.strip_suffix(b"/").unwrap_or(inside)) else {
                broken = broken.or(Some(start));
                break;
            };
            for (own, value) in stated {
                let value = stands_for(value);
                if value.is_none() {
                    broken = broken.or(Some(start));
                }
                let prefix = match own.strip_prefix(b"xmlns") {
                    Some(b"") => &b""[..],
                    Some([b':', prefix @ ..]) => prefix,
                    _ => continue,
                };
                // An address with an entity that XML doesn't define could name any of them.
                let is_shown =
                    value.is_none_or(|value| SHOWN_BY_A_BROWSER.contains(&value.as_str()));
                declared.push((prefix, depth));
                shown.entry(prefix).or_default().push(is_shown);
            }
            if shown.get(prefix).and_then(|own| own.last()) == Some(&true) {
                return Err(unreadable("html_svg_or_mathml_in_law", start));
            }
            if tag.ends_with(b"/>") {
                open.pop();
            }
        }
        while let Some((prefix, _)) = declared.pop_if(|own| own.1 > open.len()) {
            shown.get_mut(prefix).and_then(Vec::pop);
        }
    }
    let unclosed = open.last().map(|(_, start)| *start);
    let none = is_first.then_some(data.len());
    let broken = broken.or(unclosed).or_else(|| has_words(at, data.len()));
    match broken.or(none) {
        Some(at) => Err(unreadable("law_is_not_well_formed", at)),
        None => Ok(()),
    }
}

/// What these bytes stand for, or `None` with a loose `&` or an entity that XML doesn't define.
fn stands_for(raw: &[u8]) -> Option<String> {
    std::str::from_utf8(raw).ok().and_then(plain)
}

/// How many bytes of white space XML sees at the start.
fn blanks(bytes: &[u8]) -> usize {
    bytes.iter().take_while(|b| b" \t\r\n".contains(b)).count()
}

/// Whether this tag or instruction has a name that XML allows.
fn is_named(tag: &[u8]) -> bool {
    let Some(rest) = tag.strip_prefix(b"<?") else {
        return is_name(name_in(tag));
    };
    let target = rest.strip_suffix(b"?>").unwrap_or(rest);
    let length = target.iter().position(|b| b" \t\r\n".contains(b));
    let target = &target[..length.unwrap_or(target.len())];
    is_name(target) && (*target == *b"xml" || !target.eq_ignore_ascii_case(b"xml"))
}

fn is_name(name: &[u8]) -> bool {
    let first = |c: char| {
        c.is_ascii_alphabetic()
            || matches!(c, '_' | ':' | '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}'
                | '\u{f8}'..='\u{2ff}' | '\u{370}'..='\u{37d}' | '\u{37f}'..='\u{1fff}'
                | '\u{200c}' | '\u{200d}' | '\u{2070}'..='\u{218f}' | '\u{2c00}'..='\u{2fef}'
                | '\u{3001}'..='\u{d7ff}' | '\u{f900}'..='\u{fdcf}' | '\u{fdf0}'..='\u{fffd}'
                | '\u{10000}'..='\u{effff}')
    };
    let other = |c: char| {
        c.is_ascii_digit()
            || matches!(
                c,
                '-' | '.' | '\u{b7}' | '\u{300}'..='\u{36f}' | '\u{203f}' | '\u{2040}'
            )
    };
    std::str::from_utf8(name)
        .is_ok_and(|name| name.starts_with(first) && name.chars().all(|c| first(c) || other(c)))
}

/// The prefix of an element's name, and the rest.
pub fn parted(name: &[u8]) -> (&[u8], &[u8]) {
    match name.iter().position(|b| *b == b':') {
        Some(colon) => (&name[..colon], &name[colon + 1..]),
        None => (b"", name),
    }
}

fn is_page(local: &[u8]) -> bool {
    let page = [&b"html"[..], b"head", b"body"];
    page.iter().any(|own| local.eq_ignore_ascii_case(own))
}

/// The name and the raw value of each attribute, from the bytes between a tag's name and its end, or
/// `None` when XML doesn't allow them. A lenient reader can find other ones there.
pub fn attributes(mut rest: &[u8]) -> Option<Vec<(&[u8], &[u8])>> {
    let mut found = Vec::new();
    let mut names = HashSet::new();
    loop {
        let blank = blanks(rest);
        rest = &rest[blank..];
        if rest.is_empty() {
            return Some(found);
        }
        let length = rest.iter().position(|b| b" \t\r\n=".contains(b))?;
        let (name, after) = rest.split_at(length);
        let after = after[blanks(after)..].strip_prefix(b"=")?;
        let (quote, value) = after[blanks(after)..].split_first()?;
        if blank == 0 || !is_name(name) || !b"'\"".contains(quote) || !names.insert(name) {
            return None;
        }
        let length = value.iter().position(|b| b == quote)?;
        found.push((name, &value[..length]));
        rest = &value[length + 1..];
    }
}

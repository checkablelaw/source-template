//! Compares the two readings, and decides whether an article that nobody found is really absent.

use crate::conf::looks_like;
use crate::digest::sha256;
use crate::inputs::Bytes;
use crate::json::Value;
use crate::scan::{Part, elements, markup_at, name_in};
use crate::source::{
    Absent, Finding, Mention, Spot, json_line, labels_json, named_spots, one_line,
};
use crate::{Status, Unit};
use std::collections::{BTreeSet, HashMap, HashSet};

pub type Place = (usize, usize);

/// Words and marks that make one number out of two: 5-9 and 5 to 9 hold 7 as well.
const RANGES: [&str; 21] = [
    "/",
    "~",
    "a",
    "al",
    "..",
    "...",
    "\u{2026}",
    "to",
    "up to",
    "up to and including",
    "through",
    "through to",
    "until",
    "till",
    "tot",
    "tot en met",
    "t/m",
    "t.e.m",
    "au",
    "bis",
    "\u{e0}",
];

/// What makes a number stand for the ones after it too, such as in 5 ff.
const ONWARDS: [&str; 28] = [
    "+",
    "et s",
    "en hoger",
    "and further",
    "or later",
    "ff",
    "f.f",
    "ss",
    "vlg",
    "vlgg",
    "e.a",
    "and up",
    "e.v",
    "ev",
    "e. v",
    "et seq",
    "et seqq",
    "et suiv",
    "en volgende",
    "en verder",
    "and following",
    "and onwards",
    "onwards",
    "und folgende",
    "fortfolgende",
    "sq",
    "sqq",
    "usw",
];
const DASHES: [char; 7] = [
    '-', '\u{2010}', '\u{2011}', '\u{2012}', '\u{2013}', '\u{2014}', '\u{2212}',
];
/// Words that belong to the number before them, as in 7 bis.
const LATIN: [&str; 10] = [
    "bis",
    "ter",
    "quater",
    "quinquies",
    "sexies",
    "septies",
    "octies",
    "novies",
    "nonies",
    "decies",
];
const ORDINALS: [&str; 29] = [
    "e",
    "de",
    "ste",
    "er",
    "re",
    "\u{e8}re",
    "ere",
    "st",
    "nd",
    "nde",
    "rd",
    "th",
    "me",
    "eme",
    "\u{e8}me",
    "ieme",
    "i\u{e8}me",
    "o",
    "ro",
    "do",
    "to",
    "mo",
    "vo",
    "no",
    "te",
    // The signs º and ª, and a raised e and er.
    "\u{ba}",
    "\u{aa}",
    "\u{1d49}",
    "\u{1d49}\u{2b3}",
];

/// The parts in the order of the file, refused when they contradict each other.
pub fn ordered(mut parts: Vec<Part>, length: usize) -> Result<Vec<Part>, String> {
    for (number, part) in (1..).zip(&parts) {
        let blank = |label: &Option<String>| label.as_ref().is_some_and(|l| l.trim().is_empty());
        let placed = part.start < part.end && part.end <= length;
        let unnamed = part.article.is_none() || part.no_law;
        if !placed
            || blank(&part.article)
            || blank(&part.paragraph)
            || unnamed && part.paragraph.is_some()
        {
            return Err(format!(
                "the second reading returned a part that can't be used: number {number}"
            ));
        }
        if part.no_law && part.article.is_some() {
            return Err(format!(
                "the second reading: part {number} is an article and holds no law, which can't both be true"
            ));
        }
    }
    parts.sort_by_key(|part| (part.start, usize::MAX - part.end, part.no_law));
    let mut around: Vec<&Part> = Vec::new();
    for part in &parts {
        while around.pop_if(|last| last.end <= part.start).is_some() {}
        if let Some(last) = around.last() {
            let bytes = format!("the second reading: bytes {} to {}", part.start, part.end);
            if part.end > last.end {
                return Err(format!("{bytes} lie partly in another part"));
            }
            if last.no_law && !part.no_law {
                return Err(format!("{bytes} are law inside a part without law"));
            }
        }
        around.push(part);
    }
    Ok(parts)
}

/// Every unit has to stand in both readings, and the second has to account for the whole file.
pub fn compare(data: &[u8], units: &[Unit], parts: &[Part], absent: &[Absent]) -> Vec<Finding> {
    let mut findings: Vec<Finding> = Vec::new();
    for (start, end) in unaccounted(data, parts) {
        findings.push((
            "part_of_file_unaccounted",
            format!("bytes {start} to {end}"),
        ));
    }
    let mut places: HashMap<_, Vec<Status>> = HashMap::new();
    let mut again: Vec<((&str, Option<&str>), usize)> = Vec::new();
    let mut counted: HashMap<(&str, Option<&str>), usize> = HashMap::new();
    for part in parts {
        let Some(article) = part.article.as_deref() else {
            continue;
        };
        let labels = (article, part.paragraph.as_deref());
        let said = places.entry((labels, part.start, part.end)).or_default();
        said.push(part.status);
        if said.len() == 1 {
            let at = *counted.entry(labels).or_insert_with(|| {
                again.push((labels, 0));
                again.len() - 1
            });
            again[at].1 += 1;
        }
    }
    let mut once: HashMap<(&str, Option<&str>), usize> = HashMap::new();
    for unit in units {
        let labels = (unit.article.as_str(), unit.paragraph.as_deref());
        *once.entry(labels).or_default() += 1;
        let path = one_line(&unit.path);
        let Some(said) = places.get(&(labels, unit.start, unit.end)) else {
            let detail = format!("{path} {} {}", unit.start, unit.end);
            findings.push(("unit_differs_from_second_reading", detail));
            continue;
        };
        if let Some(other) = said.iter().find(|status| **status != unit.status) {
            let detail = format!(
                "{path}: {}, and {} in the second reading",
                unit.status.name(),
                other.name()
            );
            findings.push(("status_differs_from_second_reading", detail));
        }
    }
    // A lookup would answer with the one the reader found, as if there were no other.
    for (labels, count) in again {
        if (1..count).contains(once.get(&labels).unwrap_or(&0)) {
            let labels = Value::Array(vec![labels.0.into(), labels.1.into()]);
            findings.push(("unit_twice_in_second_reading", json_line(&labels)));
        }
    }
    for absent in absent {
        if parts.iter().any(|part| names_part(absent, part)) {
            let labels = json_line(&labels_json(absent));
            findings.push(("absent_unit_in_second_reading", labels));
        }
    }
    findings
}

/// What a label says however it's written: 02, 2. and (2) all say 2, and 2 A says 2a. But 1.02
/// isn't 1.2.
pub fn spelled(label: &str) -> String {
    let lower = label.to_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    let words = words.join(" ");
    let said = words.trim_matches([' ', '.', '(', ')', '[', ']', '-']);
    let said: Vec<char> = said.trim_start_matches('0').chars().collect();
    let kept = said.iter().enumerate().filter(|(at, c)| {
        let around = at
            .checked_sub(1)
            .and_then(|before| said.get(before))
            .zip(said.get(at + 1));
        let joined = around.is_some_and(|(a, b)| a.is_numeric() && b.is_alphabetic());
        !(**c == ' ' && joined)
    });
    let said: String = kept.map(|(_, c)| c).collect();
    if said.is_empty() { label.into() } else { said }
}

fn names_part(absent: &Absent, part: &Part) -> bool {
    let same = |label: &Option<String>, wanted: &str| {
        label
            .as_ref()
            .is_some_and(|label| spelled(label) == spelled(wanted))
    };
    let paragraph = absent.paragraph.as_ref();
    same(&part.article, &absent.article)
        && paragraph.is_none_or(|wanted| same(&part.paragraph, wanted))
}

/// `start..end` without the blanks around it, `None` when nothing is left.
fn trimmed(data: &[u8], start: usize, end: usize) -> Option<Place> {
    let blank = |b: &u8| matches!(b, b' ' | b'\t'..=b'\r');
    let text = &data[start..end.max(start)];
    let first = text.iter().position(|b| !blank(b))?;
    let last = text.iter().rposition(|b| !blank(b))?;
    Some((start + first, start + last + 1))
}

/// The pieces of `data[start..end]` outside the spans, without the blanks around them.
fn uncovered(data: &[u8], start: usize, end: usize, spans: &[Place]) -> Vec<Place> {
    let mut spans = spans.to_vec();
    spans.sort_unstable();
    spans.push((end, end));
    let (mut pieces, mut at) = (Vec::new(), start);
    for (first, last) in spans {
        pieces.extend(trimmed(data, at, first.min(end)));
        at = at.max(last);
        if at >= end {
            break;
        }
    }
    pieces
}

/// The words that the second reading leaves outside these units and texts. Without any, the list of
/// texts misses none.
pub fn other_words(data: &[u8], read: &[Place], parts: &[Part]) -> Vec<Place> {
    let beside = parts.iter().filter(|part| part.no_law);
    let covered = beside.map(|part| (part.start, part.end));
    let covered: Vec<Place> = covered.chain(read.iter().copied()).collect();
    uncovered(data, 0, data.len(), &covered)
}

/// What no part covers. A part that holds other parts is only covered by those, so nothing in it
/// is passed over.
fn unaccounted(data: &[u8], parts: &[Part]) -> BTreeSet<Place> {
    let mut places: Vec<Place> = parts.iter().map(|part| (part.start, part.end)).collect();
    places.sort_unstable_by_key(|&(start, end)| (start, usize::MAX - end));
    places.dedup();
    let whole = (0, data.len());
    let mut holders: Vec<(Place, Vec<Place>)> = vec![(whole, Vec::new())];
    let mut around = vec![0];
    for place in places {
        while around.len() > 1 && holders[around[around.len() - 1]].0.1 <= place.0 {
            around.pop();
        }
        holders[around[around.len() - 1]].1.push(place);
        around.push(holders.len());
        holders.push((place, Vec::new()));
    }
    let open = holders.iter().enumerate();
    let open = open.filter(|(at, (_, inner))| !inner.is_empty() || *at == 0);
    open.flat_map(|(_, ((start, end), inner))| uncovered(data, *start, *end, inner))
        .collect()
}

/// Why the list of articles and paragraphs can't be called complete. `None` when both readings agree
/// on every one, account for the whole file, and nothing in it looks like one they both missed.
pub fn incomplete(evidence: &Evidence, texts: &[Place]) -> Option<String> {
    let Evidence {
        data,
        units,
        shapes,
        loose,
        ..
    } = *evidence;
    let Some(parts) = evidence.parts else {
        return Some("there is no second reading of this file".into());
    };
    let named = |unit: &Unit| {
        let own = unit.paragraph.as_deref();
        one_line(&format!(
            "{}{}",
            unit.article,
            own.map(|own| format!("({own})")).unwrap_or_default()
        ))
    };
    if let [(path, _), ..] = loose {
        let path = one_line(path);
        return Some(format!(
            "{path} belongs to no edition, and any article could be in it"
        ));
    }
    let places: BTreeSet<Place> = units.iter().map(|unit| (unit.start, unit.end)).collect();
    let known = |part: &Part, unit: &Unit| {
        (unit.start, unit.end) == (part.start, part.end)
            && part.article.as_ref() == Some(&unit.article)
            && part.paragraph == unit.paragraph
    };
    let at: HashMap<Place, Vec<&Unit>> = units.iter().fold(HashMap::new(), |mut at, unit| {
        at.entry((unit.start, unit.end))
            .or_insert_with(Vec::new)
            .push(unit);
        at
    });
    let missed = |part: &&Part| {
        let own = at.get(&(part.start, part.end)).into_iter().flatten();
        part.article.is_some() && !own.into_iter().any(|unit| known(part, unit))
    };
    if let Some(part) = parts.iter().find(missed) {
        return Some(format!(
            "only the second reading has the one at bytes {} to {}",
            part.start, part.end
        ));
    }
    let read: Vec<Place> = places.iter().chain(texts).copied().collect();
    if let [(start, end), ..] = other_words(data, &read, parts)[..] {
        return Some(format!(
            "bytes {start} to {end} are outside the articles and the texts your reader states"
        ));
    }
    // One label can stand for more than one, as in 5-9, and one that lost its raised number for
    // another. A lookup compares letter by letter, so nobody who asks for 8a finds 8A.
    let counted = counted(parts);
    let vague = |unit: &&Unit| match unit.paragraph.as_deref() {
        Some(own) => {
            let digits = own.trim_end_matches(|c: char| c.is_ascii_lowercase());
            let plain = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
            !plain || digits.starts_with('0') || own != digits && can_hold(own, digits)
        }
        None => {
            let own = unit.article.as_str();
            let open = !open_ranges(own, None).is_empty();
            !shapes.iter().any(|shape| looks_like(own, shape))
                || open && !counted.contains(&((unit.start, unit.end), own))
        }
    };
    if let Some(unit) = units.iter().find(vague) {
        return Some(format!(
            "{} can stand for more than one, or has another spelling",
            named(unit)
        ));
    }
    if let Some(unit) = after_raised(data, units).first() {
        let own = named(unit);
        return Some(format!("the text before {own} has a raised number"));
    }
    let mut labels = HashSet::new();
    let label = |unit: &Unit| {
        (
            spelled(&unit.article),
            unit.paragraph.as_deref().map(spelled),
        )
    };
    if let Some(unit) = units.iter().find(|unit| !labels.insert(label(unit))) {
        return Some(format!("{} is there twice", named(unit)));
    }
    let whole = units.iter().filter(|unit| unit.paragraph.is_none());
    let articles: HashSet<_> = whole.map(|unit| &unit.article).collect();
    if let Some(unit) = units.iter().find(|unit| !articles.contains(&unit.article)) {
        return Some(format!("{} has no article around it", named(unit)));
    }
    // What both readings pass over in the same way still has the name of an article or paragraph.
    let name = |start: usize| {
        let (start, end) = markup_at(data, start).flatten()?;
        let name = name_in(&data[start..end]);
        let local = name.rsplit(|b| *b == b':').next().unwrap_or(name);
        Some(local.to_ascii_lowercase())
    };
    let names: HashSet<_> = places.iter().map(|place| name(place.0)).collect();
    let starts: BTreeSet<usize> = places.iter().map(|place| place.0).collect();
    let other = elements(data).unwrap_or_default().into_iter();
    let other = other.filter(|(start, _)| !starts.contains(start) && names.contains(&name(*start)));
    if let Some((start, end)) = other.min() {
        return Some(format!(
            "bytes {start} to {end} have the name of an article or paragraph, and neither reading has it"
        ));
    }
    // Beside its paragraphs, an article's own words can be one more under another name. For an
    // article without any, `shows_absence` leaves every question about a paragraph open.
    let beside = parts.iter().filter(|part| part.no_law);
    let beside: Vec<Place> = beside.map(|part| (part.start, part.end)).collect();
    let words = |&(start, end): &Place| {
        let own = &data[start..end];
        let (mut text, mut at) = (Vec::new(), 0);
        while let Some(Some((from, to))) = markup_at(own, at) {
            text.extend(&own[at..from]);
            at = to;
        }
        text.extend(&own[at..]);
        let text = referred(&String::from_utf8_lossy(&text));
        // The text of a CDATA section stands between a `<` and a `>`.
        own.windows(9).any(|w| w == b"<![CDATA[") || text.contains(char::is_alphanumeric)
    };
    // An element can be a paragraph without any words, such as a formula that is an image. Only one
    // with nothing in it and no attribute, such as `<br/>`, can't.
    let bare = |&(start, end): &Place| {
        markup_at(data, start).flatten().is_some_and(|(_, inside)| {
            let tag = &data[start..inside];
            let name = 1 + name_in(tag).len();
            let rest = &tag[name..tag.len() - 1];
            let closes = data[inside..end].starts_with(b"</") || inside == end;
            closes && rest.iter().all(|b| b" \t\r\n/".contains(b))
        })
    };
    let mut elements: Vec<Place> = elements(data).unwrap_or_default().into_iter().collect();
    elements.sort_unstable();
    let whole = |by: &&Place| elements.binary_search(by).is_ok();
    for article in units.iter().filter(|unit| unit.paragraph.is_none()) {
        let inner = units.iter().filter(|unit| {
            unit.paragraph.is_some() && article.start <= unit.start && unit.end <= article.end
        });
        let inner: Vec<Place> = inner.map(|unit| (unit.start, unit.end)).collect();
        if inner.is_empty() {
            continue;
        }
        let within = |&&(start, end): &&Place| article.start <= start && end <= article.end;
        let mut covered = inner.clone();
        covered.extend(beside.iter().filter(within));
        // Among the tags between two words, nobody would see an element without any. So only a part
        // that is a whole element says that such a one, or one around it, holds no law.
        let whole: Vec<Place> = covered.iter().filter(whole).copied().collect();
        // Calling a number no law says nothing about the element around it, which can be a paragraph
        // with its text in an attribute.
        let worded: HashSet<Place> = whole.iter().filter(|by| words(by)).copied().collect();
        let counted = covered.iter().filter(|by| !worded.contains(by));
        let counted: Vec<Place> = counted.copied().collect();
        let first = elements.partition_point(|place| place.0 <= article.start);
        let after = elements[first..].iter();
        let mut other = after
            .take_while(|place| place.0 < article.end)
            .filter(|own| {
                let pieces = || uncovered(data, own.0, own.1, &counted).is_empty();
                let read = whole.iter().any(|by| by.0 <= own.0 && own.1 <= by.1);
                // One around the paragraphs can still be a paragraph itself, with its text or image
                // in an attribute.
                let around = inner.iter().any(|by| own.0 <= by.0 && by.1 <= own.1)
                    && only_names_itself(data, own.0);
                !read && !around && !bare(own) && !(words(own) && pieces())
            });
        let own = uncovered(data, article.start, article.end, &covered);
        if let Some((start, end)) = own.into_iter().find(words).or(other.next().copied()) {
            return Some(format!(
                "{} has words or an element beside its paragraphs, at bytes {start} to {end}",
                named(article)
            ));
        }
    }
    // An instruction can bring in an article or paragraph, and a comment can hold one. Inside a
    // paragraph, a text or an element without law, it brings nothing that someone could ask for.
    let divided: HashSet<&str> = units
        .iter()
        .filter(|unit| unit.paragraph.is_some())
        .map(|unit| unit.article.as_str())
        .collect();
    let leaves = units
        .iter()
        .filter(|unit| unit.paragraph.is_some() || !divided.contains(unit.article.as_str()))
        .map(|unit| (unit.start, unit.end));
    let known = beside.iter().filter(whole).chain(texts).copied();
    let known: Vec<Place> = leaves.chain(known).collect();
    let (start, end) = elements.first().copied().unwrap_or_default();
    for (from, to) in uncovered(data, start, end, &known) {
        let mut at = from;
        while let Some(Some((start, end))) = markup_at(&data[..to], at) {
            at = end;
            let own = &data[start..end];
            let says = || String::from_utf8_lossy(own).contains(char::is_alphanumeric);
            if own.starts_with(b"<?") || own.starts_with(b"<!--") && says() {
                return Some(format!(
                    "bytes {start} to {end} are an instruction or comment that can bring in or hold an article or paragraph"
                ));
            }
        }
    }
    None
}

/// Whether the tag at `start` has only attributes that name or style an element or say its language.
/// Any other can hold the text of a paragraph, or the address of an image with it.
fn only_names_itself(data: &[u8], start: usize) -> bool {
    const NAMES: [&[u8]; 7] = [b"id", b"eid", b"wid", b"guid", b"class", b"style", b"lang"];
    let Some(Some((_, end))) = markup_at(data, start) else {
        return false;
    };
    let tag = &data[start..end - 1];
    let mut rest = tag[1 + name_in(&data[start..end]).len()..].trim_ascii_start();
    while let Some(equals) = rest.iter().position(|b| *b == b'=') {
        let name = rest[..equals].trim_ascii_end();
        let own = name.rsplit(|b| *b == b':').next().unwrap_or(name);
        let space = name == b"xmlns" || name.starts_with(b"xmlns:");
        if !space && !NAMES.iter().any(|known| own.eq_ignore_ascii_case(known)) {
            return false;
        }
        let value = rest[equals + 1..].trim_ascii_start();
        let quote = value.first();
        let Some(length) = value.iter().skip(1).position(|b| Some(b) == quote) else {
            return false;
        };
        rest = value[length + 2..].trim_ascii_start();
    }
    true
}

/// Whether a complete index without this label shows that it's absent. The label has to be written
/// the way those beside it are, or the index can have it in another spelling. Beside means the other
/// articles, or the paragraphs of the article itself. The Engine has to follow the same rule.
pub fn shows_absence(units: &[Unit], article: &str, paragraph: Option<&str>) -> bool {
    let is_there = units.iter().any(|unit| unit.article == article);
    let within = paragraph.filter(|_| is_there);
    let beside = units.iter().filter_map(|unit| match within {
        Some(_) => unit
            .paragraph
            .as_deref()
            .filter(|_| unit.article == article),
        None => unit.paragraph.is_none().then_some(unit.article.as_str()),
    });
    let beside: Vec<&str> = beside.collect();
    let asked = within.unwrap_or(article);
    beside.iter().any(|own| form(own) == form(asked))
        && !beside.iter().any(|own| pieces(own) == pieces(asked))
}

/// How a label is written: `9` for a number with the letters behind it, and `09` when it starts
/// with a zero. Anything else is itself, so 8a and 12 are both `9`, and `(8)` is `(9)`.
fn form(label: &str) -> String {
    let mut out = String::new();
    let mut rest = label;
    while let Some(c) = rest.chars().next() {
        let after = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        if after.len() == rest.len() {
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        out += if c == '0' { "09" } else { "9" };
        rest = after.trim_start_matches(|c: char| c.is_ascii_lowercase());
    }
    out
}

/// The numbers and words of a label, whatever its capitals, marks and leading zeros. An ordinal is
/// its number, so 1er, 1o and 01 are all 1, and `L. 1-12` isn't `L. 11-2`.
fn pieces(label: &str) -> Vec<String> {
    let lower = label.to_lowercase();
    let mut out: Vec<String> = Vec::new();
    let mut rest = lower.as_str();
    while let Some(at) = rest.find(char::is_alphanumeric) {
        rest = &rest[at..];
        let numeric = rest.starts_with(|c: char| c.is_ascii_digit());
        let ends = |c: char| c.is_ascii_digit() != numeric || !c.is_alphanumeric();
        let (piece, after) = rest.split_at(rest.find(ends).unwrap_or(rest.len()));
        rest = after;
        let number_before = out
            .last()
            .is_some_and(|last| last.starts_with(|c: char| c.is_ascii_digit()));
        if numeric {
            let bare = piece.trim_start_matches('0');
            out.push(if bare.is_empty() { "0" } else { bare }.into());
        } else if !(number_before && ORDINALS.contains(&piece)) {
            out.push(piece.into());
        }
    }
    out
}

/// The text with references such as `&#160;` and `&#x2013;` as the character they stand for.
fn referred(text: &str) -> String {
    let mut pieces = text.split("&#");
    let mut out = String::from(pieces.next().unwrap_or_default());
    for piece in pieces {
        let named = piece.split_once(';').and_then(|(number, rest)| {
            let code = match number.strip_prefix(['x', 'X']) {
                Some(digits) => u32::from_str_radix(digits, 16),
                None => number.parse(),
            };
            Some((char::from_u32(code.ok()?)?, rest))
        });
        match named {
            Some((c, rest)) => {
                out.push(c);
                out.push_str(rest);
            }
            None => {
                out.push_str("&#");
                out.push_str(piece);
            }
        }
    }
    out
}

/// Whether a label or title goes from one number to another with this between the two.
fn joins(between: &str) -> bool {
    let words: Vec<&str> = between.split_whitespace().collect();
    let words = words.join(" ");
    let bare = words.trim_matches([' ', '.', '(', ')', '[', ']']);
    let dashes = !bare.is_empty() && bare.chars().all(|c| c == ' ' || DASHES.contains(&c));
    dashes || RANGES.contains(&&words[..]) || RANGES.contains(&bare)
}

/// Without the letters that belong to the number before it, such as in 5a-9, 5aa ff. and 5 bis-9.
fn after_letters(after: &str) -> Option<&str> {
    let said = after.trim_start();
    let end = said.find(|c: char| !c.is_alphabetic());
    let (word, rest) = said.split_at(end.unwrap_or(said.len()));
    let most = if said.len() == after.len() { 3 } else { 1 };
    let belongs = (1..=most).contains(&word.chars().count()) || LATIN.contains(&word);
    belongs.then_some(rest)
}

/// The text with this in place of each tag, so that a number or range is found across them.
fn untagged(text: &str, gap: Option<char>) -> String {
    let mut inside = false;
    let kept = text.chars().filter_map(|c| {
        let was = inside;
        inside = c == '<' || inside && c != '>';
        match (was, inside) {
            (false, false) => Some(c),
            (true, false) => gap,
            _ => None,
        }
    });
    kept.collect()
}

/// The length of a day written as 01-07-2012 or 2012-07-01 at this place in the text. It isn't a
/// range from 7 to 2012 or from 7 to 1, and each of its numbers still counts by itself.
fn day_length(text: &str, start: usize) -> Option<usize> {
    let day = text.get(start..start + 10)?;
    let dashed = |[first, second]: [usize; 2]| {
        day.bytes().enumerate().all(|(at, b)| match b {
            b'-' => at == first || at == second,
            _ => b.is_ascii_digit() && at != first && at != second,
        })
    };
    let within = |part: &str, most: u32| part.parse().is_ok_and(|n: u32| (1..=most).contains(&n));
    let part_of_more = |c: char| c.is_alphanumeric() || DASHES.contains(&c) || ".:/".contains(c);
    let before = text[..start].ends_with(part_of_more);
    let after = text[start + 10..].starts_with(|c: char| part_of_more(c) && c != '.');
    let real = dashed([2, 5]) && within(&day[..2], 31) && within(&day[3..5], 12)
        || dashed([4, 7]) && within(&day[8..], 31) && within(&day[5..7], 12);
    (real && !before && !after).then_some(10)
}

/// The text with a space around each day that is all an element holds and stands beside another
/// element. Without its tags, 800 and 18-12-2091 would otherwise be 80018-12-2091.
fn days_apart(text: &str) -> String {
    // Marks inside one text, such as 6<i>18</i>, open or close nothing between the two.
    let separate = |beside: Option<char>, crossed: bool| {
        beside.is_none_or(|c| {
            c.is_whitespace() || crossed && !DASHES.contains(&c) && !".:/".contains(c)
        })
    };
    let (mut out, mut done, mut at) = (String::new(), 0, 0);
    while let Some(found) = text[at..].find('>') {
        at += found + 1;
        let Some(end) = day_length(text, at).map(|length| at + length) else {
            continue;
        };
        let (mut before, mut opened, mut ended) = (&text[..at], false, false);
        while before.ends_with('>') {
            let tag = &before[before.rfind('<').unwrap_or(0)..];
            before = &before[..before.len() - tag.len()];
            ended |= opened && tag.starts_with("</");
            opened = true;
        }
        let (mut after, mut closed, mut begun) = (&text[end..], false, false);
        while after.starts_with('<') {
            let (tag, rest) = after.split_at(after.find('>').map_or(after.len(), |at| at + 1));
            let closing = tag.starts_with("</") || tag.ends_with("/>");
            begun |= closed && !closing;
            (closed, after) = (true, rest);
        }
        let whole = text[end..].starts_with("</");
        if whole
            && separate(before.chars().next_back(), ended)
            && separate(after.chars().next(), begun)
        {
            out += &format!("{} {} ", &text[done..at], &text[at..end]);
            done = end;
        }
    }
    out + &text[done..]
}

/// The text without the dashes in an attribute's value such as `m1-251`, which is a code and no
/// range. Its numbers still count. Any other value, such as `5-9` or `art5-9`, can be a range.
fn codes_apart(text: &str) -> String {
    let mut out = String::new();
    let (mut tag, mut quote) = (false, None);
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        match quote {
            None if c == '<' => tag = !rest.starts_with("<!") && !rest.starts_with("<?"),
            None if c == '>' => tag = false,
            None if tag && (c == '"' || c == '\'') => {
                let value = rest[1..].split(c).next().unwrap_or_default();
                let letters = value.chars().take_while(|c| c.is_alphabetic()).count();
                let digit = value
                    .chars()
                    .nth(letters)
                    .is_some_and(|c| c.is_ascii_digit());
                let code = (1..=2).contains(&letters) && digit && !value.contains(' ');
                quote = Some((c, code));
            }
            Some((open, _)) if c == open => quote = None,
            _ => {}
        }
        match quote {
            Some((_, true)) if DASHES.contains(&c) => out.push(','),
            _ => out.push(c),
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// Whether the text holds a range of numbers around the one this label starts with. `own` is as in
/// `open_ranges`.
fn holds_range(text: &str, label: &str, own: Option<&str>) -> bool {
    let Some((wanted, _)) = number(&spelled(label)) else {
        return false;
    };
    if open_ranges(text, own).iter().any(|low| *low <= wanted) {
        return true;
    }
    let mut before: Option<(Vec<u64>, usize)> = None;
    let mut at = 0;
    while let Some(start) = text[at..].find(|c: char| c.is_ascii_digit()) {
        let start = at + start;
        if let Some(length) = day_length(text, start) {
            (before, at) = (None, start + length);
            continue;
        }
        let Some((high, length)) = number(&text[start..]) else {
            break;
        };
        at = start + length;
        let low = match before.take() {
            None => high,
            // 5(2)-9 runs from 5.
            Some((low, end)) if text[end..start] == *"(" => low,
            Some((low, end)) => {
                let between = &text[end..start];
                let joined = joins(between) || after_letters(between).is_some_and(joins);
                // 2-4 holds 3:10 as well.
                let whole = &wanted[..wanted.len().min(high.len())];
                if joined && low <= wanted && *whole <= high[..] {
                    return true;
                }
                high
            }
        };
        before = Some((low, at));
    }
    false
}

/// Whether what follows a number, in lower case, leaves open where its range ends.
fn runs_on(after: &str) -> bool {
    if after_letters(after).is_some_and(|rest| !rest.is_empty() && runs_on(rest)) {
        return true;
    }
    // 5aff can be 5a ff.
    let mut without = after.chars();
    let lettered = without.next().is_some_and(char::is_alphabetic);
    let joined = without.as_str().strip_prefix("ff");
    if lettered && joined.is_some_and(|rest| !rest.starts_with(char::is_alphanumeric)) {
        return true;
    }
    let after = after.trim_start_matches([')', ']']);
    let rest = after.trim_start();
    let spaced = rest.len() < after.len();
    let ends = |rest: &str| !rest.starts_with(char::is_alphanumeric);
    let digit = |rest: &str| {
        let next = rest.trim_start_matches(|c: char| c.is_whitespace() || "([".contains(c));
        next.starts_with(|c: char| c.is_ascii_digit())
    };
    if let Some(next) = rest.strip_prefix(DASHES) {
        // `5 - Boats` is a number and its title.
        let next = next.trim_start_matches(DASHES);
        let closed = next.trim_start().is_empty() || next.trim_start().starts_with('<');
        return closed || !spaced && ends(next) && !digit(next);
    }
    if let Some(next) = rest.strip_prefix("..").or(rest.strip_prefix('\u{2026}')) {
        return !digit(next.trim_start_matches('.'));
    }
    // `5 f.` is 5 and the next one, and `5f` is a number of its own.
    let next_one = rest.strip_prefix(['f', 'v', 's']).is_some_and(|rest| {
        let last = rest.is_empty() || rest.starts_with('<');
        last || rest.strip_prefix('.').is_some_and(ends)
    });
    spaced && next_one
        || ONWARDS
            .iter()
            .any(|word| rest.strip_prefix(word).is_some_and(ends))
}

/// The numbers in the text that stand for the ones after them too. `own` is a label such as 77ff
/// that the file's numbering shows to be one number.
fn open_ranges(text: &str, own: Option<&str>) -> Vec<Vec<u64>> {
    let text = referred(text).to_lowercase();
    let mut found = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        let digits = &rest[start..];
        let Some((low, length)) = number(digits) else {
            break;
        };
        rest = &digits[length..];
        let after = own.and_then(|own| digits.strip_prefix(own));
        let is_own = after
            .is_some_and(|after| !after.starts_with(|c: char| c == '.' || c.is_alphanumeric()));
        if !is_own && runs_on(rest) {
            found.push(low);
        }
    }
    found
}

/// The number the text starts with, such as 5, or 3:10 as 3 and 10, and its length.
fn number(text: &str) -> Option<(Vec<u64>, usize)> {
    let (mut parts, mut at) = (Vec::new(), 0);
    loop {
        let digits = text[at..].bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            break;
        }
        parts.push(text[at..at + digits].parse().unwrap_or(0));
        at += digits;
        let more = text[at..].strip_prefix([':', '.']);
        if !more.is_some_and(|more| more.starts_with(|c: char| c.is_ascii_digit())) {
            break;
        }
        at += 1;
    }
    (!parts.is_empty()).then_some((parts, at))
}

/// What a label says as a Roman numeral, such as 2 for ii.
fn roman(label: &str) -> Option<u64> {
    let values = spelled(label)
        .chars()
        .map(|c| "ivxlcdm".find(c))
        .collect::<Option<Vec<_>>>()?;
    let values: Vec<u64> = values
        .into_iter()
        .map(|at| [1, 5, 10, 50, 100, 500, 1000][at])
        .collect();
    let mut total = 0;
    for (at, value) in values.iter().enumerate() {
        match values.get(at + 1).is_some_and(|next| next > value) {
            true => total -= *value as i64,
            false => total += *value as i64,
        }
    }
    u64::try_from(total).ok().filter(|total| *total > 0)
}

/// Whether the text holds this number, alone or in a range, whatever its capitals, leading zeros
/// and the space before a letter.
fn holds_number(text: &[u8], label: &str, own: Option<&str>) -> bool {
    // As text, because bytes have no upper and lower case outside ASCII.
    let text = referred(&String::from_utf8_lossy(text)).to_lowercase();
    let apart = days_apart(&codes_apart(&text));
    let joined = untagged(&apart, None);
    let spaced = untagged(&apart, Some(' '));
    let mut every = [&apart, &spaced, &joined].into_iter();
    every.any(|text| holds_range(text, label, own))
        || says_number(&text, label)
        || says_number(&joined, label)
}

fn says_number(text: &str, label: &str) -> bool {
    let text: Vec<char> = text.chars().collect();
    let mut wanted: Vec<char> = Vec::new();
    for c in spelled(label).chars() {
        if wanted.last().is_some_and(|last| last.is_numeric()) && c.is_alphabetic() {
            wanted.push(' ');
        }
        wanted.push(c);
    }
    let bounded = |at: Option<&char>| at.is_none_or(|c| !c.is_ascii_alphanumeric());
    let matches_at = |start: usize| {
        let mut at = start;
        for c in &wanted {
            if *c == ' ' {
                at += text[at..].iter().take_while(|c| c.is_whitespace()).count();
            } else if text.get(at) == Some(c) {
                at += 1;
            } else {
                return false;
            }
        }
        bounded(text.get(at))
    };
    (0..text.len()).any(|start| {
        let zeros = text[start..].iter().take_while(|c| **c == '0').count();
        let begins = bounded(start.checked_sub(1).map(|before| &text[before]));
        begins && (0..=zeros).any(|skip| matches_at(start + skip))
    })
}

/// The numbers and letters of a paragraph's label when it's one paragraph: `2`, `2a`, `1.2`,
/// `1 (a)` or `2 bis`. `None` for `1 and 2`, `1-3`, `(2)(3)` and `2 ff.`, and for a number with a
/// word this doesn't know.
fn single(label: &str) -> Option<Vec<String>> {
    if !open_ranges(label, None).is_empty() {
        return None;
    }
    let lower = label.trim().to_lowercase();
    let said = lower.strip_prefix('\u{a7}').unwrap_or(&lower);
    let mut rest = said
        .trim_end_matches(['\u{b0}', '\u{ba}', '\u{aa}'])
        .trim_matches([' ', '.', ':', '(', ')', '[', ']']);
    let mut words: Vec<String> = Vec::new();
    let mut before: Option<bool> = None;
    while !rest.is_empty() {
        let at = rest.find(char::is_alphanumeric).unwrap_or(rest.len());
        let (between, next) = rest.split_at(at);
        let numeric = next.starts_with(|c: char| c.is_ascii_digit());
        let ends = |c: char| c.is_ascii_digit() != numeric || !numeric && !c.is_alphabetic();
        let (word, after) = next.split_at(next.find(ends).unwrap_or(next.len()));
        let short = |most: usize| word.chars().count() <= most || LATIN.contains(&word);
        let fits = match (before, numeric) {
            (None, _) if !between.is_empty() => false,
            // Another script can write a number with letters.
            _ if !word.is_ascii() => false,
            (None, true) => true,
            (None, false) => (1..3).contains(&word.chars().count()),
            (Some(true), true) => between == ".",
            (Some(true), false) if between.is_empty() => short(2),
            (Some(true), false) => between.chars().all(|c| " .()".contains(c)) && short(1),
            // 2t4 can be 2 to 4.
            (Some(false), true) => between == "." || between.is_empty() && words.len() == 1,
            (Some(false), false) => false,
        };
        if !fits {
            return None;
        }
        words.push(match numeric {
            true => word.trim_start_matches('0').to_string(),
            false => word.to_string(),
        });
        (before, rest) = (Some(numeric), after);
    }
    (!words.is_empty()).then_some(words)
}

/// Whether the paragraph with this label can be, or hold, the one that is asked for.
fn can_hold(label: &str, asked: &str) -> bool {
    let said = |label: &str| match number(&spelled(label)) {
        Some((number, _)) => Some(number),
        None => roman(label).map(|number| vec![number]),
    };
    if roman(label).or(roman(asked)).is_some() && said(label) == said(asked) {
        return true;
    }
    let (Some(theirs), Some(ours)) = (single(label), single(asked)) else {
        return true;
    };
    // 3a isn't in 3, but 3(a) is, and 3e, 3de and 3rd can be 3 itself.
    let own_letter = matches!(&theirs[..], [_, letters]
        if ours.len() == 1 && letters.chars().all(char::is_alphabetic)
            && spelled(label) == theirs.concat() && !ORDINALS.contains(&letters.as_str()));
    theirs.starts_with(&ours) && !own_letter
}

/// Whether an article's label is one number in this register, as `shapes` write it or in another
/// spelling, such as `(8)` or `8 bis`.
fn is_article(label: &str, shapes: &[String]) -> bool {
    let fits = |label: &str| shapes.iter().any(|shape| looks_like(label, shape));
    let bare = label.trim_matches([' ', '.', '(', ')', '[', ']']);
    let words = bare.split_whitespace().skip(1).map(str::to_lowercase);
    let mut unknown = words.filter(|w| w.chars().count() > 1 && !LATIN.contains(&w.as_str()));
    let whole = !bare.starts_with(DASHES) && !bare.ends_with(DASHES);
    fits(label) || whole && unknown.next().is_none() && fits(&spelled(label))
}

/// Whether `label` is what comes after `before` when letters count on: 77ff after 77ee or 77fe.
fn counts_on(before: &str, label: &str) -> bool {
    let split = |label: &str| {
        let number = label.trim_end_matches(|c: char| c.is_ascii_lowercase());
        (number.to_string(), label[number.len()..].to_string())
    };
    let ((earlier, letters), (number, wanted)) = (split(before), split(label));
    let next = |c: char| char::from_u32(c as u32 + 1).unwrap_or(c);
    let mut last = letters.clone();
    let raised = last.pop().map(|c| format!("{last}{}", next(c)));
    let doubled: String = letters.chars().map(next).collect();
    let same = letters.chars().all(|c| letters.starts_with(c));
    let numbered = number.ends_with(|c: char| c.is_ascii_digit());
    earlier == number && numbered && (raised.as_ref() == Some(&wanted) || same && doubled == wanted)
}

/// The articles whose label ends like 'and following', such as 77ff, but whose number simply counts
/// on from the article before them in the file.
fn counted(parts: &[Part]) -> Vec<(Place, &str)> {
    let articles = parts.iter().filter(|part| part.paragraph.is_none());
    let articles =
        articles.filter_map(|part| Some(((part.start, part.end), part.article.as_deref()?)));
    let articles: Vec<(Place, &str)> = articles.collect();
    let pairs = articles
        .windows(2)
        .filter(|pair| counts_on(pair[0].1, pair[1].1));
    pairs.map(|pair| pair[1]).collect()
}

/// Whether the text has this article's number with a raised one behind it, such as 3¹ or
/// `3<sup>1</sup>` in article 3, or in an article 31 that lost the difference.
fn says_raised(text: &str, label: &str) -> bool {
    const RAISED: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    let text = referred(text).replace("&lt;", "<").replace("&gt;", ">");
    let wanted = spelled(label);
    let digits = |text: &str| -> String { text.chars().take_while(char::is_ascii_digit).collect() };
    // Any element, because each publisher has its own name for raised text.
    let in_element = |after: &str| {
        let tag = after.trim_start().strip_prefix('<')?;
        let named = tag.starts_with(|c: char| c.is_alphabetic());
        let inside = tag.split_once('>').filter(|_| named)?.1.trim_start();
        let number = digits(inside);
        let closed = inside[number.len()..].trim_start().starts_with("</");
        (closed && !number.is_empty()).then_some(number)
    };
    let mut at = 0;
    while let Some(found) = text[at..].find(|c: char| c.is_ascii_digit()) {
        let start = at + found;
        let own = &text[start..];
        let end = own.find(|c: char| !c.is_ascii_alphanumeric());
        let (own, after) = own.split_at(end.unwrap_or(own.len()));
        at = start + own.len();
        let mut before = text[..start].chars().rev();
        let part_of_more = match before.next() {
            Some('.' | ':') => before.next().is_some_and(char::is_numeric),
            other => other.is_some_and(char::is_alphanumeric),
        };
        let raised: String = after
            .chars()
            .map_while(|c| RAISED.iter().position(|own| *own == c))
            .map(|digit| digit.to_string())
            .collect();
        let raised = match raised.is_empty() {
            true => in_element(after),
            false => Some(raised),
        };
        let own = own.to_lowercase();
        if !part_of_more && raised.is_some_and(|r| own == wanted || own + &r == wanted) {
            return true;
        }
    }
    false
}

/// Each article or paragraph that can belong to another article: an article's text outside its
/// paragraphs says its number with a raised one behind it, and this is what comes next in it.
pub fn after_raised<'a>(data: &[u8], units: &'a [Unit]) -> Vec<&'a Unit> {
    let mut found = Vec::new();
    for article in units.iter().filter(|unit| unit.paragraph.is_none()) {
        let inside = units.iter().filter(|unit| {
            unit.paragraph.is_some() && article.start <= unit.start && unit.end <= article.end
        });
        let mut inside: Vec<&Unit> = inside.collect();
        inside.sort_by_key(|unit| unit.start);
        let spans: Vec<Place> = inside.iter().map(|unit| (unit.start, unit.end)).collect();
        for (start, end) in uncovered(data, article.start, article.end, &spans) {
            let text = String::from_utf8_lossy(&data[start..end]);
            if says_raised(&text, &article.article) {
                let next = inside.iter().find(|unit| unit.start >= end);
                found.push(next.copied().unwrap_or(article));
            }
        }
    }
    found
}

/// The articles that share one number, when the number that is asked for starts with it. Readers
/// that drop the raised 1 of article 3¹ find article 3 twice, and one of the two is the other.
fn cut_short(parts: &[Part], asked: &str) -> BTreeSet<Place> {
    let asked = spelled(asked);
    let mut shared: HashMap<String, BTreeSet<Place>> = HashMap::new();
    for part in parts.iter().filter(|part| part.paragraph.is_none()) {
        let label = part.article.as_deref().map(spelled);
        if let Some(label) = label.filter(|own| asked.len() > own.len() && asked.starts_with(own)) {
            let places = shared.entry(label).or_default();
            places.insert((part.start, part.end));
        }
    }
    let twice = shared.into_values().filter(|places| places.len() > 1);
    twice.flatten().collect()
}

/// Where the article or paragraph could still be: text nobody divided, its number in parts without
/// law, and articles whose own label can stand for more than one.
fn places_to_check(
    data: &[u8],
    units: &[Unit],
    parts: &[Part],
    shapes: &[String],
    absent: &Absent,
) -> BTreeSet<Place> {
    let beside = parts.iter().filter(|part| part.no_law);
    let beside: Vec<Place> = beside.map(|part| (part.start, part.end)).collect();
    let edges: BTreeSet<usize> = parts
        .iter()
        .flat_map(|part| [part.start, part.end])
        .collect();

    // Split where the second reading starts a part, so that two annexes are two places.
    let unread = |start: usize, end: usize, read: &[Place]| {
        let covered = [read, &beside].concat();
        let mut pieces = Vec::new();
        for (first, last) in uncovered(data, start, end, &covered) {
            let mut from = first;
            for &cut in edges.range(first + 1..last).chain([&last]) {
                pieces.extend(trimmed(data, from, cut));
                from = cut;
            }
        }
        pieces
    };
    let counted = counted(parts);
    let numbered = |start: usize, end: usize, read: &[Place], label: &str| {
        let inside = beside
            .iter()
            .copied()
            .filter(|&(s, e)| start <= s && e <= end);
        let named = inside.filter(|&(s, e)| {
            let around = counted
                .iter()
                .find(|((from, to), _)| *from <= s && e <= *to);
            holds_number(&data[s..e], label, around.map(|(_, own)| *own))
        });
        let named: Vec<Place> = named.collect();
        named
            .into_iter()
            .filter(|&(s, e)| !uncovered(data, s, e, read).is_empty())
            .collect::<Vec<_>>()
    };

    let every_unit: Vec<Place> = units.iter().map(|unit| (unit.start, unit.end)).collect();
    let mut places = unread(0, data.len(), &every_unit);
    let article = Absent::new(&absent.article, None);
    let mut same = parts
        .iter()
        .filter(|part| part.paragraph.is_none() && names_part(&article, part))
        .peekable();
    if same.peek().is_none() {
        for part in parts
            .iter()
            .filter(|part| part.article.is_none() && !part.no_law)
        {
            let inside = every_unit.iter().copied();
            let inside = inside.filter(|&(start, end)| part.start <= start && end <= part.end);
            places.extend(unread(part.start, part.end, &inside.collect::<Vec<_>>()));
        }
        // The heading of another article can name this one, so parts without law count inside
        // articles too.
        places.extend(numbered(0, data.len(), &[], &absent.article));
        places.extend(cut_short(parts, &absent.article));
    }
    let of_parts = parts.iter().filter_map(|part| {
        let article = part.article.as_deref()?;
        Some((article, part.paragraph.as_deref(), part.start, part.end))
    });
    let of_units = units.iter().map(|unit| {
        let paragraph = unit.paragraph.as_deref();
        (unit.article.as_str(), paragraph, unit.start, unit.end)
    });
    for (article, paragraph, start, end) in of_units.chain(of_parts) {
        let unclear = match paragraph {
            None => {
                let open = !open_ranges(article, None).is_empty();
                !is_article(article, shapes) || open && !counted.contains(&((start, end), article))
            }
            Some(paragraph) => {
                let asked = absent
                    .paragraph
                    .as_deref()
                    .filter(|_| spelled(article) == spelled(&absent.article));
                asked.is_some_and(|asked| can_hold(paragraph, asked))
            }
        };
        if unclear {
            places.push((start, end));
        }
    }
    for whole in same {
        let inside = units.iter().filter(|unit| {
            unit.paragraph.is_some() && whole.start <= unit.start && unit.end <= whole.end
        });
        let inside: Vec<Place> = inside.map(|unit| (unit.start, unit.end)).collect();
        places.extend(unread(whole.start, whole.end, &inside));
        // An article that is there can't be asked for as a whole: `compare` refuses that before.
        let paragraph = absent.paragraph.as_deref().unwrap_or(&absent.article);
        places.extend(numbered(whole.start, whole.end, &inside, paragraph));
    }
    places.into_iter().collect()
}

/// Parts without law that do hold words, such as a title, or an element with an attribute. Whoever
/// called them that has to be right.
pub fn silent_words(data: &[u8], parts: &[Part]) -> Vec<Place> {
    let elements = elements(data).unwrap_or_default();
    let words = |part: &&Part| {
        let bytes = &data[part.start..part.end];
        let stated = elements.contains(&(part.start, part.end)) && bytes.contains(&b'=');
        let mut inside = false;
        // The text of a CDATA section stands between a `<` and a `>`.
        stated
            || bytes.windows(9).any(|w| w == b"<![CDATA[")
            || bytes.iter().any(|b| {
                inside = *b == b'<' || inside && *b != b'>';
                !inside && *b != b'>' && !b.is_ascii_whitespace()
            })
    };
    let silent = parts.iter().filter(|part| part.no_law).filter(words);
    silent.map(|part| (part.start, part.end)).collect()
}

fn given_reasons(absent: &Absent) -> Vec<(&Spot, String)> {
    let words = |reason: &str| {
        let words: Vec<String> = reason.split_whitespace().map(str::to_lowercase).collect();
        words.join(" ")
    };
    absent
        .mentions
        .iter()
        .map(|mention| (&mention.at, words(&mention.reason)))
        .collect()
}

/// Everything that decides whether an absence is proven.
pub struct Evidence<'a> {
    pub data: &'a [u8],
    pub units: &'a [Unit],
    pub parts: Option<&'a [Part]>,
    /// What an article number looks like in this register.
    pub shapes: &'a [String],
    /// The files in `inputs/` that belong to no edition. Any article could be in them.
    pub loose: &'a [(String, Bytes)],
}

/// Why one of the stated absences isn't proven, or `None`. Only then does it count, in a lookup and
/// the package.
pub fn unproven(evidence: &Evidence, every_absent: &[Absent], this: usize) -> Option<String> {
    let absent = &every_absent[this];
    let Evidence {
        data,
        units,
        shapes,
        loose,
        ..
    } = *evidence;
    let Some(parts) = evidence.parts else {
        return Some("there is no second reading of this file".into());
    };
    if !shapes
        .iter()
        .any(|shape| looks_like(&absent.article, shape))
    {
        return Some("this isn't an article number in this register".into());
    }
    let here = places_to_check(data, units, parts, shapes, absent);
    let files = loose.iter().map(|(path, _)| Spot::File(path.clone()));
    let bytes = here.iter().map(|&(start, end)| Spot::Bytes(start, end));
    let places: Vec<Spot> = files.chain(bytes).collect();
    let stated: Vec<&Spot> = absent.mentions.iter().map(|mention| &mention.at).collect();
    let missing = places.iter().filter(|place| !stated.contains(place));
    let missing: Vec<&Spot> = missing.collect();
    if !missing.is_empty() {
        return Some(format!(
            "nobody accounted for {} place(s) where it could be: {}",
            missing.len(),
            named_spots(&missing)
        ));
    }
    if stated.len() != places.len() {
        return Some(
            "a mention points at a place that isn't one to check, or at the same place twice"
                .into(),
        );
    }
    let same = |mention: &Mention| {
        let bytes = match &mention.at {
            Spot::Bytes(start, end) => Some(&data[*start..*end]),
            Spot::File(file) => loose
                .iter()
                .find(|(path, _)| path == file)
                .map(|(_, data)| &data[..]),
        };
        bytes.is_some_and(|bytes| sha256(bytes) == mention.sha256)
    };
    if !absent.mentions.iter().all(same) {
        return Some("a mention has another SHA-256 than the bytes it points at".into());
    }
    let given = given_reasons(absent);
    let different: HashSet<&String> = given.iter().map(|(_, reason)| reason).collect();
    let short = given
        .iter()
        .any(|(_, reason)| reason.split(' ').count() < 3);
    if short || different.len() < given.len() {
        return Some("each mention needs its own reason, in at least three words".into());
    }
    let others = every_absent
        .iter()
        .enumerate()
        .filter(|(at, _)| *at != this);
    let mut elsewhere = others.flat_map(|(_, other)| given_reasons(other));
    if elsewhere.any(|pair| given.contains(&pair)) {
        return Some(
            "a mention repeats the place and reason of another entry; say why this article or paragraph isn't there"
                .into(),
        );
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An invented file with its units and the parts of a second reading. Text in brackets is a
    /// list nobody divided.
    const DATA: &str =
        "Title 07\nArt 1 of 9 (1) Tea. loose text\nArt 2 cakes [list seven]\nAnnex I.Annex II.";

    fn part(text: &str, article: Option<&str>, paragraph: Option<&str>, no_law: bool) -> Part {
        let start = DATA.find(text).unwrap();
        Part {
            start,
            end: start + text.len(),
            article: article.map(str::to_string),
            paragraph: paragraph.map(str::to_string),
            no_law,
            status: Status::Unknown,
        }
    }

    fn lantern() -> (Vec<Unit>, Vec<Part>) {
        let mut parts = vec![
            part("Art 1 of 9 (1) Tea. loose text", Some("1"), None, false),
            part("(1) Tea.", Some("1"), Some("1"), false),
            part("Art 2 cakes [list seven]", Some("2"), None, false),
        ];
        let units = parts.iter().map(|part| Unit {
            article: part.article.clone().unwrap(),
            paragraph: part.paragraph.clone(),
            path: format!("/{}", part.start),
            parents: Vec::new(),
            start: part.start,
            end: part.end,
            status: Status::Unknown,
            more: Vec::new(),
        });
        let units = units.collect();
        for text in [
            "loose text",
            "[list seven]",
            "Annex I.",
            "Annex II.",
            "Art 2 cakes",
        ] {
            parts.push(part(text, None, None, false));
        }
        for text in ["Title 07", "Art 1 of 9"] {
            parts.push(part(text, None, None, true));
        }
        (units, ordered(parts, DATA.len()).unwrap())
    }

    #[test]
    fn every_place_where_an_article_could_still_be_is_named() {
        let (units, parts) = lantern();
        let loose = [
            "loose text",
            "Art 2 cakes",
            "[list seven]",
            "Annex I.",
            "Annex II.",
        ];
        let with = |title: &'static str| [&[title][..], &loose[..]].concat();
        for (article, paragraph, wanted) in [
            ("8", None, loose.to_vec()),
            ("7", None, with("Title 07")),
            ("9", None, with("Art 1 of 9")),
            ("007", None, with("Title 07")),
            ("1", Some("7"), vec!["loose text", "Annex I.", "Annex II."]),
            (
                "1",
                Some("9"),
                vec!["Art 1 of 9", "loose text", "Annex I.", "Annex II."],
            ),
            (
                "2",
                Some("7"),
                vec!["Art 2 cakes", "[list seven]", "Annex I.", "Annex II."],
            ),
        ] {
            let absent = Absent::new(article, paragraph);
            let places = places_to_check(DATA.as_bytes(), &units, &parts, &["9a".into()], &absent);
            let found: Vec<&str> = places
                .iter()
                .map(|&(start, end)| &DATA[start..end])
                .collect();
            assert_eq!(found, wanted, "{article} {paragraph:?}");
        }
    }

    #[test]
    fn a_number_counts_however_it_is_written() {
        for (text, label, counts) in [
            ("Article 7", "7", true),
            ("Article 107", "7", false),
            ("Article 70", "7", false),
            ("ARTICLE IV", "iv", true),
            ("Article 7Б", "7б", true),
            ("Article 7 a", "7a", true),
            ("Article 7a", "7 A", true),
            ("Articles 3 and 4", "4", true),
            ("Articles 3 and 4", "3a", false),
            ("Article 0", "0", true),
            ("Articles 5-9", "7", true),
            ("Articles 5a &#8211; 9", "7", true),
            ("Artikelen 5 tot en met 9", "7", true),
            ("Articles 5-6 and 8-9", "7", false),
            ("Articles 5 ff.", "7", true),
            ("Articles 5a ff.", "7", true),
            ("Artikelen 5 e.v.", "7", true),
            ("Articles 5 and following", "7", true),
            ("<title>Articles 5-</title>", "7", true),
            ("<title>Articles 5 &#8211;</title>", "7", true),
            ("Articles 8 ff.", "7", false),
            ("Article 5 - Boats", "7", false),
            ("Article 5 offers boats", "7", false),
            ("Article 5 even so", "7", false),
            ("version 1.0 UTF-8", "7", false),
            ("2024-01-01", "7", false),
            ("Article 7&#160;a", "7a", true),
            ("Artikelen 3:10-3:18", "3:14", true),
            ("Artikelen 3:10 tot en met 3:18", "3:14a", true),
            ("Artikelen 3:10 e.v.", "3:14", true),
            ("Artikelen 3:10-3:18", "3:19", false),
            ("Artikelen 2:1-2:5", "3:14", false),
            ("Artikelen 3:10-3:18", "14", false),
            ("Afdelingen 2-4", "3:14", true),
            ("Articles 5.-9.", "7", true),
            ("Articles (5)-(9)", "7", true),
            ("Articles [5]-[9]", "7", true),
            ("Articles 5(8)-9", "7", true),
            ("Articles 5aa-9", "7", true),
            ("Articles 5bis-9", "7", true),
            ("Articles 5aa ff.", "7", true),
            ("Articles 5 -- 9", "7", true),
            ("Articles 5<?break?>-9", "7", true),
            ("Articles <b>5</b>-<b>9</b>", "7", true),
            ("Artikelen 5 tot\n en met 9", "7", true),
            ("Articles 5 up to and including 9", "7", true),
            ("Artikelen 5 t.e.m. 9", "7", true),
            ("Artikelen 5 vlg.", "7", true),
            ("Articles 5 and up", "7", true),
            ("Articles 5, 9", "7", false),
            ("Articles 5(2) and 9", "7", false),
            ("Section 5.6 - 5.9", "7", false),
            ("Article <b>7</b>a", "7a", true),
            ("Article 7<sup>bis</sup>", "7bis", true),
            ("Article 1<i>5</i>", "15", true),
            ("Articles 10-1<i>5</i>", "12", true),
            ("Article <b>8</b>a", "7a", false),
            ("Articles 5 v.", "7", true),
            ("In force on 01-07-2012", "551", false),
            ("In force on 01-07-2012", "7", true),
            ("In force on 01-07-2012", "8", false),
            ("Articles 5-01-07-2012", "8", true),
            ("Articles 01-07-20123", "8", true),
            ("Articles 1-7-2012", "8", true),
            ("Articles 05-13-2012", "20", true),
            ("In force on 2091-12-18", "15", false),
            ("In force on 2091-12-18", "18", true),
            ("Articles 1991-13-18", "15", true),
            ("Articles 5-2091-12-18", "15", true),
            ("Articles 2091-12-18-30", "25", true),
            ("<nr>800</nr><day>18-12-2091</day>", "231ob", false),
            ("<nr>800</nr><day>2091-12-18</day>", "15", false),
            ("<day>18-12-2091</day><day>19-12-2091</day>", "231ob", false),
            ("<nr>800</nr>\n<day>18-12-2091</day>", "231ob", false),
            ("<nr>800</nr><day>18-12-2091</day>", "800", true),
            ("<nr>800</nr><day>18-12-2091</day>", "12", true),
            ("Articles <b>5-</b><b>01-07-2012</b>", "8", true),
            ("Articles <b>5</b>-<b>01-07-2012</b>", "8", true),
            ("<b>01-07-2012</b><b>-2020</b>", "2015", true),
            ("Articles 6<i>18-12-2091</i>", "230", true),
            ("Articles 6<b><i>18-12-2091</i></b>", "230", true),
            ("Articles 6<br/>18-12-2091</p>", "230", true),
            ("Articles <b><i>18-12-2091</i></b>5", "230", true),
            (
                "<article code=\"m1-251\" label=\"Article 251\">",
                "231ob",
                false,
            ),
            (
                "<article code=\"m1-251\" label=\"Article 251\">",
                "251",
                true,
            ),
            ("<day iso=\"2091-12-18\">", "15", false),
            ("<title label=\"Articles 5-9\">", "7", true),
            ("<title number='5-9'>", "7", true),
            ("<title label='art5-9'>", "7", true),
            ("<title>Articles m1-251</title>", "230", true),
            ("<!-- \"m1-251\" -->", "230", true),
        ] {
            assert_eq!(
                holds_number(text.as_bytes(), label, None),
                counts,
                "{text}, {label}"
            );
        }
        assert_eq!(spelled("(02 A)."), "2a");
        assert_ne!(spelled("1.02"), spelled("1.2"));
        assert_ne!(spelled("1 2"), spelled("12"));
    }

    #[test]
    fn a_disagreement_between_the_readings_is_named() {
        let (units, parts) = lantern();
        let codes = |units: &[Unit], parts: &[Part], absent: &[Absent]| -> Vec<&str> {
            let findings = compare(DATA.as_bytes(), units, parts, absent);
            findings.into_iter().map(|(code, _)| code).collect()
        };
        assert_eq!(codes(&units, &parts, &[Absent::new("8", None)]), [""; 0]);
        let mut moved = units.clone();
        moved[1].end -= 1;
        assert_eq!(
            codes(&moved, &parts, &[]),
            ["unit_differs_from_second_reading"]
        );
        let mut twice = parts.clone();
        twice.push(part("Annex I.", Some("2"), None, false));
        assert_eq!(codes(&units, &twice, &[]), ["unit_twice_in_second_reading"]);
        for (article, paragraph) in [("02.", None), ("1", Some("(01)"))] {
            let absent = [Absent::new(article, paragraph)];
            assert_eq!(
                codes(&units, &parts, &absent),
                ["absent_unit_in_second_reading"]
            );
        }
        let fewer: Vec<Part> = parts.iter().filter(|p| p.start != 0).cloned().collect();
        assert_eq!(codes(&units, &fewer, &[]), ["part_of_file_unaccounted"]);
    }

    #[test]
    fn text_between_the_parts_inside_a_part_is_unaccounted() {
        let parts = [(0, 11), (0, 3), (8, 11)].map(|(start, end)| Part {
            start,
            end,
            article: None,
            paragraph: None,
            no_law: false,
            status: Status::Unknown,
        });
        let found = unaccounted(b"one two  six", &parts);
        assert_eq!(found, BTreeSet::from([(4, 7), (11, 12)]));
    }
}

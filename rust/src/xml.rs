//! A strict XML 1.0 parser that keeps the byte offsets of every element.
//!
//! It refuses a file that isn't well-formed, so half a file never passes for a whole one. It also
//! refuses three things XML allows: a DOCTYPE, an encoding other than UTF-8, and names with letters
//! outside ASCII.

use crate::{Unreadable, unreadable};

#[derive(Debug)]
pub struct Element<'a> {
    pub name: &'a str,
    pub attributes: Vec<(&'a str, String)>,
    /// The text directly inside, without the text of the elements it holds.
    pub text: String,
    /// The offset of the `<` of its opening tag, and the one after the `>` of its closing tag.
    pub start: usize,
    pub end: usize,
    /// As places in the list `parse` returns.
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// Written as `<name/>`.
    pub self_closing: bool,
}

/// An attribute's name, and the start and end of its value.
type Placed<'d> = (&'d [u8], usize, usize);

impl Element<'_> {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        let mut attributes = self.attributes.iter();
        attributes
            .find(|(own, _)| *own == name)
            .map(|(_, value)| value.as_str())
    }

    /// The offset after its opening tag, and each attribute with the place of its value.
    fn opening<'d>(&self, data: &'d [u8]) -> (usize, Vec<Placed<'d>>) {
        let until = |from: usize, stop: &dyn Fn(u8) -> bool| {
            let rest = data[from..].iter();
            from + rest.take_while(|b| !stop(**b)).count()
        };
        let mut attributes = Vec::new();
        let mut at = self.start + 1 + self.name.len();
        loop {
            at = until(at, &|b| !b.is_ascii_whitespace());
            match data.get(at) {
                Some(b'/') => return (at + 2, attributes),
                None | Some(b'>') => return (at + 1, attributes),
                _ => {}
            }
            let name = at;
            at = until(at, &|b| b == b'=' || b.is_ascii_whitespace());
            let name = &data[name..at];
            let quote = until(at, &|b| matches!(b, b'"' | b'\''));
            let Some(&mark) = data.get(quote) else {
                return (data.len(), attributes);
            };
            at = until(quote + 1, &|b| b == mark);
            attributes.push((name, quote + 1, at));
            at += 1;
        }
    }

    /// Where the value of an attribute stands, between its quotes. `data` is the parsed file.
    pub fn attribute_place(&self, data: &[u8], name: &str) -> Option<(usize, usize)> {
        let (_, attributes) = self.opening(data);
        let mut attributes = attributes.into_iter();
        let (_, start, end) = attributes.find(|(own, _, _)| *own == name.as_bytes())?;
        Some((start, end))
    }

    /// Everything between its tags, `None` for `<name/>`.
    pub fn inside(&self, data: &[u8]) -> Option<(usize, usize)> {
        let closing = data[..self.end].iter().rposition(|b| *b == b'<')?;
        (!self.self_closing).then(|| (self.opening(data).0, closing))
    }
}

/// The text that these bytes of a file stand for.
pub(crate) fn plain(raw: &str) -> Option<String> {
    decode(raw, 0, false).ok()
}

/// Every element in the order of the file, the root first.
pub fn parse(data: &[u8]) -> Result<Vec<Element<'_>>, Unreadable> {
    parse_with_text(data, |_, _| {})
}

/// Report decoded text runs in reading order, including those after an inline element.
pub(crate) fn parse_with_text(
    data: &[u8],
    mut report: impl FnMut(usize, &str),
) -> Result<Vec<Element<'_>>, Unreadable> {
    let source = std::str::from_utf8(data).map_err(|error| malformed(error.valid_up_to()))?;
    let forbidden = |c: char| (c < ' ' && !is_space(c)) || matches!(c, '\u{FFFE}' | '\u{FFFF}');
    if let Some(at) = source.find(forbidden) {
        return Err(malformed(at));
    }
    let mut parser = Parser { source, at: 0 };
    parser.eat("\u{FEFF}");
    parser.declaration()?;

    let mut elements: Vec<Element> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    while parser.at < source.len() {
        let start = parser.at;
        if !parser.rest().starts_with('<') {
            let raw = parser.until_or_end("<");
            match open.last() {
                Some(&inside) if !raw.contains("]]>") => {
                    let text = decode(raw, start, false)?;
                    report(start, &text);
                    elements[inside].text.push_str(&text);
                }
                None if raw.chars().all(is_space) => {}
                _ => return Err(malformed(start)),
            }
        } else if parser.eat("<!--") {
            let comment = parser.until("-->", start)?;
            if comment.contains("--") || comment.ends_with('-') {
                return Err(malformed(start));
            }
        } else if parser.eat("<![CDATA[") {
            let &inside = open.last().ok_or(malformed(start))?;
            let raw = parser.until("]]>", start)?;
            let text = line_ends(raw);
            report(start, &text);
            elements[inside].text.push_str(&text);
        } else if parser.eat("<!") {
            let doctype = parser.rest().starts_with("DOCTYPE") && elements.is_empty();
            return Err(match doctype {
                true => unreadable("unsupported_markup", start),
                false => malformed(start),
            });
        } else if parser.eat("<?") {
            let target = parser.name()?;
            let spaced = parser.space();
            let rest = parser.until("?>", start)?;
            if target.eq_ignore_ascii_case("xml") || !(spaced || rest.is_empty()) {
                return Err(malformed(start));
            }
        } else if parser.eat("</") {
            let name = parser.name()?;
            parser.space();
            parser.expect(">")?;
            let closed = open.pop().filter(|&last| elements[last].name == name);
            elements[closed.ok_or(malformed(start))?].end = parser.at;
        } else {
            parser.expect("<")?;
            let name = parser.name()?;
            let attributes = parser.attributes()?;
            let self_closing = parser.eat("/");
            parser.expect(">")?;
            let (this, parent) = (elements.len(), open.last().copied());
            match parent {
                Some(parent) => elements[parent].children.push(this),
                None if this > 0 => return Err(malformed(start)),
                None => {}
            }
            elements.push(Element {
                name,
                attributes,
                text: String::new(),
                start,
                end: parser.at,
                parent,
                children: Vec::new(),
                self_closing,
            });
            if !self_closing {
                open.push(this);
            }
        }
    }
    match elements.is_empty() || !open.is_empty() {
        true => Err(malformed(source.len())),
        false => Ok(elements),
    }
}

struct Parser<'a> {
    source: &'a str,
    at: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.source[self.at..]
    }

    fn eat(&mut self, text: &str) -> bool {
        let found = self.rest().starts_with(text);
        self.at += if found { text.len() } else { 0 };
        found
    }

    fn expect(&mut self, text: &str) -> Result<(), Unreadable> {
        let at = self.at;
        self.eat(text).then_some(()).ok_or(malformed(at))
    }

    fn space(&mut self) -> bool {
        let rest = self.rest();
        let length = rest.len() - rest.trim_start_matches(is_space).len();
        self.at += length;
        length > 0
    }

    fn until_or_end(&mut self, end: &str) -> &'a str {
        let rest = self.rest();
        let found = &rest[..rest.find(end).unwrap_or(rest.len())];
        self.at += found.len();
        found
    }

    /// What stands before `end`, and moves past it. `start` is where the unclosed markup begins.
    fn until(&mut self, end: &str, start: usize) -> Result<&'a str, Unreadable> {
        let found = self.until_or_end(end);
        self.eat(end).then_some(found).ok_or(malformed(start))
    }

    fn name(&mut self) -> Result<&'a str, Unreadable> {
        let (rest, at) = (self.rest(), self.at);
        let first = |c: char| c.is_ascii_alphabetic() || matches!(c, '_' | ':');
        let other = |c: char| first(c) || c.is_ascii_digit() || matches!(c, '-' | '.');
        let length = rest.find(|c| !other(c)).unwrap_or(rest.len());
        if rest[length..].starts_with(|c: char| !c.is_ascii()) {
            return Err(unreadable("unsupported_markup", at));
        }
        self.at += length;
        let name = &rest[..length];
        name.starts_with(first).then_some(name).ok_or(malformed(at))
    }

    fn attributes(&mut self) -> Result<Vec<(&'a str, String)>, Unreadable> {
        let mut attributes: Vec<(&str, String)> = Vec::new();
        loop {
            let spaced = self.space();
            let start = self.at;
            if self.rest().starts_with(['/', '>', '?']) {
                return Ok(attributes);
            }
            let name = self.name()?;
            self.space();
            self.expect("=")?;
            self.space();
            let quote = if self.eat("\"") { "\"" } else { "'" };
            if quote == "'" {
                self.expect(quote)?;
            }
            let inside = self.at;
            let raw = self.until(quote, start)?;
            if !spaced || raw.contains('<') || attributes.iter().any(|(own, _)| *own == name) {
                return Err(malformed(start));
            }
            attributes.push((name, decode(raw, inside, true)?));
        }
    }

    /// Passes over `<?xml ...?>` when the file starts with one that names an encoding it can read.
    fn declaration(&mut self) -> Result<(), Unreadable> {
        let start = self.at;
        let rest = self.rest().strip_prefix("<?xml");
        if !rest.is_some_and(|rest| rest.starts_with(is_space)) {
            return Ok(());
        }
        self.eat("<?xml");
        let stated = self.attributes()?;
        self.expect("?>")?;
        let mut names = vec!["version", "encoding", "standalone"];
        names.retain(|name| stated.iter().any(|(own, _)| own == name));
        let in_order = stated.iter().map(|(name, _)| *name).eq(names);
        let value = |name| {
            let mut stated = stated.iter();
            stated
                .find(|(own, _)| *own == name)
                .map(|(_, value)| value.to_ascii_lowercase())
        };
        match value("encoding").as_deref() {
            None | Some("utf-8" | "us-ascii") => {}
            Some("iso-8859-1" | "utf-16" | "windows-1252") => {
                return Err(unreadable("unsupported_encoding", start));
            }
            Some(_) => return Err(malformed(start)),
        }
        let standalone = value("standalone").is_none_or(|v| v == "yes" || v == "no");
        match in_order && value("version").as_deref() == Some("1.0") && standalone {
            true => Ok(()),
            false => Err(malformed(start)),
        }
    }
}

fn malformed(at: usize) -> Unreadable {
    unreadable("malformed_xml", at)
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

fn line_ends(raw: &str) -> String {
    raw.replace("\r\n", "\n").replace('\r', "\n")
}

/// `raw`, which starts at byte `at`, with its line ends and references as XML reads them.
fn decode(raw: &str, at: usize, attribute: bool) -> Result<String, Unreadable> {
    let plain = |piece: &str| match attribute {
        true => line_ends(piece).replace(['\n', '\t'], " "),
        false => line_ends(piece),
    };
    let mut pieces = raw.split('&');
    let mut decoded = plain(pieces.next().unwrap_or_default());
    for piece in pieces {
        let here = at + (piece.as_ptr() as usize - raw.as_ptr() as usize) - 1;
        let (name, rest) = piece.split_once(';').ok_or(malformed(here))?;
        decoded.push(match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => character(name).ok_or(malformed(here))?,
        });
        decoded.push_str(&plain(rest));
    }
    Ok(decoded)
}

/// The character that `#233` or `#xE9` names.
fn character(name: &str) -> Option<char> {
    let number = name.strip_prefix('#')?;
    let (digits, radix) = match number.strip_prefix('x') {
        Some(digits) => (digits, 16),
        None => (number, 10),
    };
    let only_digits = digits.chars().all(|c| c.is_digit(radix));
    let code = only_digits.then(|| u32::from_str_radix(digits, radix).ok())??;
    char::from_u32(code)
        .filter(|&c| (c >= ' ' || is_space(c)) && !matches!(c, '\u{FFFE}' | '\u{FFFF}'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_element_runs_from_its_first_to_its_last_byte() {
        let file = "\u{feff}<a>caf\u{e9}<b n='1>2'/> <c><![CDATA[</a>]]></c></a>\n";
        let elements = parse(file.as_bytes()).unwrap();
        let found: Vec<&str> = elements.iter().map(|e| &file[e.start..e.end]).collect();
        let whole = "<a>caf\u{e9}<b n='1>2'/> <c><![CDATA[</a>]]></c></a>";
        assert_eq!(found, [whole, "<b n='1>2'/>", "<c><![CDATA[</a>]]></c>"]);
        assert_eq!(elements[1].attribute("n"), Some("1>2"));
        assert_eq!(elements[2].text, "</a>");
    }

    #[test]
    fn half_a_file_or_unknown_markup_is_refused() {
        for (file, reason) in [
            ("<a><b></a>", "malformed_xml"),
            ("<a>", "malformed_xml"),
            ("<a/><b/>", "malformed_xml"),
            ("<a>&nbsp;</a>", "malformed_xml"),
            ("<a n='1' n='2'/>", "malformed_xml"),
            ("<!DOCTYPE a><a/>", "unsupported_markup"),
            (
                "<?xml version='1.0' encoding='iso-8859-1'?><a/>",
                "unsupported_encoding",
            ),
        ] {
            assert_eq!(parse(file.as_bytes()).unwrap_err().reason, reason, "{file}");
        }
    }
}

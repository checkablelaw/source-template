//! JSON, read strictly and written the way the packages have it.

use crate::{Unreadable, unreadable};
use std::fmt::Write;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Null,
    Bool(bool),
    /// As it was written, so a number in a record never changes.
    Number(String),
    String(String),
    Array(Vec<Value>),
    /// In the order of the file.
    Object(Vec<(String, Value)>),
}

/// A value in a publisher's JSON file, with the bytes it stands in. For a text those include its
/// quotes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Json {
    pub kind: JsonKind,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonKind {
    Null,
    Bool(bool),
    /// As it was written.
    Number(String),
    Text(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    /// A name that an object gives twice makes the whole file unreadable.
    pub fn parse(data: &[u8]) -> Result<Json, Unreadable> {
        let text = std::str::from_utf8(data);
        let text = text.map_err(|error| unreadable("malformed_json", error.valid_up_to()))?;
        let mut parser = Parser { text, at: 0 };
        let whole = parser.whole();
        whole.map_err(|_| unreadable("malformed_json", parser.at))
    }

    pub fn get(&self, name: &str) -> Option<&Json> {
        let JsonKind::Object(members) = &self.kind else {
            return None;
        };
        let own = members.iter().find(|(own, _)| own == name);
        own.map(|(_, value)| value)
    }

    /// The values in a list, and nothing for any other value.
    pub fn items(&self) -> &[Json] {
        match &self.kind {
            JsonKind::Array(items) => items,
            _ => &[],
        }
    }

    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            JsonKind::Text(text) => Some(text),
            _ => None,
        }
    }
}

impl From<Json> for Value {
    fn from(json: Json) -> Value {
        match json.kind {
            JsonKind::Null => Value::Null,
            JsonKind::Bool(value) => Value::Bool(value),
            JsonKind::Number(number) => Value::Number(number),
            JsonKind::Text(text) => Value::String(text),
            JsonKind::Array(items) => Value::Array(items.into_iter().map(Value::from).collect()),
            JsonKind::Object(members) => {
                let members = members.into_iter();
                Value::Object(members.map(|(name, own)| (name, own.into())).collect())
            }
        }
    }
}

/// Deeper than any record, and far from the end of the stack.
const DEEPEST: usize = 64;

impl Value {
    pub fn parse(bytes: &[u8]) -> Result<Value, String> {
        let text = std::str::from_utf8(bytes)
            .map_err(|error| format!("isn't UTF-8 at byte {}", error.valid_up_to()))?;
        Parser { text, at: 0 }.whole().map(Value::from)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        let members = self.object()?;
        members
            .iter()
            .find(|(own, _)| own == key)
            .map(|(_, value)| value)
    }

    pub fn object(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Object(members) => Some(members),
            _ => None,
        }
    }

    pub fn array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn bool(&self) -> Option<bool> {
        match self {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// A byte offset or a size. `1.0` and `-1` aren't.
    pub fn offset(&self) -> Option<usize> {
        match self {
            Value::Number(number) => number.parse().ok(),
            _ => None,
        }
    }

    /// Adds a member, or gives the one with this name another value.
    pub fn set(&mut self, key: &str, value: Value) {
        if let Value::Object(members) = self {
            match members.iter_mut().find(|(own, _)| own == key) {
                Some((_, own)) => *own = value,
                None => members.push((key.into(), value)),
            }
        }
    }

    /// On one line.
    pub fn line(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, None);
        out
    }

    /// Two spaces per level.
    pub fn page(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, Some(0));
        out
    }

    fn write(&self, out: &mut String, depth: Option<usize>) {
        let (open, close, length) = match self {
            Value::Null => return out.push_str("null"),
            Value::Bool(value) => return out.push_str(if *value { "true" } else { "false" }),
            Value::Number(number) => return out.push_str(number),
            Value::String(text) => return write_text(text, out),
            Value::Array(items) => ('[', ']', items.len()),
            Value::Object(members) => ('{', '}', members.len()),
        };
        let inside = depth.map(|depth| depth + 1);
        let new_line = |out: &mut String, depth: Option<usize>| {
            if let Some(depth) = depth {
                out.push('\n');
                out.extend(std::iter::repeat_n("  ", depth));
            }
        };
        out.push(open);
        for at in 0..length {
            if at > 0 {
                out.push_str(if depth.is_some() { "," } else { ", " });
            }
            new_line(out, inside);
            match self {
                Value::Object(members) => {
                    write_text(&members[at].0, out);
                    out.push_str(": ");
                    members[at].1.write(out, inside);
                }
                Value::Array(items) => items[at].write(out, inside),
                _ => {}
            }
        }
        if length > 0 {
            new_line(out, depth);
        }
        out.push(close);
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Value::String(text.into())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Value::String(text)
    }
}

impl From<usize> for Value {
    fn from(number: usize) -> Self {
        Value::Number(number.to_string())
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Value::Bool(value)
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Value::Null, Into::into)
    }
}

impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(items: Vec<T>) -> Self {
        Value::Array(items.into_iter().map(Into::into).collect())
    }
}

pub fn object<const N: usize>(members: [(&str, Value); N]) -> Value {
    Value::Object(members.map(|(key, value)| (key.into(), value)).into())
}

fn write_text(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl Parser<'_> {
    fn wrong(&self, expected: &str) -> String {
        let before = &self.text[..self.at];
        let line = before.matches('\n').count() + 1;
        format!("line {line}, byte {}: expected {expected}", self.at)
    }

    fn space(&mut self) {
        let rest = &self.text[self.at..];
        self.at += rest.len() - rest.trim_start_matches([' ', '\t', '\r', '\n']).len();
    }

    fn eat(&mut self, text: &str) -> bool {
        let found = self.text[self.at..].starts_with(text);
        self.at += if found { text.len() } else { 0 };
        found
    }

    fn whole(&mut self) -> Result<Json, String> {
        let value = self.value(0)?;
        self.space();
        match self.at == self.text.len() {
            true => Ok(value),
            false => Err(self.wrong("the end of the file")),
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        self.space();
        let start = self.at;
        let kind = self.kind(depth)?;
        let end = self.at;
        Ok(Json { kind, start, end })
    }

    fn kind(&mut self, depth: usize) -> Result<JsonKind, String> {
        if depth > DEEPEST {
            return Err(self.wrong("fewer levels"));
        }
        if self.eat("{") {
            let mut members: Vec<(String, Json)> = Vec::new();
            self.space();
            while !self.eat("}") {
                if !members.is_empty() && !self.eat(",") {
                    return Err(self.wrong("',' or '}'"));
                }
                self.space();
                let key = self.string()?;
                self.space();
                if members.iter().any(|(own, _)| *own == key) {
                    return Err(self.wrong("each name once in an object"));
                }
                if !self.eat(":") {
                    return Err(self.wrong("':'"));
                }
                members.push((key, self.value(depth + 1)?));
                self.space();
            }
            return Ok(JsonKind::Object(members));
        }
        if self.eat("[") {
            let mut items = Vec::new();
            self.space();
            while !self.eat("]") {
                if !items.is_empty() && !self.eat(",") {
                    return Err(self.wrong("',' or ']'"));
                }
                items.push(self.value(depth + 1)?);
                self.space();
            }
            return Ok(JsonKind::Array(items));
        }
        for (word, value) in [
            ("null", JsonKind::Null),
            ("true", JsonKind::Bool(true)),
            ("false", JsonKind::Bool(false)),
        ] {
            if self.eat(word) {
                return Ok(value);
            }
        }
        match self.text[self.at..].starts_with('"') {
            true => self.string().map(JsonKind::Text),
            false => self.number(),
        }
    }

    fn digits(&mut self) -> usize {
        let rest = self.text[self.at..].bytes();
        let length = rest.take_while(u8::is_ascii_digit).count();
        self.at += length;
        length
    }

    fn number(&mut self) -> Result<JsonKind, String> {
        let start = self.at;
        self.eat("-");
        let zero = self.text[self.at..].starts_with('0');
        let whole = self.digits();
        let mut right = whole > 0 && (whole == 1 || !zero);
        if self.eat(".") {
            right &= self.digits() > 0;
        }
        if self.eat("e") || self.eat("E") {
            let _ = self.eat("+") || self.eat("-");
            right &= self.digits() > 0;
        }
        if !right {
            self.at = start;
            return Err(self.wrong("a value"));
        }
        Ok(JsonKind::Number(self.text[start..self.at].into()))
    }

    fn string(&mut self) -> Result<String, String> {
        if !self.eat("\"") {
            return Err(self.wrong("a text in double quotes"));
        }
        let mut out = String::new();
        loop {
            let rest = &self.text[self.at..];
            let plain = rest
                .find(|c: char| c == '"' || c == '\\' || c < ' ')
                .ok_or_else(|| self.wrong("a closing quote"))?;
            out.push_str(&rest[..plain]);
            self.at += plain;
            if self.eat("\"") {
                return Ok(out);
            }
            if !self.eat("\\") {
                return Err(self.wrong("an escaped control character"));
            }
            let escaped = self.text[self.at..].chars().next().unwrap_or(' ');
            let known = "\"\\/bfnrtu".find(escaped);
            let known = known.ok_or_else(|| self.wrong("a known escape"))?;
            self.at += 1;
            match known {
                8 => out.push(self.unicode()?),
                _ => out.push(['"', '\\', '/', '\u{8}', '\u{c}', '\n', '\r', '\t'][known]),
            }
        }
    }

    fn four(&mut self) -> Result<u32, String> {
        let digits = self.text.get(self.at..self.at + 4);
        let digits = digits.filter(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()));
        let code = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok());
        let code = code.ok_or_else(|| self.wrong("four hex digits"))?;
        self.at += 4;
        Ok(code)
    }

    fn unicode(&mut self) -> Result<char, String> {
        let first = self.four()?;
        let code = match first {
            0xD800..0xDC00 if self.eat("\\u") => {
                let second = self.four()?;
                let low = (0xDC00..0xE000).contains(&second);
                low.then(|| 0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00))
            }
            code => Some(code),
        };
        code.and_then(char::from_u32)
            .ok_or_else(|| self.wrong("a whole character"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_that_says_two_things_or_half_a_thing_is_refused() {
        for text in [
            r#"{"a": 1, "a": 2}"#,
            r#"{"a": 1,}"#,
            "[1,]",
            "[1] 2",
            "[01]",
            r#"["\ud83d"]"#,
            "[\"a\nb\"]",
            "[NaN]",
        ] {
            assert!(Value::parse(text.as_bytes()).is_err(), "{text}");
        }
    }

    #[test]
    fn a_text_comes_back_as_it_was() {
        let text = "caf\u{e9} \u{1F3EE} \"\\/\n\u{1}";
        let line = Value::from(text).line();
        assert_eq!(Value::parse(line.as_bytes()).unwrap().text(), Some(text));
        let escaped = Value::parse(br#""\ud83c\udfee \u00e9""#).unwrap();
        assert_eq!(escaped.text(), Some("\u{1F3EE} \u{e9}"));
    }
}

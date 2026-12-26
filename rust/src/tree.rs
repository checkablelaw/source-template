//! TOML, read by the `toml` crate into the same tree as JSON, with the place of each value.

use crate::json::{Json, JsonKind};
use crate::manifest::Fault;
use crate::source::one_line;
use std::ops::Range;
use toml::Spanned;
use toml::de::{DeTable, DeValue};

/// More than any Source has. `manifest --stdin` reads what strangers send.
pub const LARGEST: usize = 4 << 20;

pub fn parse(data: &[u8]) -> Result<Json, Fault> {
    let fault = |code, at, says: String| Fault {
        code,
        at,
        field: None,
        says,
    };
    if data.len() > LARGEST {
        let says = "is larger than 4 MiB".into();
        return Err(fault("too_large", None, says));
    }
    let text = std::str::from_utf8(data).map_err(|error| {
        let at = error.valid_up_to();
        fault("not_utf8", Some(at), format!("isn't UTF-8 at byte {at}"))
    })?;
    let whole = DeTable::parse(text).map_err(|error| {
        let at = error.span().map(|span| span.start);
        fault("malformed_toml", at, one_line(error.message()))
    })?;
    let span = whole.span();
    Ok(table(whole.into_inner(), span, text))
}

fn table(own: DeTable, span: Range<usize>, text: &str) -> Json {
    let mut members: Vec<(usize, String, Json)> = own
        .into_iter()
        .map(|(key, own)| {
            let at = key.span().start;
            (at, key.into_inner().into_owned(), value(own, text))
        })
        .collect();
    members.sort_by_key(|(at, ..)| *at);
    let members = members.into_iter().map(|(at, key, own)| {
        // The key says best where a wrong value or table is.
        (key, Json { start: at, ..own })
    });
    json(JsonKind::Object(members.collect()), span)
}

fn value(own: Spanned<DeValue>, text: &str) -> Json {
    let span = own.span();
    let kind = match own.into_inner() {
        DeValue::String(own) => JsonKind::Text(own.into_owned()),
        // As the file writes it, so a day stays the same with and without quotes.
        DeValue::Datetime(_) => JsonKind::Text(text[span.clone()].into()),
        DeValue::Boolean(own) => JsonKind::Bool(own),
        DeValue::Integer(own) => {
            let number = i128::from_str_radix(own.as_str(), own.radix());
            JsonKind::Number(number.map_or(own.as_str().into(), |own| own.to_string()))
        }
        DeValue::Float(own) => JsonKind::Number(own.as_str().into()),
        DeValue::Array(own) => {
            JsonKind::Array(own.into_iter().map(|own| value(own, text)).collect())
        }
        DeValue::Table(own) => return table(own, span, text),
    };
    json(kind, span)
}

fn json(kind: JsonKind, span: Range<usize>) -> Json {
    let (start, end) = (span.start, span.end);
    Json { kind, start, end }
}

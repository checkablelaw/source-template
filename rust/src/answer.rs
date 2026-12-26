//! What a reader in another language prints, and what `read` prints: one JSON object.

use crate::json::{Value, object};
use crate::more::OF_A_UNIT;
use crate::scan::Part;
use crate::source::one_line;
use crate::{Digest, Listed, OtherText, Reading, Status, Unit, Unreadable};
use std::borrow::Cow;

fn with_more(mut stated: Value, more: &[(String, Value)]) -> Value {
    for (name, value) in more {
        stated.set(name, value.clone());
    }
    stated
}

pub fn text_json(text: &OtherText) -> Value {
    let mut stated = object([
        ("path", text.path.as_str().into()),
        ("start", text.start.into()),
        ("end", text.end.into()),
        ("status", text.status.name().into()),
    ]);
    if let Some(kind) = &text.kind {
        stated.set("kind", kind.as_str().into());
    }
    with_more(stated, &text.more)
}

pub fn unit_json(unit: &Unit) -> Value {
    let stated = object([
        ("article", unit.article.as_str().into()),
        ("paragraph", unit.paragraph.clone().into()),
        ("path", unit.path.as_str().into()),
        ("parents", unit.parents.clone().into()),
        ("start", unit.start.into()),
        ("end", unit.end.into()),
        ("status", unit.status.name().into()),
    ]);
    with_more(stated, &unit.more)
}

pub fn unreadable_json(error: &Unreadable) -> Value {
    object([
        ("reason", error.reason.as_ref().into()),
        ("at", error.at.into()),
    ])
}

pub fn edition_json(answer: &Result<Reading, Unreadable>) -> Value {
    match answer {
        Err(error) => object([("unreadable", unreadable_json(error))]),
        Ok(reading) => {
            let mut stated = object([
                ("work", reading.work.clone().into()),
                ("edition", reading.edition.clone().into()),
                (
                    "units",
                    Value::Array(reading.units.iter().map(unit_json).collect()),
                ),
            ]);
            if let Some(texts) = &reading.texts {
                stated.set("texts", Value::Array(texts.iter().map(text_json).collect()));
            }
            stated
        }
    }
}

pub fn list_json(answer: &Result<Vec<Listed>, Unreadable>) -> Value {
    let row = |row: &Listed| {
        let mut in_force = object([("from", row.from.as_str().into())]);
        if let Some(until) = &row.until {
            in_force.set("until", until.as_str().into());
        }
        let mut stated = object([
            ("work", row.work.as_str().into()),
            ("edition", row.edition.as_str().into()),
            ("in_force", in_force),
            ("file", row.file.clone().into()),
            ("sha512", row.sha512.clone().into()),
        ]);
        if let Some(address) = &row.address {
            stated.set("address", address.as_str().into());
        }
        if let Some(withdrawn) = row.withdrawn {
            stated.set("withdrawn", Value::Bool(withdrawn));
        }
        stated
    };
    match answer {
        Err(error) => object([("unreadable", unreadable_json(error))]),
        Ok(rows) => object([("rows", Value::Array(rows.iter().map(row).collect()))]),
    }
}

pub fn digests_json(answer: &Result<Vec<Digest>, Unreadable>) -> Value {
    let row = |row: &Digest| {
        object([
            ("file", row.file.as_str().into()),
            ("sha512", row.sha512.as_str().into()),
        ])
    };
    match answer {
        Err(error) => object([("unreadable", unreadable_json(error))]),
        Ok(rows) => object([("rows", Value::Array(rows.iter().map(row).collect()))]),
    }
}

pub fn parts_json(parts: &Option<Vec<Part>>) -> Value {
    let part = |part: &Part| {
        object([
            ("start", part.start.into()),
            ("end", part.end.into()),
            ("article", part.article.clone().into()),
            ("paragraph", part.paragraph.clone().into()),
            ("no_law", part.no_law.into()),
            ("status", part.status.name().into()),
        ])
    };
    let parts = parts.as_ref();
    let parts = parts.map(|parts| Value::Array(parts.iter().map(part).collect()));
    object([("parts", parts.unwrap_or(Value::Null))])
}

/// The members of an object, exactly these and in this order.
fn members<'a, const N: usize>(value: &'a Value, names: [&str; N]) -> Option<[&'a Value; N]> {
    let own = value.object()?.iter().map(|(name, _)| name.as_str());
    let whole =
        own.clone().count() == N && names.iter().all(|name| own.clone().any(|n| n == *name));
    whole.then(|| names.map(|name| value.get(name).unwrap_or(&Value::Null)))
}

/// Which field is missing or doesn't belong there, for a message. The names can come from anywhere.
fn misfit(value: &Value, names: &[&str], optional: &[&str]) -> String {
    let Some(own) = value.object() else {
        return ": it isn't an object".into();
    };
    if let Some(name) = names.iter().find(|name| value.get(name).is_none()) {
        return format!(": '{name}' is missing");
    }
    let known = |name: &str| names.contains(&name) || optional.contains(&name);
    match own.iter().find(|(name, _)| !known(name)) {
        Some((name, _)) => format!(": '{}' isn't a field here", one_line(name)),
        None => ": a field has a value of another kind".into(),
    }
}

/// An object without the members it may leave out, and those members.
fn apart(value: &Value, optional: &[&str]) -> Option<(Value, Vec<(String, Value)>)> {
    let own = value.object()?.iter().cloned();
    let (more, rest) = own.partition(|(name, _)| optional.contains(&name.as_str()));
    Some((Value::Object(rest), more))
}

/// A text or null.
fn optional(value: &Value) -> Option<Option<String>> {
    match value {
        Value::Null => Some(None),
        value => value.text().map(|text| Some(text.into())),
    }
}

fn refusal(answer: &Value) -> Option<Unreadable> {
    let [stated] = members(answer, ["unreadable"])?;
    let [reason, at] = members(stated, ["reason", "at"])?;
    Some(Unreadable {
        reason: Cow::Owned(reason.text()?.into()),
        at: at.offset()?,
    })
}

/// What a Source's own check says about its files. `None` when it says neither yes nor no.
pub fn inputs(answer: &Value) -> Option<Result<(), String>> {
    if let Some([accepted]) = members(answer, ["accepted"]) {
        return accepted.bool()?.then_some(Ok(()));
    }
    let [refused] = members(answer, ["refused"])?;
    let reason = refused.text().filter(|text| !text.trim().is_empty())?;
    Some(Err(format!("the Source's own check refused it: {reason}")))
}

pub fn edition(answer: &Value) -> Result<Result<Reading, Unreadable>, String> {
    if let Some(error) = refusal(answer) {
        return Ok(Err(error));
    }
    let of_unit = [
        "article",
        "paragraph",
        "path",
        "parents",
        "start",
        "end",
        "status",
    ];
    let of_text = ["path", "start", "end", "status"];
    let beside_text = ["effective_from", "retroactive_amendments", "kind"];
    let whole = ["work", "edition", "units"];
    let unit = |value: &Value| {
        let (value, more) = apart(value, &OF_A_UNIT)?;
        let [article, paragraph, path, parents, start, end, status] = members(&value, of_unit)?;
        let parents: Option<Vec<String>> = parents
            .array()?
            .iter()
            .map(|parent| parent.text().map(str::to_string))
            .collect();
        Some(Unit {
            article: article.text()?.into(),
            paragraph: optional(paragraph)?,
            path: path.text()?.into(),
            parents: parents?,
            start: start.offset()?,
            end: end.offset()?,
            status: Status::named(status.text()?)?,
            more,
        })
    };
    let text = |value: &Value| {
        let (value, mut more) = apart(value, &beside_text)?;
        let [path, start, end, status] = members(&value, of_text)?;
        let kind = match more.iter().position(|(name, _)| name == "kind") {
            Some(at) => Some(more.remove(at).1.text()?.to_string()),
            None => None,
        };
        Some(OtherText {
            kind,
            path: path.text()?.into(),
            start: start.offset()?,
            end: end.offset()?,
            status: Status::named(status.text()?)?,
            more,
        })
    };
    let read = || {
        let (answer, more) = apart(answer, &["texts"])?;
        let [work, edition, units] = members(&answer, whole)?;
        let texts = match &more[..] {
            [] => None,
            [(_, texts)] => Some(texts.array()?.to_vec()),
            _ => return None,
        };
        let units = units.array()?.to_vec();
        Some((optional(work)?, optional(edition)?, units, texts))
    };
    let (work, edition, rows, listed) = read().ok_or_else(|| {
        format!(
            "the reader didn't return an edition{}",
            misfit(answer, &whole, &["texts"])
        )
    })?;
    let mut texts = listed.as_ref().map(|_| Vec::new());
    for (number, row) in (1..).zip(listed.iter().flatten()) {
        let row = text(row).ok_or_else(|| {
            let why = misfit(row, &of_text, &beside_text);
            format!("the reader returned a text that can't be used: number {number}{why}")
        })?;
        texts.get_or_insert_default().push(row);
    }
    let mut units = Vec::new();
    for (number, row) in (1..).zip(&rows) {
        units.push(unit(row).ok_or_else(|| {
            let why = misfit(row, &of_unit, &OF_A_UNIT);
            format!("the reader returned a unit that can't be used: number {number}{why}")
        })?);
    }
    Ok(Ok(Reading {
        work,
        edition,
        units,
        texts,
    }))
}

pub fn list(answer: &Value) -> Result<Result<Vec<Listed>, Unreadable>, String> {
    if let Some(error) = refusal(answer) {
        return Ok(Err(error));
    }
    let row = |value: &Value| {
        let (rest, _) = apart(value, &["address", "withdrawn"])?;
        let names = ["work", "edition", "in_force", "file", "sha512"];
        let [work, edition, in_force, file, sha512] = members(&rest, names)?;
        let more = |name| value.get(name).unwrap_or(&Value::Null);
        let known = ["from", "until"];
        let days = in_force.object()?;
        let whole = days
            .iter()
            .all(|(name, day)| known.contains(&name.as_str()) && day.text().is_some());
        let day = |name| in_force.get(name).and_then(Value::text).map(str::to_string);
        whole.then_some(Listed {
            work: work.text()?.into(),
            edition: edition.text()?.into(),
            from: day("from").unwrap_or_default(),
            until: day("until"),
            file: optional(file)?,
            address: optional(more("address"))?,
            sha512: optional(sha512)?,
            withdrawn: match more("withdrawn") {
                Value::Null => None,
                stated => Some(stated.bool()?),
            },
        })
    };
    let rows = members(answer, ["rows"]).and_then(|[rows]| rows.array());
    let rows = rows.and_then(|rows| rows.iter().map(row).collect());
    let rows = rows.ok_or("the reader didn't return a publisher's list that can be used");
    Ok(Ok(rows?))
}

pub fn digests(answer: &Value) -> Result<Result<Vec<Digest>, Unreadable>, String> {
    if let Some(error) = refusal(answer) {
        return Ok(Err(error));
    }
    let row = |value: &Value| {
        let [file, sha512] = members(value, ["file", "sha512"])?;
        Some(Digest {
            file: file.text()?.into(),
            sha512: sha512.text()?.into(),
        })
    };
    let rows = members(answer, ["rows"]).and_then(|[rows]| rows.array());
    let rows = rows.and_then(|rows| rows.iter().map(row).collect());
    Ok(Ok(rows.ok_or(
        "the reader didn't return a list of digests that can be used",
    )?))
}

pub fn parts(answer: &Value) -> Result<Option<Vec<Part>>, String> {
    let part = |value: &Value| {
        let names = ["start", "end", "article", "paragraph", "no_law", "status"];
        let [start, end, article, paragraph, no_law, status] = members(value, names)?;
        Some(Part {
            start: start.offset()?,
            end: end.offset()?,
            article: optional(article)?,
            paragraph: optional(paragraph)?,
            no_law: no_law.bool()?,
            status: Status::named(status.text()?)?,
        })
    };
    let missing = "the second reading didn't return parts";
    let [stated] = members(answer, ["parts"]).ok_or(missing)?;
    if *stated == Value::Null {
        return Ok(None);
    }
    let mut parts = Vec::new();
    for (number, row) in (1..).zip(stated.array().ok_or(missing)?) {
        let unusable =
            || format!("the second reading returned a part that can't be used: number {number}");
        parts.push(part(row).ok_or_else(unusable)?);
    }
    Ok(Some(parts))
}

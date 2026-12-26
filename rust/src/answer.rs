//! What a reader in another language prints, and what `read` prints: one JSON object.

use crate::json::{Value, object};
use crate::scan::Part;
use crate::{Digest, Listed, Reading, Status, Unit, Unreadable};
use std::borrow::Cow;

pub fn unit_json(unit: &Unit) -> Value {
    object([
        ("article", unit.article.as_str().into()),
        ("paragraph", unit.paragraph.clone().into()),
        ("path", unit.path.as_str().into()),
        ("parents", unit.parents.clone().into()),
        ("start", unit.start.into()),
        ("end", unit.end.into()),
        ("status", unit.status.name().into()),
    ])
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
        Ok(reading) => object([
            ("work", reading.work.clone().into()),
            ("edition", reading.edition.clone().into()),
            (
                "units",
                Value::Array(reading.units.iter().map(unit_json).collect()),
            ),
        ]),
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
    let unit = |value: &Value| {
        let names = [
            "article",
            "paragraph",
            "path",
            "parents",
            "start",
            "end",
            "status",
        ];
        let [article, paragraph, path, parents, start, end, status] = members(value, names)?;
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
        })
    };
    let read = || {
        let [work, edition, units] = members(answer, ["work", "edition", "units"])?;
        Some((optional(work)?, optional(edition)?, units.array()?))
    };
    let (work, edition, rows) = read().ok_or("the reader didn't return an edition")?;
    let mut units = Vec::new();
    for (number, row) in (1..).zip(rows) {
        let unusable = || format!("the reader returned a unit that can't be used: number {number}");
        units.push(unit(row).ok_or_else(unusable)?);
    }
    Ok(Ok(Reading {
        work,
        edition,
        units,
    }))
}

pub fn list(answer: &Value) -> Result<Result<Vec<Listed>, Unreadable>, String> {
    if let Some(error) = refusal(answer) {
        return Ok(Err(error));
    }
    let row = |value: &Value| {
        let names = ["work", "edition", "in_force", "file", "sha512"];
        let ([work, edition, in_force, file, sha512], address) = match value.get("address") {
            None => (members(value, names)?, &Value::Null),
            Some(address) => {
                let [a, b, c, d, e] = names;
                let [a, b, c, d, e, _] = members(value, [a, b, c, d, e, "address"])?;
                ([a, b, c, d, e], address)
            }
        };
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
            address: optional(address)?,
            sha512: optional(sha512)?,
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

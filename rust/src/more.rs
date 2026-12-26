//! What only some readers can state: since when an article has its text, which changes reach back,
//! the headings above it, what it refers to, and the texts outside the articles. The index keeps
//! these in the shape the Engine reads, and a name it doesn't know would make it refuse the package.

use crate::date::is_day;
use crate::json::Value;
use crate::source::{json_line, one_line};
use crate::{OtherText, Reading};
use std::collections::HashSet;

pub const DAYS: [&str; 2] = ["effective_from", "retroactive_amendments"];
pub const OF_A_UNIT: [&str; 4] = [
    "effective_from",
    "retroactive_amendments",
    "headings",
    "references",
];

const NOT_STATED: &str = "unknown";

/// Whether the reader states any of this. When it does, every article, paragraph and text has to
/// state its days, so that a day left out never passes for a day the file doesn't give.
pub fn states_more(reading: &Reading, size: usize) -> Result<bool, String> {
    if reading.texts.is_none() && reading.units.iter().all(|unit| unit.more.is_empty()) {
        return Ok(false);
    }
    let wrong = |kind: &str, path: &str, why: String| {
        format!(
            "the reader returned {kind} that can't be used: {}: {why}",
            one_line(path)
        )
    };
    for unit in &reading.units {
        check(&unit.more, &OF_A_UNIT, size).map_err(|why| wrong("a unit", &unit.path, why))?;
    }
    for text in reading.texts.iter().flatten() {
        let named = !text.path.is_empty() && text.kind.as_deref() != Some("");
        if !named || text.start >= text.end || text.end > size {
            let why = format!("{} {}", text.start, text.end);
            return Err(wrong("a text", &text.path, why));
        }
        check(&text.more, &DAYS, size).map_err(|why| wrong("a text", &text.path, why))?;
    }
    Ok(true)
}

fn check(more: &[(String, Value)], known: &[&str], size: usize) -> Result<(), String> {
    let mut seen = HashSet::new();
    for (name, value) in more {
        if !known.contains(&name.as_str()) || !seen.insert(name) {
            return Err(format!(
                "'{}' isn't a field here, or is there twice",
                one_line(name)
            ));
        }
        let fits = match name.as_str() {
            "effective_from" => day(value) || value.text() == Some(NOT_STATED),
            "retroactive_amendments" => {
                value.text() == Some(NOT_STATED) || every(value, |own| amendment(own, size))
            }
            "headings" => every(value, heading),
            _ => every(value, reference),
        };
        if !fits {
            let mut shown = json_line(value);
            if shown.chars().count() > 200 {
                shown = shown.chars().take(200).collect::<String>() + "...";
            }
            return Err(format!("{name} can't be {shown}"));
        }
    }
    match DAYS
        .iter()
        .find(|name| !seen.iter().any(|own| own == *name))
    {
        Some(name) => Err(format!(
            "{name} is missing. Write \"{NOT_STATED}\" when the reader can't tell, and null or [] only when the file \
             gives none"
        )),
        None => Ok(()),
    }
}

fn every(value: &Value, fits: impl Fn(&Value) -> bool) -> bool {
    value.array().is_some_and(|items| items.iter().all(fits))
}

/// Whether `value` has exactly these members, once each.
fn has(value: &Value, names: &[&str]) -> bool {
    value.object().is_some_and(|members| {
        members.len() == names.len()
            && names
                .iter()
                .all(|name| members.iter().any(|(own, _)| own == name))
    })
}

fn day(value: &Value) -> bool {
    *value == Value::Null || value.text().is_some_and(is_day)
}

fn text_or_null(value: Option<&Value>) -> bool {
    value.is_some_and(|value| *value == Value::Null || value.text().is_some())
}

/// `start` and `end` of a place within `around`.
fn place(value: &Value, around: (usize, usize)) -> Option<(usize, usize)> {
    let offset = |key| value.get(key).and_then(Value::offset);
    let (start, end) = (offset("start")?, offset("end")?);
    (around.0 <= start && start < end && end <= around.1).then_some((start, end))
}

fn amendment(value: &Value, size: usize) -> bool {
    let names = [
        "back_to",
        "dates",
        "notices",
        "editorial",
        "paragraphs",
        "start",
        "end",
    ];
    let Some(own) = place(value, (0, size)).filter(|_| has(value, &names)) else {
        return false;
    };
    let list = |key, names: &[&str], fits: &dyn Fn(&Value) -> bool| {
        value.get(key).is_some_and(|list| {
            every(list, |item| {
                has(item, names) && place(item, own).is_some() && fits(item)
            })
        })
    };
    value.get("back_to").is_some_and(day)
        && list("dates", &["date", "scope", "start", "end"], &|item| {
            item.get("date").is_some_and(day) && text_or_null(item.get("scope"))
        })
        && list("notices", &["start", "end"], &|_| true)
        && list("editorial", &["start", "end"], &|_| true)
        && list("paragraphs", &["number", "start", "end"], &|item| {
            text_or_null(item.get("number"))
        })
}

fn heading(value: &Value) -> bool {
    has(value, &["kind", "label", "number", "title"])
        && value.get("kind").and_then(Value::text).is_some()
        && ["label", "number", "title"]
            .iter()
            .all(|key| text_or_null(value.get(key)))
}

fn reference(value: &Value) -> bool {
    let stated = |key| {
        let text = value.get(key).and_then(Value::text);
        text.is_some_and(|text| !text.is_empty())
    };
    has(value, &["work", "jci"]) && stated("work") && stated("jci")
}

/// A line for whoever compares the reader with the file, because no second reading confirms this.
pub fn line(reading: &Reading) -> String {
    let texts: &[OtherText] = reading.texts.as_deref().unwrap_or_default();
    let every = reading.units.iter().map(|unit| &unit.more);
    let every: Vec<_> = every.chain(texts.iter().map(|text| &text.more)).collect();
    let count = |name: &str, fits: &dyn Fn(&Value) -> bool| {
        let own = every.iter().filter(|more| {
            more.iter()
                .any(|(own, value)| own.as_str() == name && fits(value))
        });
        own.count()
    };
    let unknown = |value: &Value| value.text() == Some(NOT_STATED);
    let filled = |value: &Value| value.array().is_some_and(|items| !items.is_empty());
    let days = |value: &Value| value.text().is_some_and(is_day);
    format!(
        "{} with a first day, {} without one, {} unknown; {} with a change that reaches back, {} unknown; {} with \
         references; {} text(s) outside the articles",
        count(DAYS[0], &days),
        count(DAYS[0], &|value| *value == Value::Null),
        count(DAYS[0], &unknown),
        count(DAYS[1], &filled),
        count(DAYS[1], &unknown),
        count("references", &filled),
        texts.len()
    )
}

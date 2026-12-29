//! A collection with a parent reference, expanded children and their status-qualified links.
use crate::relation_xml::Description;
use crate::{
    Json, JsonKind, Link, MadeBy, Place, Record, Resolved, Stated, Unread, Unreadable, Value,
    unreadable,
};
use std::collections::{BTreeMap, BTreeSet};

const ODATA: [&str; 14] = [
    "context",
    "number",
    "kind",
    "part",
    "removed",
    "parents",
    "suffix",
    "children",
    "decisions",
    "id",
    "status",
    "accepted",
    "prefix",
    "refuse_next_page",
];
const XML: [&str; 5] = ["root", "id", "from", "unread", "link"];

/// Whether `format` chooses XML. The keys of the other form are refused, never ignored.
pub fn is_xml(config: &Value) -> Result<bool, String> {
    let (xml, own) = match config.get("format").and_then(Value::text) {
        Some("xml") => (true, &XML[..]),
        Some("odata") => (false, &ODATA[..]),
        _ => return Err("[reader.relation] needs format = \"xml\" or \"odata\"".into()),
    };
    let mut keys = config.object().unwrap().iter().map(|(key, _)| key.as_str());
    if let Some(other) = keys.find(|key| *key != "format" && !own.contains(key)) {
        return Err(format!(
            "[reader.relation] has a key of another format: {other}"
        ));
    }
    Ok(xml)
}

pub fn check(config: &Value) -> Result<(), String> {
    if is_xml(config)? {
        return Description::new(config).map(|_| ());
    }
    let mut fields = BTreeSet::new();
    for key in [
        "context",
        "accepted",
        "prefix",
        "number",
        "kind",
        "part",
        "removed",
        "parents",
        "suffix",
        "children",
        "decisions",
        "id",
        "status",
    ] {
        let value = config
            .get(key)
            .and_then(Value::text)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format!("[reader.relation] needs {key}"))?;
        if !matches!(key, "context" | "accepted" | "prefix")
            && (!value.chars().all(|c| c.is_alphanumeric() || c == '_') || !fields.insert(value))
        {
            return Err(format!(
                "[reader.relation] needs a distinct field name for {key}"
            ));
        }
    }
    Ok(())
}

pub fn reader(config: Value) -> Result<Box<crate::ReadRecords>, String> {
    if is_xml(&config)? {
        let own = Description::new(&config)?;
        return Ok(Box::new(move |data| Ok(own.read(data))));
    }
    Ok(Box::new(move |data| Ok(read(&config, data))))
}

fn only(row: &Json, keys: &[&str]) -> Result<(), Unreadable> {
    let JsonKind::Object(fields) = &row.kind else {
        return Err(unreadable("not_a_record", row.start));
    };
    if let Some((_, value)) = fields.iter().find(|(key, _)| !keys.contains(&key.as_str())) {
        return Err(unreadable("unknown_member", value.start));
    }
    Ok(())
}

fn list<'a>(row: &'a Json, key: &str) -> Result<&'a [Json], Unreadable> {
    match row.get(key).map(|v| &v.kind) {
        Some(JsonKind::Array(items)) => Ok(items),
        _ => Err(unreadable("no_relation_list", row.start)),
    }
}

fn text(row: &Json, key: &str) -> Result<Stated, Unreadable> {
    row.get(key)
        .filter(|v| v.text().is_some())
        .and_then(Stated::json)
        .ok_or(unreadable("unusable_field", row.start))
}

fn unique(seen: &mut BTreeSet<String>, stated: &Stated, row: &Json) -> Result<(), Unreadable> {
    if !seen.insert(stated.value.clone()) {
        return Err(unreadable("listed_twice", row.start));
    }
    Ok(())
}

fn property(data: &[u8], row: &Json, key: &str) -> Result<Stated, Unreadable> {
    // Locate the actual key before this array, never a matching string elsewhere in the row.
    let array = row
        .get(key)
        .ok_or(unreadable("no_relation_list", row.start))?;
    let before = data[..array.start].trim_ascii_end();
    let key_end = before
        .strip_suffix(b":")
        .unwrap_or_default()
        .trim_ascii_end();
    if !key_end.ends_with(format!("\"{key}\"").as_bytes()) {
        return Err(unreadable("no_relation_name", array.start));
    }
    let end = key_end.len() - 1;
    Ok(Stated {
        value: key.into(),
        at: Place::Bytes {
            start: end - key.len(),
            end,
        },
    })
}

fn read(config: &Value, data: &[u8]) -> Result<Vec<Record>, Unreadable> {
    let field = |key| config.get(key).unwrap().text().unwrap();
    let [
        number,
        kind,
        part,
        removed,
        parents,
        suffix,
        children,
        decisions,
        id,
        status,
    ] = [
        "number",
        "kind",
        "part",
        "removed",
        "parents",
        "suffix",
        "children",
        "decisions",
        "id",
        "status",
    ]
    .map(field);
    let root = Json::parse(data)?;
    only(&root, &["@odata.context", "@odata.nextLink", "value"])?;
    if root.get("@odata.context").and_then(Json::text) != Some(field("context")) {
        return Err(unreadable("unsupported_context", root.start));
    }
    let mut record = Record::default();
    let mut links = BTreeMap::new();
    let mut add =
        |from: &Stated, kind: Stated, to: Stated, resolved: Option<Resolved>, row: &Json| {
            let key = (from.value.clone(), kind.value.clone(), to.value.clone());
            let index = *links.entry(key).or_insert_with(|| {
                record.links.push(Link {
                    from: Some(from.clone()),
                    kind,
                    to,
                    resolved,
                    made_by: MadeBy::Publisher,
                    maker: None,
                    details: Vec::new(),
                    at: Vec::new(),
                });
                record.links.len() - 1
            });
            record.links[index].at.push(Place::object(row));
        };
    let mut skip = |what: &str, row: Option<&Json>| {
        record.unread.push(Unread {
            what: what.into(),
            at: row.map(Place::object),
        })
    };
    let deleted = |row: &Json| match row.get(removed).map(|v| &v.kind) {
        Some(JsonKind::Bool(b)) => Ok(*b),
        _ => Err(unreadable("unusable_removed", row.start)),
    };
    if let Some(next) = root.get("@odata.nextLink") {
        if config.get("refuse_next_page").and_then(Value::bool) == Some(true) {
            return Err(unreadable("further_page", next.start));
        }
        skip("a further page", None);
    }
    let mut shared: Option<BTreeMap<String, Stated>> = None;
    let mut documents = BTreeSet::new();
    for row in list(&root, "value")? {
        only(row, &[number, kind, part, removed, parents, children])?;
        let folders = list(row, parents)?;
        let mut here = BTreeMap::new();
        for folder in folders {
            only(folder, &[number, suffix, removed])?;
            deleted(folder)?;
            let parent = folder
                .get(number)
                .and_then(Stated::json)
                .ok_or(unreadable("unusable_field", folder.start))?;
            here.entry(parent.value.clone()).or_insert(parent);
        }
        if let Some(common) = &mut shared {
            common.retain(|k, _| here.contains_key(k));
        } else {
            shared = Some(here);
        }
        if deleted(row)? {
            skip("a removed document", Some(row));
            continue;
        }
        let from = text(row, number)?;
        unique(&mut documents, &from, row)?;
        let label = text(row, kind)?;
        let digits = |v: &Stated| v.value.bytes().all(|b| b.is_ascii_digit());
        if let [folder] = folders
            && !deleted(folder)?
            && matches!(folder.get(suffix).map(|v| &v.kind), Some(JsonKind::Null))
            && let Some(parent) = folder.get(number).and_then(Stated::json).filter(digits)
            && let Some(sub) = row.get(part).and_then(Stated::json).filter(digits)
        {
            let target = format!("{}{}-{}", field("prefix"), parent.value, sub.value);
            add(
                &from,
                label,
                parent,
                Some(Resolved::ByFields {
                    id: target,
                    rest: vec![sub],
                }),
                row,
            );
        } else {
            skip("an unresolved document number", Some(row));
        }
        let mut seen = BTreeSet::new();
        for child in list(row, children)? {
            only(child, &[number, kind, removed, decisions])?;
            if deleted(child)? {
                skip("a removed child", Some(child));
                continue;
            }
            let child_id = text(child, number)?;
            unique(&mut seen, &child_id, child)?;
            add(
                &from,
                property(data, row, children)?,
                child_id.clone(),
                None,
                row,
            );
            let mut ids = BTreeSet::new();
            for item in list(child, decisions)? {
                only(item, &[id, kind, status, removed])?;
                let key = text(item, id)?;
                if key.value.len() != 36
                    || !key.value.bytes().enumerate().all(|(i, b)| {
                        if matches!(i, 8 | 13 | 18 | 23) {
                            b == b'-'
                        } else {
                            b.is_ascii_hexdigit() && !b.is_ascii_uppercase()
                        }
                    })
                {
                    return Err(unreadable("unusable_id", item.start));
                }
                unique(&mut ids, &key, item)?;
                if deleted(item)? {
                    skip("a removed decision", Some(item));
                } else if item.get(status).and_then(Json::text) != Some(field("accepted")) {
                    skip("a decision that isn't final", Some(item));
                } else if let Ok(label) = text(item, kind) {
                    add(&child_id, label, key, None, child);
                } else {
                    skip("a decision without a kind", Some(item));
                }
            }
        }
    }
    let common = shared.ok_or(unreadable("empty_link_set", root.start))?;
    if common.len() != 1 {
        return Err(unreadable("not_one_set", root.start));
    }
    record.id = common.into_values().next();
    Ok(vec![record])
}

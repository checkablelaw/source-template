//! The same Examplia format, read by code. Copy this over `src/main.rs` and change it when
//! `reader.conf` can't describe your format, for instance because an article's number has to be
//! worked out.

use checkable_source::{Listed, Reading, Status, Unit, Unreadable, run, sha512, unreadable, xml};
use std::process::ExitCode;

fn main() -> ExitCode {
    run(|readers| {
        readers.edition = Box::new(|data| Ok(read(data)));
        readers.list = Box::new(|data| Ok(read_publisher_list(data)));
    })
}

fn read(data: &[u8]) -> Result<Reading, Unreadable> {
    if !data.starts_with(b"<") {
        return Err(unreadable("not_examplia_xml", 0));
    }
    let elements = xml::parse(data)?;
    let mut units: Vec<Unit> = Vec::new();
    let mut statuses: Vec<Status> = Vec::new();
    for element in &elements {
        let around = element.parent.map(|parent| statuses[parent]);
        let status = status(element, around)?;
        statuses.push(status);
        let refusal = unreadable("unsupported_structure", element.start);
        let parent = element.parent.map(|parent| &elements[parent]);
        let number = element.attribute("number").unwrap_or_default().trim();
        let is_unit = match (parent.map(|parent| parent.name), element.name) {
            (None, "act") | (Some("act"), "title") => false,
            (Some("act"), "article") | (Some("article"), "para") => true,
            _ => return Err(refusal),
        };
        if !is_unit {
            continue;
        }
        if number.is_empty() || element.self_closing {
            return Err(refusal);
        }
        // The last unit without a paragraph is the article around this one.
        let article = units.iter().rfind(|unit| unit.paragraph.is_none());
        let article = article.filter(|_| element.name == "para");
        let unit = Unit {
            article: article.map_or(number, |article| &article.article).into(),
            paragraph: article.map(|_| number.into()),
            path: match article {
                Some(article) => format!("{}/Para{number}", article.path),
                None => format!("/Article{number}"),
            },
            parents: article.iter().map(|a| a.path[1..].into()).collect(),
            start: element.start,
            end: element.end,
            status,
            more: Vec::new(),
        };
        if units.iter().any(|other| other.path == unit.path) {
            return Err(refusal);
        }
        units.push(unit);
    }
    let name = |attribute| {
        let stated = elements[0].attribute(attribute);
        let stated = stated.filter(|name| !name.is_empty());
        stated.ok_or(unreadable("unnamed_edition", elements[0].start))
    };
    let (work, edition) = (name("id")?.into(), name("edition")?.into());
    match units.is_empty() {
        true => Err(unreadable("no_articles", 0)),
        false => Ok(Reading {
            work: Some(work),
            edition: Some(edition),
            units,
            texts: None,
        }),
    }
}

/// What the file marks this element as, with the status of the element around it.
fn status(element: &xml::Element, around: Option<Status>) -> Result<Status, Unreadable> {
    let around = around.unwrap_or(Status::Unknown);
    let own = element.attribute("status");
    Ok(match (own, around, element.name) {
        // Never guess what a new mark means.
        (Some(mark), ..) if !["valid", "planned", "gone"].contains(&mark) => {
            return Err(unreadable("unsupported_status", element.start));
        }
        (Some("gone"), ..) | (_, Status::Repealed, _) => Status::Repealed,
        (Some("planned"), ..) | (_, Status::NotYetInForce, _) => Status::NotYetInForce,
        // Only the article's own mark says that it's in force, and its paragraphs follow it.
        (Some("valid"), _, "article") => Status::Current,
        (_, around, "para") => around,
        _ => Status::Unknown,
    })
}

fn read_publisher_list(data: &[u8]) -> Result<Vec<Listed>, Unreadable> {
    let elements = xml::parse(data)?;
    let (list, rows) = elements.split_first().expect("a parsed file has a root");
    let refusal = |at| unreadable("unsupported_structure", at);
    let work = list.attribute("work").filter(|work| !work.is_empty());
    let work = work.filter(|_| list.name == "editions");
    let work = work.ok_or(refusal(list.start))?;
    let row = |row: &xml::Element| {
        let needed = |name| {
            let value = row.attribute(name).filter(|value| !value.is_empty());
            value.map(String::from).ok_or(refusal(row.start))
        };
        if row.name != "edition" || row.parent != Some(0) {
            return Err(refusal(row.start));
        }
        let digest = row.attribute("sha512");
        Ok(Listed {
            work: work.into(),
            edition: needed("label")?,
            from: needed("in-force")?,
            until: row.attribute("until").map(String::from),
            file: row.attribute("file").map(String::from),
            address: None,
            sha512: digest.map(|d| sha512(d, row.start)).transpose()?,
            withdrawn: match row.attribute("withdrawn") {
                None => None,
                Some("yes") => Some(true),
                Some("no") => Some(false),
                Some(_) => return Err(unreadable("unsupported_status", row.start)),
            },
        })
    };
    rows.iter().map(row).collect()
}

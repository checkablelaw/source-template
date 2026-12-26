//! A Source of papers and decisions, in invented XML. Run it in `profiles/document`.

use checkable_source::{
    Basis, DateRole, Extent, Link, MadeBy, Mark, Passage, Place, Record, Resolved, Stated, Text,
    Unread, Unreadable, run, unreadable, xml,
};
use std::process::ExitCode;

fn main() -> ExitCode {
    run(|readers| readers.records = Box::new(|data| Ok(read(data))))
}

fn read(data: &[u8]) -> Result<Vec<Record>, Unreadable> {
    let elements = xml::parse(data)?;
    match elements[0].name {
        "list" => Ok(rows(data, &elements)),
        "document" => Ok(vec![document(data, &elements)?]),
        _ => Err(unreadable("unknown_format", 0)),
    }
}

/// The publisher's own list, with a digest for each file.
fn rows(data: &[u8], elements: &[xml::Element]) -> Vec<Record> {
    let rows = elements.iter().filter(|element| element.name == "row");
    let row = |row: &xml::Element| {
        let stated = |name| Stated::attribute(data, row, name);
        Record {
            id: stated("id"),
            kind: stated("kind"),
            language: stated("language"),
            file: stated("file"),
            digest: stated("sha256"),
            dates: stated("decided")
                .map(|day| (DateRole::DecidedOn, day))
                .into_iter()
                .collect(),
            ..Record::default()
        }
    };
    rows.map(row).collect()
}

fn document(data: &[u8], elements: &[xml::Element]) -> Result<Record, Unreadable> {
    let root = &elements[0];
    let mut record = Record {
        id: Stated::attribute(data, root, "id"),
        kind: Stated::attribute(data, root, "kind"),
        language: Stated::attribute(data, root, "language"),
        ..Record::default()
    };
    for element in elements {
        let refusal = unreadable("unsupported_structure", element.start);
        let words = || Stated::text(data, element).ok_or(refusal.clone());
        match element.name {
            "document" | "section" | "plain" | "skipped" => {}
            "unread" => record.unread.push(Unread {
                what: "a part without a known form".into(),
                at: Some(Place::of(element)),
            }),
            "printed-as" => record.places.push(words()?),
            "published" => record.dates.push((DateRole::PublishedOn, words()?)),
            "decided" => record.dates.push((DateRole::DecidedOn, words()?)),
            "held" => record.dates.push((DateRole::HeldOn, words()?)),
            "concluded" => record.dates.push((DateRole::ConcludedOn, words()?)),
            "withdrawn" => record.mark = Some((Mark::Withdrawn, words()?)),
            "annex-to" => record.links.push(annex_to(data, element, words()?)?),
            "text" => {
                let text = record.text.get_or_insert(Text {
                    inside: Some((element.start, element.end)),
                    passages: Vec::new(),
                    paragraphs: Vec::new(),
                    commencement: Vec::new(),
                });
                let children = element.children.iter().map(|&child| &elements[child]);
                if element.attribute("paragraphs") == Some("all") {
                    let own = children.clone();
                    let own = own.filter(|child| matches!(child.name, "section" | "plain"));
                    text.paragraphs = own.map(Place::of).collect();
                }
                let inside = |own: &&xml::Element| {
                    own.name == "section" && element.start < own.start && own.end < element.end
                };
                for section in elements.iter().filter(inside) {
                    let number = section.attribute("number").ok_or(refusal.clone())?;
                    let (extent, reasons) = match section.attribute("end") {
                        Some("unsure") => (
                            Extent::EndNotCertain,
                            vec!["the end may belong to the next section".into()],
                        ),
                        _ => (Extent::Whole, Vec::new()),
                    };
                    text.passages.push(Passage {
                        labels: vec![number.into()],
                        at: Place::of(section),
                        basis: Basis::Marked,
                        extent,
                        language: Stated::attribute(data, section, "language"),
                        reasons,
                    });
                    if section.text.contains("into force") {
                        text.commencement.push(Place::of(section));
                    }
                }
            }
            _ => return Err(refusal),
        }
    }
    Ok(record)
}

/// The file only writes `90001 nr. 7`. The identifier `kst-90001-7` is made of those numbers.
fn annex_to(data: &[u8], element: &xml::Element, to: Stated) -> Result<Link, Unreadable> {
    let kind = Stated::attribute(data, element, "label");
    let id = to.value.replace(" nr. ", "-");
    Ok(Link {
        from: None,
        kind: kind.ok_or(unreadable("unsupported_structure", element.start))?,
        resolved: Some(Resolved::ByNumber(format!("kst-{id}"))),
        to,
        made_by: MadeBy::Publisher,
        maker: None,
        details: Vec::new(),
        at: vec![Place::of(element)],
    })
}

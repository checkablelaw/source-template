//! A Source of links, in an invented answer of a SPARQL service that spreads each link over three
//! rows. Run it in `profiles/relation`.

use checkable_source::{
    DateRole, Detail, Json, Link, MadeBy, Place, Record, Stated, Unread, Unreadable, run,
    unreadable,
};
use std::collections::BTreeMap;
use std::process::ExitCode;

fn main() -> ExitCode {
    run(|readers| readers.records = Box::new(|data| Ok(read(data))))
}

fn read(data: &[u8]) -> Result<Vec<Record>, Unreadable> {
    let answer = Json::parse(data)?;
    let rows = answer.get("results").and_then(|own| own.get("bindings"));
    let rows = rows.ok_or(unreadable("unsupported_structure", 0))?;
    let mut links: BTreeMap<&str, BTreeMap<&str, &Json>> = BTreeMap::new();
    for row in rows.items() {
        let refusal = unreadable("unsupported_structure", row.start);
        let text = |name| value(row, name).and_then(Json::text).ok_or(refusal.clone());
        let known = links.entry(text("link")?).or_default();
        if known.insert(text("property")?, row).is_some() {
            return Err(refusal);
        }
    }
    let mut record = Record::default();
    for rows in links.values() {
        match link(rows) {
            Some(link) => record.links.push(link),
            None => record.unread.extend(rows.values().map(|row| Unread {
                what: "a row of a link that isn't whole".into(),
                at: Some(Place::object(row)),
            })),
        }
    }
    Ok(vec![record])
}

fn value<'a>(row: &'a Json, name: &str) -> Option<&'a Json> {
    row.get(name)?.get("value")
}

fn link(rows: &BTreeMap<&str, &Json>) -> Option<Link> {
    let stated = |property| Stated::json(value(rows.get(property)?, "value")?);
    let (from, kind, to) = (stated("from")?, stated("kind")?, stated("to")?);
    let maker = Stated::json(value(rows["from"], "link")?)?;
    // Only these two prefixes are explained by the service. Any other stays unknown.
    let made_by = match maker.value.split('-').next()? {
        "lx" => MadeBy::Machine,
        "rvr" => MadeBy::Another("Examplia Court Register".into()),
        _ => MadeBy::NotStated,
    };
    let details = [
        ("to edition", Detail::ToEdition),
        ("as known on", Detail::ToAsKnownOn),
        ("decided", Detail::FromDate(DateRole::DecidedOn)),
        ("court", Detail::FromIssuedBy),
    ];
    let details = details.into_iter();
    let details = details.filter_map(|(name, detail)| Some((detail, stated(name)?)));
    let details = details.collect();
    Some(Link {
        from: Some(from),
        kind,
        to,
        resolved: None,
        made_by,
        maker: Some(maker),
        details,
        at: rows.values().map(|row| Place::object(row)).collect(),
    })
}

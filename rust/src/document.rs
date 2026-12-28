//! Paired XML records. The Source names paths, never offsets or answers.
use crate::{
    Basis, DateRole, Extent, Link, MadeBy, Passage, Place, Record, Stated, Text, Unread, Value,
    conf::is_name,
    xml::{self, Element},
};
use std::collections::{HashMap, HashSet};

fn field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::text)
}
fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::array).unwrap_or_default()
}

pub fn check(v: &Value) -> Result<(), String> {
    if let Some(rules) = v.get("refuse") {
        let blank = |p: &Value| p.text().is_none_or(|s| s.trim().is_empty());
        let ids = list(rules, "ids");
        let phrases = list(rules, "title_phrases");
        if ids.is_empty() && phrases.is_empty()
            || ids.iter().chain(phrases).any(blank)
            || rules.get("title").is_some() != !phrases.is_empty()
            || rules.get("title").is_some_and(blank)
        {
            return Err("reader.document.refuse needs ids or a title with title_phrases".into());
        }
    }
    let path = |s: &str| s.split('/').all(is_name);
    for key in [
        "metadata",
        "id",
        "language",
        "kind",
        "scheme",
        "published_on",
    ] {
        if !field(v, key).is_some_and(|s| !s.trim().is_empty()) {
            return Err(format!("reader.document needs {key}"));
        }
    }
    if !path(field(v, "metadata").unwrap())
        || list(v, "embedded").is_empty()
        || list(v, "passage").is_empty()
    {
        return Err("reader.document needs metadata, embedded and passage paths".into());
    }
    for key in [
        "embedded",
        "annex",
        "commencement",
        "text",
        "quoted",
        "ignore",
    ] {
        if list(v, key).iter().any(|p| !p.text().is_some_and(path)) {
            return Err(format!("invalid {key} path"));
        }
    }
    let contains =
        |a: &str, b: &str| a == b || b.strip_prefix(a).is_some_and(|s| s.starts_with('/'));
    for ignored in list(v, "ignore") {
        let ignored = ignored.text().unwrap();
        for key in ["embedded", "annex", "text"] {
            if list(v, key).iter().any(|p| {
                let p = p.text().unwrap();
                contains(ignored, p) || contains(p, ignored)
            }) {
                return Err(format!("ignore overlaps {key}: {ignored}"));
            }
        }
    }
    if list(v, "text").is_empty()
        || list(v, "kinds").is_empty()
        || list(v, "kinds")
            .iter()
            .any(|p| p.text().unwrap().trim().is_empty())
    {
        return Err("reader.document needs text paths and allowed kinds".into());
    }
    if list(v, "phrases").is_empty() != list(v, "commencement").is_empty()
        || list(v, "phrases")
            .iter()
            .any(|p| p.text().unwrap().trim().is_empty())
    {
        return Err("give commencement paths and phrases together".into());
    }
    for name in list(v, "signal_inline") {
        if !name.text().is_some_and(is_name) || !list(v, "other").contains(name) {
            return Err("signal_inline needs element names from other".into());
        }
    }
    let mut signals = HashSet::new();
    for rule in list(v, "signal") {
        if !field(rule, "path").is_some_and(|s| {
            path(s)
                && signals.insert(s)
                && list(v, "text").iter().any(|body| {
                    let body = body.text().unwrap();
                    s != body && contains(body, s)
                })
        }) {
            return Err("signal needs a unique path inside the text".into());
        }
        let blank = |p: &Value| p.text().is_none_or(|s| s.trim().is_empty());
        let phrases = list(rule, "phrases");
        let ordered = list(rule, "ordered");
        if (phrases.is_empty() && ordered.is_empty())
            || phrases.iter().any(blank)
            || ordered.iter().any(|p| {
                p.array()
                    .is_none_or(|pair| pair.len() != 2 || pair.iter().any(blank))
            })
        {
            return Err("signal needs nonempty phrases or ordered pairs of phrases".into());
        }
    }
    let mut paths = HashSet::new();
    for rule in list(v, "passage") {
        if let Some(single) = rule.get("unnumbered")
            && (["heading", "label"]
                .iter()
                .any(|k| field(single, k).is_none_or(|s| s.trim().is_empty()))
                || !field(rule, "number").is_some_and(|s| s.contains('/') && !s.starts_with("../")))
        {
            return Err(
                "unnumbered needs a heading, a label and a number path inside a heading".into(),
            );
        }
        if !field(rule, "path").is_some_and(|s| {
            path(s)
                && paths.insert(s)
                && !list(v, "other")
                    .iter()
                    .any(|item| item.text() == s.rsplit('/').next())
                && list(v, "text").iter().any(|body| {
                    s.strip_prefix(body.text().unwrap())
                        .is_some_and(|suffix| suffix.starts_with('/'))
                })
        }) || !field(rule, "number").is_some_and(|s| path(s.strip_prefix("../").unwrap_or(s)))
            || ["inline", "language_in"]
                .iter()
                .any(|k| field(rule, k).is_some_and(|s| !is_name(s)))
        {
            return Err("invalid or repeated passage path or number".into());
        }
    }
    Ok(())
}

// Ignore only an external PUBLIC identifier with an empty subset. Never load a DTD.
fn elements<'a>(
    data: &'a [u8],
    copy: &'a mut Vec<u8>,
    report: impl FnMut(usize, &str),
) -> Result<Vec<Element<'a>>, String> {
    let raw = std::str::from_utf8(data).map_err(|e| e.to_string())?;
    let mut rest = raw.trim_start_matches('\u{feff}');
    if rest.starts_with("<?xml ") {
        rest = rest.split_once("?>").ok_or("invalid declaration")?.1;
    }
    let mut root = None;
    let bytes = if let Some(after) = rest.trim_start().strip_prefix("<!DOCTYPE ") {
        let (decl, _) = after.split_once("[]>").ok_or("unsupported document type")?;
        let (name, ids) = decl
            .split_once(" PUBLIC ")
            .ok_or("unsupported document type")?;
        let parts: Vec<_> = ids.split('"').collect();
        if !is_name(name)
            || !matches!(parts.as_slice(),["",a," ",b,""] if !a.is_empty()&&!b.is_empty())
            || ids.contains(['<', '>', '[', ']', '&', '%'])
        {
            return Err("unsupported document type".into());
        }
        root = Some(name);
        let start = raw.len() - rest.trim_start().len();
        copy.extend_from_slice(data);
        copy[start..raw.len() - after.len() + decl.len() + 3].fill(b' ');
        &copy[..]
    } else {
        data
    };
    let parsed = xml::parse_with_text(bytes, report).map_err(|e| e.to_string())?;
    if root.is_some_and(|n| parsed[0].name != n) {
        return Err("wrong document root".into());
    }
    Ok(parsed)
}

fn matches_path(nodes: &[Element], at: usize, path: &str) -> bool {
    let mut pos = Some(at);
    for part in path.rsplit('/') {
        let Some(i) = pos else { return false };
        if nodes[i].name != part {
            return false;
        }
        pos = nodes[i].parent;
    }
    pos.is_none()
}

pub(crate) fn check_ids(
    config: &Value,
    documents: &[crate::records::Document],
) -> Result<(), String> {
    let Some(rules) = config.get("refuse") else {
        return Ok(());
    };
    for document in documents {
        for id in list(rules, "ids") {
            if let Some(rest) = document.id.strip_prefix(id.text().unwrap())
                && (rest.is_empty() || rest.starts_with('-') && rest.len() > 1)
            {
                return Err(format!(
                    "document_refused\t{}\tid",
                    crate::source::one_line(&document.id)
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn check_titles<'a>(
    config: &Value,
    documents: &[crate::records::Document],
    file: impl Fn(&str) -> Option<&'a [u8]>,
) -> Result<(), String> {
    let Some(rules) = config.get("refuse") else {
        return Ok(());
    };
    let Some(title) = field(rules, "title") else {
        return Ok(());
    };
    let normal = |s: &str| {
        s.to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let phrases: Vec<_> = list(rules, "title_phrases")
        .iter()
        .map(|s| normal(s.text().unwrap()))
        .collect();
    for document in documents {
        let refused = |why: &str| {
            format!(
                "document_refused\t{}\t{why}",
                crate::source::one_line(&document.id)
            )
        };
        let mut seen = false;
        for path in document
            .versions
            .iter()
            .flat_map(|v| &v.snapshots)
            .flat_map(|s| &s.files)
        {
            let data = file(path).ok_or_else(|| refused("missing_file"))?;
            let mut copy = Vec::new();
            let nodes = elements(data, &mut copy, |_, _| {}).map_err(|_| refused("invalid_xml"))?;
            for (i, node) in nodes.iter().enumerate() {
                if node.attribute("name") != Some(title)
                    || !(matches_path(&nodes, i, field(config, "metadata").unwrap())
                        || list(config, "embedded")
                            .iter()
                            .any(|p| matches_path(&nodes, i, p.text().unwrap())))
                {
                    continue;
                }
                let value = normal(node.attribute("content").unwrap_or_default());
                seen |= !value.is_empty();
                if phrases.iter().any(|phrase| value.contains(phrase)) {
                    return Err(refused("title"));
                }
            }
        }
        if !seen {
            return Err(refused("missing_title"));
        }
    }
    Ok(())
}

pub fn read(v: &Value, data: &[u8]) -> Result<Result<Vec<Record>, crate::Unreadable>, String> {
    read_for(v, data, None)
}

pub(crate) fn read_for(
    v: &Value,
    data: &[u8],
    expected: Option<&str>,
) -> Result<Result<Vec<Record>, crate::Unreadable>, String> {
    let mut copy = vec![];
    let mut runs = vec![];
    let signals = !list(v, "signal").is_empty() || !list(v, "commencement").is_empty();
    let nodes = elements(data, &mut copy, |start, text| {
        if signals {
            runs.push((start, text.to_owned()));
        }
    })?;
    if signals {
        let inline = list(v, "signal_inline");
        for node in &nodes {
            if !inline.iter().any(|name| name.text() == Some(node.name)) {
                // Both ends separate words, including where text follows a closing tag.
                runs.push((node.start, " ".into()));
                runs.push((node.end - 1, " ".into()));
            }
        }
        runs.sort_unstable_by_key(|(at, _)| *at);
    }
    let meta = field(v, "metadata").unwrap();
    let separate = meta.split('/').next() == Some(nodes[0].name);
    let mut record = Record::default();
    let mut dates = std::collections::BTreeSet::new();
    for (at, e) in nodes.iter().enumerate() {
        let here = |s: &str| matches_path(&nodes, at, s);
        let selected = |key| list(v, key).iter().any(|p| here(p.text().unwrap()));
        if here(meta) || selected("embedded") {
            let name = e.attribute("name").ok_or("metadata without name")?;
            let is = |k| field(v, k) == Some(name);
            let value = || Stated::attribute(data, e, "content").ok_or("missing metadata value");
            let slot = if is("id") || is("id_url") {
                Some(&mut record.id)
            } else if is("kind") && e.attribute("scheme") == field(v, "scheme") {
                Some(&mut record.kind)
            } else if is("language") {
                Some(&mut record.language)
            } else {
                None
            };
            if let Some(slot) = slot {
                let mut stated = value()?;
                if is("id_url") {
                    let (start, end) = e.attribute_place(data, "content").unwrap();
                    let url = std::str::from_utf8(&data[start..end]).unwrap();
                    let base = url
                        .strip_suffix("/metadata.xml")
                        .ok_or("unknown metadata URL")?;
                    let (prefix, id) = base.rsplit_once('/').ok_or("missing identifier")?;
                    if !prefix.starts_with("https://")
                        || id.is_empty()
                        || id.contains(['?', '#', '&', '%'])
                    {
                        return Err("invalid metadata URL".into());
                    }
                    stated = Stated::bytes(data, start + prefix.len() + 1, start + base.len())
                        .ok_or("missing identifier")?;
                }
                if slot.replace(stated).is_some() {
                    return Err(format!("duplicate {name}"));
                }
            } else if let Some(role) = [
                DateRole::PublishedOn,
                DateRole::SignedOn,
                DateRole::ConcludedOn,
                DateRole::IssuedOn,
            ]
            .into_iter()
            .find(|r| is(r.name()))
            {
                let stated = value()?;
                let day = crate::proof::day_of(&stated.value);
                if dates.insert((role, day.unwrap_or_else(|| stated.value.clone()))) {
                    record.dates.push((role, stated));
                }
            } else if list(v, "links").iter().any(|p| p.text() == Some(name))
                && e.attribute("content") != Some("")
            {
                record.links.push(Link {
                    from: None,
                    kind: Stated::attribute(data, e, "name").ok_or("missing link kind")?,
                    to: value()?,
                    resolved: None,
                    made_by: MadeBy::Publisher,
                    maker: None,
                    details: vec![],
                    at: vec![Place::of(e)],
                });
            }
        }
    }
    // A passage can be unreadable even though the metadata identifies the document.
    let id = record.id.as_ref().ok_or("document without identifier")?;
    if expected.is_some_and(|expected| expected != id.value) {
        return Err("file_names_another_document".into());
    }
    if let Some(kind) = &record.kind
        && !list(v, "kinds")
            .iter()
            .any(|k| k.text() == Some(&kind.value))
    {
        return Err("document kind not allowed".into());
    }
    if separate {
        if record.kind.is_none()
            || !record
                .dates
                .iter()
                .any(|(r, _)| *r == DateRole::PublishedOn)
        {
            return Err("incomplete metadata".into());
        }
        if record.language.is_none() {
            let why = format!(
                "missing metadata language: {}",
                field(v, "language").unwrap()
            );
            if v.get("allow_missing_language").and_then(Value::bool) != Some(true) {
                return Err(why);
            }
            record.unread.push(Unread {
                what: why,
                at: None,
            });
        }
    } else if let Err(error) = passages(v, data, &nodes, &runs, &mut record) {
        return Ok(Err(error));
    }
    Ok(Ok(vec![record]))
}

fn after_phrase<'a>(sentence: &'a str, phrase: &str) -> Option<&'a str> {
    sentence.match_indices(phrase).find_map(|(at, _)| {
        let rest = &sentence[at + phrase.len()..];
        (!sentence[..at].ends_with(char::is_alphanumeric)
            && !rest.starts_with(char::is_alphanumeric))
        .then_some(rest)
    })
}

fn signal(rule: &Value, words: &str) -> bool {
    if list(rule, "phrases")
        .iter()
        .any(|p| words.contains(&p.text().unwrap().to_lowercase()))
    {
        return true;
    }
    list(rule, "ordered").iter().any(|pair| {
        let pair = pair.array().unwrap();
        let first = pair[0].text().unwrap().to_lowercase();
        let second = pair[1].text().unwrap().to_lowercase();
        words.split(['.', '!', '?', '…']).any(|sentence| {
            after_phrase(sentence, &first)
                .and_then(|rest| after_phrase(rest, &second))
                .is_some()
        })
    })
}

fn passages(
    v: &Value,
    data: &[u8],
    nodes: &[Element],
    runs: &[(usize, String)],
    record: &mut Record,
) -> Result<(), crate::Unreadable> {
    let mut text = Text {
        inside: None,
        passages: vec![],
        paragraphs: vec![],
        commencement: vec![],
    };
    let mut numbered: HashMap<usize, usize> = HashMap::new();
    // A wrapper counts only when it actually leads to a described part of this file.
    let mut wrappers = HashSet::new();
    for (at, e) in nodes.iter().enumerate() {
        if ["embedded", "text", "annex", "ignore"].iter().any(|key| {
            list(v, key)
                .iter()
                .any(|p| matches_path(nodes, at, p.text().unwrap()))
        }) {
            let mut parent = e.parent;
            while let Some(i) = parent {
                if !wrappers.insert(i) {
                    break;
                }
                parent = nodes[i].parent;
            }
        }
    }
    let mut body = None;
    let mut skip_until = 0;
    'element: for (at, e) in nodes.iter().enumerate() {
        let error = |reason| crate::unreadable(reason, e.start);
        let here = |s: &str| matches_path(nodes, at, s);
        let selected = |key| list(v, key).iter().any(|p| here(p.text().unwrap()));
        if selected("text") {
            if e.start < skip_until || body.replace(e.end).is_some() {
                return Err(error("multiple or excluded document texts"));
            }
            continue;
        }
        if e.start < skip_until {
            continue;
        }
        if selected("annex") {
            record.unread.push(Unread {
                what: "annex".into(),
                at: Some(Place::of(e)),
            });
            skip_until = e.end;
            continue;
        }
        if body.is_none_or(|end| e.start >= end) {
            if selected("ignore") {
                skip_until = e.end;
                continue;
            }
            if !e.text.trim().is_empty() || !(wrappers.contains(&at) || selected("embedded")) {
                return Err(error("undescribed element outside document text"));
            }
            continue;
        }
        if selected("quoted") {
            skip_until = e.end;
            continue;
        }
        // A path-specific signal replaces the shared phrases only at that path.
        let scoped = list(v, "signal")
            .iter()
            .find(|r| here(field(r, "path").unwrap()));
        if let Some(rule) = scoped.or_else(|| selected("commencement").then_some(v)) {
            // Markup can split a word, and a run of whitespace can separate two words.
            let start = runs.partition_point(|(pos, _)| *pos < e.start);
            let content: String = runs[start..]
                .iter()
                .take_while(|(pos, _)| *pos < e.end)
                .map(|(_, text)| text.as_str())
                .collect();
            let words = content.split_whitespace().collect::<Vec<_>>().join(" ");
            if signal(rule, &words.to_lowercase()) {
                text.commencement.push(Place::of(e))
            }
        }
        let Some(rule) = list(v, "passage")
            .iter()
            .find(|r| here(field(r, "path").unwrap()))
        else {
            if !list(v, "other").iter().any(|p| p.text() == Some(e.name)) {
                return Err(error("undescribed element in document text"));
            }
            continue;
        };
        let mut n = at;
        let mut steps = field(rule, "number").unwrap().split('/').peekable();
        let mut fixed = None;
        while let Some(step) = steps.next() {
            if step == ".." {
                n = nodes[n].parent.ok_or_else(|| error("missing parent"))?;
                continue;
            }
            let mut found = nodes[n]
                .children
                .iter()
                .copied()
                .filter(|&i| nodes[i].name == step);
            let Some(next) = found.next() else {
                if steps.peek().is_none()
                    && let Some(single) = rule.get("unnumbered")
                {
                    let heading = &nodes[n];
                    let parts = heading.children.iter().map(|&i| &nodes[i]);
                    if heading.text.trim().is_empty()
                        && parts.clone().all(|part| part.children.is_empty())
                    {
                        let words = parts.flat_map(|part| part.text.split_whitespace());
                        if words.eq(field(single, "heading").unwrap().split_whitespace()) {
                            fixed = field(single, "label");
                            break;
                        }
                    }
                }
                if rule.get("optional").and_then(Value::bool) == Some(true) {
                    continue 'element;
                }
                return Err(error("missing passage number"));
            };
            n = next;
            if found.next().is_some() {
                return Err(error("ambiguous passage number"));
            }
        }
        let label = if let Some(label) = fixed {
            label.to_owned()
        } else {
            let mut label = nodes[n]
                .text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if rule.get("lowercase").and_then(Value::bool) == Some(true) {
                label = label.to_lowercase()
            }
            if !nodes[n].children.is_empty() {
                let [child] = nodes[n].children[..] else {
                    return Err(error("ambiguous inline number"));
                };
                if Some(nodes[child].name) != field(rule, "inline")
                    || !nodes[child].children.is_empty()
                    || nodes[n]
                        .inside(data)
                        .is_none_or(|(_, end)| end != nodes[child].end)
                {
                    return Err(error("unsupported inline number"));
                }
                label.push_str(nodes[child].text.trim());
            }
            let label = label
                .strip_prefix(field(rule, "prefix").unwrap_or(""))
                .ok_or_else(|| error("missing number prefix"))?;
            label.strip_suffix('.').unwrap_or(label).to_owned()
        };
        if label.is_empty() {
            return Err(error("empty number"));
        }
        let ancestors = || std::iter::successors(e.parent, |&i| nodes[i].parent);
        let mut labels = Vec::new();
        if rule.get("parent").and_then(Value::bool) == Some(true) {
            let i = ancestors()
                .find_map(|a| numbered.get(&a))
                .ok_or_else(|| error("missing numbered parent"))?;
            labels = text.passages[*i].labels.clone();
        }
        let mut language = None;
        if let Some(tag) = field(rule, "language_in") {
            let i = ancestors()
                .find(|&i| nodes[i].name == tag)
                .ok_or_else(|| error("missing language element"))?;
            let lang = Stated::attribute(data, &nodes[i], "xml:lang")
                .ok_or_else(|| crate::unreadable("missing language", nodes[i].start))?;
            labels.push(lang.value.clone());
            language = Some(lang);
        }
        if let Some(i) = e.parent.and_then(|i| numbered.get(&i))
            && labels.is_empty()
        {
            let outer = &mut text.passages[*i];
            if !label.starts_with(&format!("{}.", outer.labels.last().unwrap())) {
                outer.extent = Extent::HoldsOthers
            }
        }
        labels.push(label);
        numbered.insert(at, text.passages.len());
        text.passages.push(Passage {
            labels,
            at: Place::of(e),
            basis: Basis::Marked,
            extent: Extent::Whole,
            language,
            reasons: vec![],
        });
    }
    if text.passages.is_empty() {
        return Err(crate::unreadable("no described passage", nodes[0].start));
    }
    record.text = Some(text);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_unnumbered_heading_supplies_a_label() {
        let config = Value::parse(br#"{"metadata":"facts/meta","embedded":["paper/meta"],"id":"key","kind":"type","kinds":["notice"],"scheme":"category","language":"lang","published_on":"day","text":["paper/body"],"other":["head","name","title","nr"],"passage":[{"path":"paper/body/section","number":"head/nr","unnumbered":{"heading":"Sole section","label":"sole"}}]}"#).unwrap();
        check(&config).unwrap();
        for (head, label) in [
            ("<name>Sole </name><title>section</title>", Some("sole")),
            ("<name>Sole </name><title>section amended</title>", None),
            (
                "<name>Sole </name><title>section</title><nr>4</nr>",
                Some("4"),
            ),
            ("<name>Sole </name><title>section</title><nr/>", None),
            (
                "<name>Sole </name><title>section</title><nr>4</nr><nr>5</nr>",
                None,
            ),
        ] {
            let xml = format!(
                r#"<paper><meta name="key" content="X"/><body><section><head>{head}</head></section></body></paper>"#
            );
            let read = read(&config, xml.as_bytes()).unwrap();
            if let Some(label) = label {
                assert_eq!(
                    read.unwrap()[0].text.as_ref().unwrap().passages[0].labels,
                    [label]
                );
            } else {
                assert!(read.is_err(), "{head}");
            }
        }
    }

    #[test]
    fn a_missing_language_can_be_left_to_the_version_but_is_never_publisher_evidence() {
        let mut config = Value::parse(br#"{"metadata":"facts/meta","id":"key","kind":"type","scheme":"category","kinds":["notice"],"language":"lang","published_on":"day"}"#).unwrap();
        let xml = r#"<facts><meta name="key" content="X"/><meta name="type" scheme="category" content="notice"/><meta name="day" content="2026-01-01"/></facts>"#;
        assert!(read(&config, xml.as_bytes()).is_err());
        config.set("allow_missing_language", true.into());
        let records = read(&config, xml.as_bytes()).unwrap().unwrap();
        assert!(records[0].language.is_none());
        assert_eq!(records[0].unread[0].what, "missing metadata language: lang");
        let stated = xml.replace("</facts>", r#"<meta name="lang" content="fr"/></facts>"#);
        let records = read(&config, stated.as_bytes()).unwrap().unwrap();
        assert_eq!(records[0].language.as_ref().unwrap().value, "fr");
        assert!(records[0].unread.is_empty());
        assert!(read(&config, xml.replace("day", "other").as_bytes()).is_err());
    }

    #[test]
    fn a_quoted_section_is_not_a_second_section_but_an_unknown_container_stops_the_text() {
        let config=Value::parse(br#"{"metadata":"facts/meta","embedded":["paper/meta"],"id":"key","kind":"type","kinds":["notice"],"scheme":"category","language":"lang","published_on":"day","text":["paper/body"],"other":["number"],"quoted":["paper/body/section/quote"],"passage":[{"path":"paper/body/section","number":"number"}]}"#).unwrap();
        check(&config).unwrap();
        let mut conflicting = config.clone();
        conflicting.set("annex", Value::Array(vec!["paper/notes/annex".into()]));
        conflicting.set("ignore", Value::Array(vec!["paper/notes".into()]));
        assert!(check(&conflicting).is_err());
        let xml = r#"<!DOCTYPE paper PUBLIC "Example" "local.dtd"[]><paper><meta name="key" content="X"/><body><section><number>4</number><quote><section><number>9</number></section></quote></section></body></paper>"#;
        let records = read(&config, xml.as_bytes()).unwrap().unwrap();
        let passages = &records[0].text.as_ref().unwrap().passages;
        assert_eq!(passages.len(), 1);
        assert_eq!(passages[0].labels, ["4"]);
        for extra in [
            "<supplement><body/></supplement>",
            "<annex/>",
            "<number>5</number>",
        ] {
            let changed = xml.replace("</paper>", &format!("{extra}</paper>"));
            let error = read(&config, changed.as_bytes()).unwrap().unwrap_err();
            assert_eq!(error.at, xml.find("</paper>").unwrap());
        }
        assert_eq!(
            passages[0].at,
            Place::Bytes {
                start: xml.find("<section>").unwrap(),
                end: xml.find("</body>").unwrap()
            }
        );
        assert!(
            read(&config, xml.replace("quote", "chapter").as_bytes())
                .unwrap()
                .is_err()
        );
        assert!(read(&config, xml.replace("[]>", "[<!ENTITY x '9'>]>").as_bytes()).is_err());
        assert!(read(&config,br#"<facts><meta name="key" content="X"/><meta name="type" scheme="category" content="private"/><meta name="lang" content="en"/><meta name="day" content="2026-01-01"/></facts>"#).is_err());
    }
}

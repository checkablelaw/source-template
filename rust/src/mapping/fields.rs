//! Optional XML evidence. Positions are indexes into the parsed edition, not article numbers.
use super::{Element, Section, Status, Unit, Unreadable, unreadable};
use crate::json::{Value, object};
use std::collections::HashMap;

#[derive(Debug, Default)]
pub(super) struct Fields {
    since: Option<String>,
    heading: Option<[String; 4]>,
    links: Option<Links>,
    changes: Option<Changes>,
}

#[derive(Debug)]
struct Links {
    elements: Vec<String>,
    attribute: String,
    prefix: String,
    works: Vec<String>,
    except: Vec<String>,
}

#[derive(Debug)]
struct Changes {
    metadata: String,
    element: String,
    back_to: String,
    date: String,
    value: String,
    scope: String,
    notice: String,
    editorial: String,
    paragraph: String,
    number: String,
}

#[derive(Default)]
pub(super) struct Evidence {
    headings: HashMap<usize, Value>,
    links: HashMap<usize, Vec<Value>>,
    changes: HashMap<usize, Vec<Value>>,
}

fn refuse(e: &Element) -> Unreadable {
    unreadable("unsupported_structure", e.start)
}

impl Fields {
    pub(super) fn new(own: &Section, coverage: bool) -> Result<Self, String> {
        let mut fields = Self::default();
        if !coverage
            && crate::more::OF_A_UNIT
                .iter()
                .any(|key| own.section(key).is_some())
        {
            return Err("XML evidence needs reader.second.check_coverage = true".into());
        }
        if let Some(s) = own.section("effective_from") {
            if s.need("paragraphs")? != "same_status_article" {
                return Err("effective_from.paragraphs must be same_status_article".into());
            }
            fields.since = Some(s.need_name("attribute")?);
        }
        if let Some(s) = own.section("headings") {
            fields.heading = Some([
                s.need_name("element")?,
                s.need_name("label")?,
                s.need_name("number")?,
                s.need_name("title")?,
            ]);
        }
        if let Some(s) = own.section("references") {
            let elements = s.names("elements")?;
            let prefix = s.need("prefix")?;
            let works = s.need_texts("works")?;
            if elements.is_empty()
                || prefix.is_empty()
                || works.iter().any(|w| w.contains('&') || !w.is_ascii())
            {
                return Err(
                    "references needs elements, a prefix and ASCII work patterns without '&'"
                        .into(),
                );
            }
            fields.links = Some(Links {
                elements,
                attribute: s.need_name("attribute")?,
                prefix: prefix.into(),
                works,
                except: s.names("except")?,
            });
        }
        if let Some(s) = own.section("retroactive_amendments") {
            if s.need("paragraphs")? != "include_article" {
                return Err("retroactive_amendments.paragraphs must be include_article".into());
            }
            fields.changes = Some(Changes {
                metadata: s.need_name("metadata")?,
                element: s.need_name("element")?,
                back_to: s.need_name("back_to")?,
                date: s.need_name("date")?,
                value: s.need_name("value")?,
                scope: s.need_name("scope")?,
                notice: s.need_name("notice")?,
                editorial: s.need_name("editorial")?,
                paragraph: s.need_name("paragraph")?,
                number: s.need_name("number")?,
            });
        }
        Ok(fields)
    }

    pub(super) fn day(
        &self,
        e: &Element,
        own: Option<Status>,
        status: Status,
        article: Option<&Unit>,
    ) -> Result<Value, Unreadable> {
        let Some(attr) = &self.since else {
            return Ok("unknown".into());
        };
        let stated = e.attribute(attr);
        if stated.is_some_and(|day| !crate::date::is_day(day)) {
            return Err(refuse(e));
        }
        if let Some(parent) = article {
            let inherited = parent
                .more
                .iter()
                .find(|(name, _)| name == "effective_from")
                .and_then(|(_, v)| v.text());
            if status == parent.status && status != Status::Unknown {
                if stated.is_some() && inherited != Some("unknown") && stated != inherited {
                    return Err(refuse(e));
                }
                return Ok(stated.or(inherited).unwrap_or("unknown").into());
            }
        }
        Ok(if own == Some(status) {
            stated.unwrap_or("unknown").into()
        } else {
            "unknown".into()
        })
    }

    pub(super) fn collect(
        &self,
        xml: &[Element],
        data: &[u8],
        mapping: &super::Mapping,
    ) -> Result<Evidence, Unreadable> {
        let mut out = Evidence::default();
        if self.heading.is_none() && self.links.is_none() && self.changes.is_none() {
            return Ok(out);
        }
        for (i, e) in xml.iter().enumerate() {
            let ancestors = || std::iter::successors(e.parent, |&j| xml[j].parent);
            if let Some([head, label, number, title]) = &self.heading {
                if e.name == head
                    && !ancestors().any(|j| mapping.skip.iter().any(|n| n == xml[j].name))
                {
                    let owner = e.parent.ok_or_else(|| refuse(e))?;
                    let field = |name| child_text(xml, data, e, name);
                    let heading = object([
                        ("kind", xml[owner].name.into()),
                        ("label", field(label)?),
                        ("number", field(number)?),
                        ("title", field(title)?),
                    ]);
                    if out.headings.insert(owner, heading).is_some() {
                        return Err(refuse(e));
                    }
                }
            }
            if let Some(r) = &self.links {
                if r.elements.iter().any(|n| n == e.name)
                    && !ancestors().any(|j| r.except.iter().any(|n| n == xml[j].name))
                {
                    if let Some(link) = r.read(e) {
                        for j in ancestors() {
                            if xml[j].name == mapping.article.element
                                || mapping
                                    .paragraph
                                    .as_ref()
                                    .is_some_and(|(p, _)| p.element == xml[j].name)
                            {
                                out.links.entry(j).or_default().push(link.clone());
                            }
                        }
                    }
                }
            }
            if let Some(c) = &self.changes {
                if e.name == c.metadata {
                    if let Some(parent) = e.parent {
                        if out.changes.insert(parent, Vec::new()).is_some() {
                            return Err(refuse(e));
                        }
                    }
                }
                if e.name == c.element {
                    let owner = ancestors()
                        .find(|&j| xml[j].name == c.metadata)
                        .and_then(|j| xml[j].parent)
                        .ok_or_else(|| refuse(e))?;
                    out.changes
                        .entry(owner)
                        .or_default()
                        .push(c.read(xml, data, i)?);
                }
            }
        }
        Ok(out)
    }
}

fn child_text(
    xml: &[Element],
    data: &[u8],
    parent: &Element,
    name: &str,
) -> Result<Value, Unreadable> {
    let mut children = parent
        .children
        .iter()
        .map(|&i| &xml[i])
        .filter(|e| e.name == name);
    let Some(child) = children.next() else {
        return Ok(Value::Null);
    };
    if let Some(other) = children.next() {
        return Err(refuse(other));
    }
    let mut mixed = String::new();
    let text = if child.children.is_empty() {
        &child.text
    } else {
        crate::xml::parse_with_text(&data[child.start..child.end], |_, s| mixed.push_str(s))
            .map_err(|_| refuse(child))?;
        &mixed
    };
    let words = text
        .split([' ', '\n', '\r', '\t'])
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Ok((!words.is_empty()).then_some(words).into())
}

impl Links {
    fn read(&self, e: &Element) -> Option<Value> {
        let target = e.attribute(&self.attribute)?;
        let work = target.strip_prefix(&self.prefix)?.split('&').next()?;
        let matches = self.works.iter().any(|pattern| {
            pattern.len() == work.len()
                && pattern.bytes().zip(work.bytes()).all(|(p, b)| {
                    if p == b'#' {
                        b.is_ascii_digit()
                    } else {
                        p == b
                    }
                })
        });
        matches.then(|| object([("work", work.into()), ("jci", target.into())]))
    }
}

impl Changes {
    fn read(&self, xml: &[Element], data: &[u8], i: usize) -> Result<Value, Unreadable> {
        let whole = &xml[i];
        let mut dates = Vec::new();
        let mut notices = Vec::new();
        let mut editorial = Vec::new();
        let mut paragraphs = Vec::new();
        for part in xml[i + 1..].iter().take_while(|p| p.start < whole.end) {
            let start = ("start", part.start.into());
            let end = ("end", part.end.into());
            if part.name == self.element {
                return Err(refuse(part));
            }
            if part.name == self.date {
                dates.push(object([
                    ("date", part.attribute(&self.value).into()),
                    ("scope", part.attribute(&self.scope).into()),
                    start,
                    end,
                ]));
            } else if part.name == self.notice {
                notices.push(object([start, end]));
            } else if part.name == self.editorial {
                editorial.push(object([start, end]));
            } else if part.name == self.paragraph {
                paragraphs.push(object([
                    ("number", child_text(xml, data, part, &self.number)?),
                    start,
                    end,
                ]));
            }
        }
        Ok(object([
            ("back_to", whole.attribute(&self.back_to).into()),
            ("dates", dates.into()),
            ("notices", notices.into()),
            ("editorial", editorial.into()),
            ("paragraphs", paragraphs.into()),
            ("start", whole.start.into()),
            ("end", whole.end.into()),
        ]))
    }
}

impl Evidence {
    pub(super) fn changes(&mut self, at: usize, article: Option<&Unit>) -> Value {
        let Some(mut changes) = self.changes.remove(&at) else {
            return "unknown".into();
        };
        if let Some(parent) = article {
            let Some(above) = parent
                .more
                .iter()
                .find(|(k, _)| k == "retroactive_amendments")
                .and_then(|(_, v)| v.array())
            else {
                return "unknown".into();
            };
            changes.extend_from_slice(above);
            changes.sort_by_key(|v| v.get("start").and_then(Value::offset));
        }
        changes.into()
    }

    pub(super) fn add_unit_fields(
        &mut self,
        at: usize,
        around: &[usize],
        more: &mut Vec<(String, Value)>,
    ) {
        let headings: Vec<_> = around
            .iter()
            .rev()
            .chain([&at])
            .filter_map(|i| self.headings.get(i).cloned())
            .collect();
        if !headings.is_empty() {
            more.push(("headings".into(), headings.into()));
        }
        if let Some(links) = self.links.remove(&at) {
            more.push(("references".into(), links.into()));
        }
    }

    pub(super) fn check_owners(&self, xml: &[Element]) -> Result<(), Unreadable> {
        if let Some((&i, _)) = self
            .changes
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .min_by_key(|(i, _)| *i)
        {
            return Err(refuse(&xml[i]));
        }
        Ok(())
    }
}

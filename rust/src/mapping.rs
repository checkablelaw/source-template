//! Reads simple XML formats from a description in `reader.conf`, without code per format.

use crate::conf::{Conf, Marks};
use crate::xml::{Element, parse};
use crate::{Listed, Reading, Status, Unit, Unreadable, sha512, unreadable};
use std::borrow::Cow;
use std::collections::HashSet;

/// An element and the elements it may stand directly in: `para in article`.
#[derive(Debug)]
struct Place {
    element: String,
    parents: Vec<String>,
}

/// `@number`, `kop/nr` or `item/@label`: the elements to go down, then an attribute or the text.
#[derive(Debug)]
struct Value {
    elements: Vec<String>,
    attribute: Option<String>,
}

#[derive(Debug)]
enum Other {
    Any,
    Only(Vec<Place>),
}

#[derive(Debug)]
pub struct Mapping {
    format: String,
    root: String,
    work: Option<Value>,
    edition: Option<Value>,
    article: Place,
    article_number: Vec<Value>,
    paragraph: Option<(Place, Vec<Value>)>,
    path: Option<String>,
    marks: Option<Marks>,
    skip: Vec<String>,
    other: Other,
}

#[derive(Debug)]
pub struct ListMapping {
    row: Place,
    work: Value,
    edition: Value,
    from: Value,
    until: Option<Value>,
    file: Option<Value>,
    address: Option<Value>,
    sha512: Option<Value>,
    /// Where a row says whether the publisher took the edition back, and its words for yes and no.
    withdrawn: Option<(Value, [Vec<String>; 2])>,
    other: Other,
}

impl Mapping {
    /// The lines about an edition, taken out of the configuration. `None` when there are none.
    pub fn new(conf: &mut Conf) -> Result<Option<Self>, String> {
        let Some(format) = conf.take("format") else {
            return Ok(None);
        };
        let paragraph = match (conf.take("paragraph"), conf.take("paragraph.number")) {
            (None, None) => None,
            (Some(at), Some(number)) => Some((place(&at)?, values(&number)?)),
            _ => return Err("'paragraph' and 'paragraph.number' go together".into()),
        };
        let path = conf.take("path").map(|line| {
            let name = line.strip_prefix('@').map(str::to_string);
            name.ok_or("'path' is an attribute, such as '@path'")
        });
        Ok(Some(Mapping {
            format,
            root: conf.need("root")?,
            work: conf.take("work").as_deref().map(value).transpose()?,
            edition: conf.take("edition").as_deref().map(value).transpose()?,
            article: place(&conf.need("article")?)?,
            article_number: values(&conf.need("article.number")?)?,
            paragraph,
            path: path.transpose()?,
            marks: conf.marks("status")?,
            skip: conf.words("skip"),
            other: other(conf.take("other"))?,
        }))
    }

    /// Why an article can have no status, and what to do about it.
    pub fn without_status(&self) -> String {
        match &self.marks {
            None => "reader.conf doesn't describe the publisher's marks: give their attribute and words in 'status' and 'second.status'".into(),
            Some(marks) => format!(
                "the file has no '@{}' on the article itself: correct 'status' and 'second.status' if that name is wrong, and never fill in a mark the publisher left out",
                marks.attribute
            ),
        }
    }

    /// Every article and paragraph, or why the file can't be read in full.
    pub fn read(&self, data: &[u8]) -> Result<Reading, Unreadable> {
        if !data.starts_with(b"<") {
            let reason = Cow::Owned(format!("not_{}", self.format));
            return Err(Unreadable { reason, at: 0 });
        }
        let elements = parse(data)?;
        let root = &elements[0];
        let refuse = |element: &Element| unreadable("unsupported_structure", element.start);
        if root.name != self.root {
            return Err(refuse(root));
        }
        let name = |stated: &Option<Value>| match stated {
            None => Ok(None),
            Some(value) => find(&elements, 0, value)?
                .filter(|name| !name.is_empty())
                .map(Some)
                .ok_or(unreadable("unnamed_edition", root.start)),
        };
        let (work, edition) = (name(&self.work)?, name(&self.edition)?);

        let mut units: Vec<Unit> = Vec::new();
        let mut unit_of: Vec<Option<usize>> = vec![None; elements.len()];
        let mut skipped = vec![false; elements.len()];
        let mut paths = HashSet::new();
        for (at, element) in elements.iter().enumerate().skip(1) {
            let parent = element.parent.unwrap_or_default();
            skipped[at] = skipped[parent] || self.skip.iter().any(|name| name == element.name);
            if skipped[at] {
                continue;
            }
            let inside = elements[parent].name;
            let paragraph = self.paragraph.as_ref();
            let paragraph = paragraph.filter(|(place, _)| place.element == element.name);
            let numbers = match paragraph {
                Some((place, numbers)) if place.allows(inside) => numbers,
                None if self.article.element == element.name && self.article.allows(inside) => {
                    &self.article_number
                }
                None if self.article.element != element.name => {
                    let numbers = self.paragraph.iter().flat_map(|(_, numbers)| numbers);
                    let mut numbers = numbers.chain(&self.article_number);
                    // An element that only holds a number is known from the line that names it.
                    let known = numbers.any(|value| value.passes(&elements, at));
                    if !known && !self.other.allows(element.name, inside) {
                        return Err(refuse(element));
                    }
                    continue;
                }
                _ => return Err(refuse(element)),
            };
            let number = first(&elements, at, numbers)?.ok_or(refuse(element))?;
            if element.self_closing {
                return Err(refuse(element));
            }
            let around = std::iter::successors(Some(parent), |&up| elements[up].parent);
            let around: Vec<usize> = around.collect();
            let article = around.iter().find_map(|&up| unit_of[up]);
            let article = match (paragraph, article) {
                (None, None) => None,
                (Some(_), Some(article)) if units[article].paragraph.is_none() => Some(article),
                _ => return Err(refuse(element)),
            };
            let (path, parents) = match &self.path {
                Some(attribute) => {
                    let own = element.attribute(attribute).filter(|path| !path.is_empty());
                    let parents = around.iter().rev().filter_map(|&up| {
                        let path = elements[up].attribute(attribute)?;
                        path.rsplit('/').next().map(str::to_string)
                    });
                    (own.ok_or(refuse(element))?.to_string(), parents.collect())
                }
                None => {
                    let parents: Vec<String> =
                        article.iter().map(|&a| units[a].path[1..].into()).collect();
                    let above: String = parents.iter().map(|parent| format!("/{parent}")).collect();
                    let (initial, rest) = element.name.split_at(1);
                    let initial = initial.to_ascii_uppercase();
                    let rest = rest.to_ascii_lowercase();
                    (format!("{above}/{initial}{rest}{number}"), parents)
                }
            };
            if !paths.insert(path.clone()) {
                return Err(refuse(element));
            }
            let own = self.mark(element)?;
            let mut marked = vec![own];
            for &up in &around {
                marked.push(self.mark(&elements[up])?);
            }
            let status = if marked.contains(&Some(Status::Repealed)) {
                Status::Repealed
            } else if marked.contains(&Some(Status::NotYetInForce)) {
                Status::NotYetInForce
            } else if let Some(article) = article {
                units[article].status
            } else {
                own.unwrap_or(Status::Unknown)
            };
            unit_of[at] = Some(units.len());
            let (article, paragraph) = match article {
                Some(article) => (units[article].article.clone(), Some(number)),
                None => (number, None),
            };
            units.push(Unit {
                article,
                paragraph,
                path,
                parents,
                start: element.start,
                end: element.end,
                status,
                more: Vec::new(),
            });
        }
        match units.is_empty() {
            true => Err(unreadable("no_articles", 0)),
            false => Ok(Reading {
                work,
                edition,
                units,
                texts: None,
            }),
        }
    }

    /// What the publisher marks this one element as, `None` without a mark.
    fn mark(&self, element: &Element) -> Result<Option<Status>, Unreadable> {
        let marks = self.marks.as_ref();
        let stated = marks.and_then(|marks| Some((marks, element.attribute(&marks.attribute)?)));
        let Some((marks, value)) = stated else {
            return Ok(None);
        };
        let status = marks.status(value.as_bytes());
        let status = status.ok_or(unreadable("unsupported_status", element.start))?;
        Ok(Some(status))
    }
}

impl ListMapping {
    /// The lines about the publisher's list. `None` when there are none.
    pub fn new(conf: &mut Conf) -> Result<Option<Self>, String> {
        let Some(row) = conf.take("list.row") else {
            return Ok(None);
        };
        Ok(Some(ListMapping {
            row: place(&row)?,
            work: value(&conf.need("list.work")?)?,
            edition: value(&conf.need("list.edition")?)?,
            from: value(&conf.need("list.from")?)?,
            until: conf.take("list.until").as_deref().map(value).transpose()?,
            file: conf.take("list.file").as_deref().map(value).transpose()?,
            address: conf
                .take("list.address")
                .as_deref()
                .map(value)
                .transpose()?,
            sha512: conf.take("list.sha512").as_deref().map(value).transpose()?,
            withdrawn: match conf.take("list.withdrawn") {
                None => None,
                Some(at) => {
                    let mut words = |key| -> Result<Vec<String>, String> {
                        let line = conf.need(key)?;
                        Ok(line.split('|').map(|word| word.trim().into()).collect())
                    };
                    let words = [words("list.withdrawn.yes")?, words("list.withdrawn.no")?];
                    let mut known = HashSet::new();
                    if !words
                        .iter()
                        .flatten()
                        .all(|word| !word.is_empty() && known.insert(word))
                    {
                        return Err(
                            "'list.withdrawn' has an empty word, or one that's given twice".into(),
                        );
                    }
                    Some((value(&at)?, words))
                }
            },
            other: other(conf.take("list.other"))?,
        }))
    }

    /// Every row of the publisher's list, or why it can't be read in full.
    pub fn read(&self, data: &[u8]) -> Result<Vec<Listed>, Unreadable> {
        let elements = parse(data)?;
        let refuse = |element: &Element| unreadable("unsupported_structure", element.start);
        let stated = |at: usize, value: &Option<Value>| match value {
            None => Ok(None),
            Some(value) => find(&elements, at, value),
        };
        let needed = |at: usize, value: &Value| {
            let found = find(&elements, at, value)?.filter(|found| !found.is_empty());
            found.ok_or(refuse(&elements[at]))
        };
        if !self.row.allows(elements[0].name) {
            return Err(refuse(&elements[0]));
        }
        let work = needed(0, &self.work)?;
        let mut rows = Vec::new();
        for (at, element) in elements.iter().enumerate().skip(1) {
            let inside = elements[element.parent.unwrap_or_default()].name;
            if element.name != self.row.element {
                if !self.other.allows(element.name, inside) {
                    return Err(refuse(element));
                }
                continue;
            }
            if element.parent != Some(0) {
                return Err(refuse(element));
            }
            let digest = stated(at, &self.sha512)?;
            let withdrawn = match &self.withdrawn {
                None => None,
                Some((place, [yes, no])) => match find(&elements, at, place)? {
                    None => None,
                    Some(word) if yes.contains(&word) => Some(true),
                    Some(word) if no.contains(&word) => Some(false),
                    Some(_) => return Err(unreadable("unsupported_status", element.start)),
                },
            };
            rows.push(Listed {
                work: work.clone(),
                edition: needed(at, &self.edition)?,
                from: needed(at, &self.from)?,
                until: stated(at, &self.until)?,
                file: stated(at, &self.file)?,
                address: stated(at, &self.address)?,
                sha512: digest
                    .map(|digest| sha512(&digest, element.start))
                    .transpose()?,
                withdrawn,
            });
        }
        Ok(rows)
    }
}

impl Place {
    fn allows(&self, parent: &str) -> bool {
        self.parents.iter().any(|name| name == parent)
    }
}

impl Other {
    fn allows(&self, element: &str, parent: &str) -> bool {
        match self {
            Other::Any => true,
            Other::Only(places) => places
                .iter()
                .any(|place| place.element == element && place.allows(parent)),
        }
    }
}

impl Value {
    /// Whether element `at` is on the way down to this value, counted from the unit around it.
    fn passes(&self, elements: &[Element], at: usize) -> bool {
        (1..=self.elements.len()).any(|depth| {
            let mut up = Some(at);
            self.elements[..depth].iter().rev().all(|name| {
                let element = up.map(|at| &elements[at]);
                up = element.and_then(|element| element.parent);
                element.is_some_and(|element| element.name == name)
            })
        })
    }
}

/// The value below element `at`, `None` when it isn't there. Refused when there are two, or when
/// an element whose text is asked for holds other elements.
fn find(elements: &[Element], at: usize, value: &Value) -> Result<Option<String>, Unreadable> {
    let mut at = at;
    for name in &value.elements {
        let children = elements[at].children.iter();
        let mut same = children.filter(|&&child| elements[child].name == name);
        match (same.next(), same.next()) {
            (None, _) => return Ok(None),
            (Some(&only), None) => at = only,
            (_, Some(&second)) => {
                let start = elements[second].start;
                return Err(unreadable("unsupported_structure", start));
            }
        }
    }
    let element = &elements[at];
    match &value.attribute {
        Some(name) => Ok(element.attribute(name).map(str::to_string)),
        None if element.children.is_empty() => Ok(Some(element.text.trim().to_string())),
        None => Err(unreadable("unsupported_structure", element.start)),
    }
}

/// The first of these values that holds more than spaces.
fn first(elements: &[Element], at: usize, values: &[Value]) -> Result<Option<String>, Unreadable> {
    for value in values {
        let found = find(elements, at, value)?.map(|found| found.trim().to_string());
        if found.as_ref().is_some_and(|found| !found.is_empty()) {
            return Ok(found);
        }
    }
    Ok(None)
}

fn place(line: &str) -> Result<Place, String> {
    match &line
        .split_whitespace()
        .map(str::to_string)
        .collect::<Vec<_>>()[..]
    {
        [element, within, parents @ ..] if within == "in" && !parents.is_empty() => Ok(Place {
            element: element.clone(),
            parents: parents.to_vec(),
        }),
        _ => Err(format!("'{line}' isn't written as 'para in article'")),
    }
}

fn value(line: &str) -> Result<Value, String> {
    let mut elements: Vec<String> = line.split('/').map(str::to_string).collect();
    let attribute = elements
        .pop_if(|last| last.starts_with('@'))
        .map(|name| name[1..].to_string());
    let whole = elements
        .iter()
        .chain(&attribute)
        .all(|name| !name.is_empty() && !name.contains(|c: char| c.is_whitespace() || c == '@'));
    match whole {
        true => Ok(Value {
            elements,
            attribute,
        }),
        false => Err(format!(
            "'{line}' isn't written as '@number' or 'head/number'"
        )),
    }
}

fn values(line: &str) -> Result<Vec<Value>, String> {
    line.split('|').map(|one| value(one.trim())).collect()
}

fn other(line: Option<String>) -> Result<Other, String> {
    match line.as_deref() {
        None => Ok(Other::Only(Vec::new())),
        Some("any") => Ok(Other::Any),
        Some(line) => {
            let places: Result<_, _> = line.split(',').map(|one| place(one.trim())).collect();
            Ok(Other::Only(places?))
        }
    }
}

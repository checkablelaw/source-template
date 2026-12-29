//! Reads simple XML formats from a description in `Source.toml`, without code per format.

use crate::conf::{ArticleSpan, Marks, Section, is_name};
use crate::xml::{Element, parse};
use crate::{Listed, OtherText, Reading, Status, Unit, Unreadable, sha512, unreadable};
use std::borrow::Cow;
use std::collections::HashSet;

mod fields;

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
    check_coverage: bool,
    fields: fields::Fields,
    root: String,
    work: Option<Value>,
    edition: Option<Value>,
    article: Place,
    span: Option<ArticleSpan>,
    article_number: Vec<Value>,
    paragraph: Option<(Place, Vec<Value>)>,
    texts: Vec<Place>,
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
    size: Option<Value>,
    zip_members: Option<Value>,
    /// Where a row says whether the publisher took the edition back, and its words for yes and no.
    withdrawn: Option<(Value, [Vec<String>; 2])>,
    other: Other,
}

impl Mapping {
    /// `[reader.edition]`.
    pub fn new(
        own: &Section,
        check_coverage: bool,
        span: Option<ArticleSpan>,
    ) -> Result<Self, String> {
        let article = own.need_section("article")?;
        let paragraph = own.section("paragraph");
        let paragraph = paragraph.map(|at| Ok::<_, String>((place(&at)?, values(&at)?)));
        let path = own.text("path").map(|path| {
            let name = path.strip_prefix('@').filter(|name| is_name(name));
            name.map(str::to_string).ok_or(format!(
                "'{}.path' is an attribute, such as \"@path\"",
                own.name
            ))
        });
        let texts = own
            .sections("texts")
            .iter()
            .map(place)
            .collect::<Result<Vec<_>, _>>()?;
        if !texts.is_empty() && (!check_coverage || path.is_none()) {
            return Err(
                "reader.edition.texts needs path and reader.second.check_coverage = true".into(),
            );
        }
        Ok(Mapping {
            format: own.need("format")?.into(),
            check_coverage,
            fields: fields::Fields::new(own, check_coverage)?,
            root: own.need_name("root")?,
            work: optional(own, "work")?,
            edition: optional(own, "edition")?,
            article: place(&article)?,
            span,
            article_number: values(&article)?,
            paragraph: paragraph.transpose()?,
            texts,
            path: path.transpose()?,
            marks: own.marks()?,
            skip: own.names("skip")?,
            other: other(own)?,
        })
    }

    /// Why an article can have no status, and what to do about it.
    pub fn without_status(&self) -> String {
        match &self.marks {
            None => "[reader] doesn't describe the publisher's marks: give their attribute and words in 'status' of [reader.edition] and [reader.second]".into(),
            Some(marks) => format!(
                "the file has no '@{}' on the article itself: correct 'status' in [reader.edition] and [reader.second] if that name is wrong, and never fill in a mark the publisher left out",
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
        let mut texts = Vec::new();
        let mut unit_of: Vec<Option<usize>> = vec![None; elements.len()];
        let mut evidence = self.fields.collect(&elements, data, self)?;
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
            let text = self
                .texts
                .iter()
                .any(|p| p.element == element.name && p.allows(inside));
            let numbers = match paragraph {
                Some((place, numbers)) if place.allows(inside) => Some(numbers),
                None if self.article.element == element.name && self.article.allows(inside) => {
                    Some(&self.article_number)
                }
                None if text && self.article.element != element.name => None,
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
            let number = numbers
                .map(|values| first(&elements, at, values)?.ok_or(refuse(element)))
                .transpose()?;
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
                    let number = number.as_ref().ok_or(refuse(element))?;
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
            let mut more = Vec::new();
            if self.check_coverage {
                let parent = article.map(|i| &units[i]);
                let day = self.fields.day(element, own, status, parent)?;
                more.push(("effective_from".into(), day));
                let changes = evidence.changes(at, parent);
                more.push(("retroactive_amendments".into(), changes));
                if number.is_some() {
                    evidence.add_unit_fields(at, &around, &mut more);
                }
            }
            let Some(number) = number else {
                texts.push(OtherText {
                    kind: Some(element.name.into()),
                    path,
                    start: element.start,
                    end: element.end,
                    status,
                    more,
                });
                continue;
            };
            unit_of[at] = Some(units.len());
            let (article, paragraph) = match article {
                Some(article) => (units[article].article.clone(), Some(number)),
                None => (number, None),
            };
            let (start, end) = if let (None, Some(span)) = (&paragraph, &self.span) {
                let (mut cursor, close) = element.inside(data).ok_or(refuse(element))?;
                let children = &element.children;
                if children.len() != span.content.len() + 1 {
                    return Err(refuse(element));
                }
                // Elements follow opening-tag order, including all nested markup.
                if let Some(nested) = elements[children[0]..children[span.content.len()]]
                    .iter()
                    .find(|child| child.name == span.metadata)
                {
                    return Err(refuse(nested));
                }
                for (&index, name) in children
                    .iter()
                    .zip(span.content.iter().chain([&span.metadata]))
                {
                    let child = &elements[index];
                    if child.name != name || !data[cursor..child.start].trim_ascii().is_empty() {
                        return Err(refuse(child));
                    }
                    cursor = child.end;
                }
                if !data[cursor..close].trim_ascii().is_empty() {
                    return Err(refuse(element));
                }
                (
                    elements[children[0]].start,
                    elements[children[children.len() - 2]].end,
                )
            } else {
                (element.start, element.end)
            };
            units.push(Unit {
                article,
                paragraph,
                path,
                parents,
                start,
                end,
                status,
                more,
            });
        }
        evidence.check_owners(&elements)?;
        match units.is_empty() {
            true => Err(unreadable("no_articles", 0)),
            false => Ok(Reading {
                work,
                edition,
                units,
                texts: (!self.texts.is_empty()).then_some(texts),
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

pub(crate) struct FileProof {
    pub size: Option<String>,
    pub members: Option<Vec<String>>,
}

impl ListMapping {
    /// `[reader.list]`.
    pub fn new(own: &Section) -> Result<Self, String> {
        let withdrawn = own.section("withdrawn").map(|at| {
            let words = [at.need_texts("yes")?, at.need_texts("no")?];
            let mut known = HashSet::new();
            match words.iter().flatten().all(|word| known.insert(word)) {
                true => Ok((value(at.need("at")?, &at.name, "at")?, words)),
                false => Err(format!("[{}] gives one of its words twice", at.name)),
            }
        });
        let need = |key| value(own.need(key)?, &own.name, key);
        let zip_members = optional(own, "zip_members")?;
        if let Some(path) = &zip_members {
            if path.elements.is_empty()
                || path.attribute.is_none()
                || own.text("size").is_none()
                || own.text("sha512").is_none()
            {
                return Err(
                    "reader.list.zip_members needs a repeated element's attribute, size and sha512"
                        .into(),
                );
            }
        }
        Ok(ListMapping {
            row: place(&own.need_section("row")?)?,
            work: need("work")?,
            edition: need("edition")?,
            from: need("from")?,
            until: optional(own, "until")?,
            file: optional(own, "file")?,
            address: optional(own, "address")?,
            sha512: optional(own, "sha512")?,
            size: optional(own, "size")?,
            zip_members,
            withdrawn: withdrawn.transpose()?,
            other: other(own)?,
        })
    }

    /// Every row of the publisher's list, or why it can't be read in full.
    pub fn read(&self, data: &[u8]) -> Result<Vec<Listed>, Unreadable> {
        self.read_with_proofs(data, &mut Vec::new())
    }

    pub(crate) fn checks_size(&self) -> bool {
        self.size.is_some()
    }

    pub(crate) fn read_with_proofs(
        &self,
        data: &[u8],
        proofs: &mut Vec<FileProof>,
    ) -> Result<Vec<Listed>, Unreadable> {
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
            if let Some(size) = &self.size {
                let members = self
                    .zip_members
                    .as_ref()
                    .map(|path| {
                        let mut matches = vec![at];
                        for name in &path.elements {
                            matches = matches
                                .into_iter()
                                .flat_map(|parent| elements[parent].children.iter().copied())
                                .filter(|&child| elements[child].name == name)
                                .collect();
                        }
                        matches
                            .into_iter()
                            .map(|i| {
                                let child = &elements[i];
                                child
                                    .attribute(path.attribute.as_ref().unwrap())
                                    .map(str::to_owned)
                                    .ok_or_else(|| refuse(child))
                            })
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .transpose()?;
                proofs.push(FileProof {
                    size: find(&elements, at, size)?,
                    members,
                });
            }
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

/// `{ element = "para", in = ["article"] }`.
fn place(own: &Section) -> Result<Place, String> {
    let parents = own.names("in")?;
    match parents.is_empty() {
        true => Err(format!("[{}] lacks 'in'", own.name)),
        false => Ok(Place {
            element: own.need_name("element")?,
            parents,
        }),
    }
}

fn value(line: &str, section: &str, key: &str) -> Result<Value, String> {
    let mut elements: Vec<String> = line.split('/').map(str::to_string).collect();
    let attribute = elements
        .pop_if(|last| last.starts_with('@'))
        .map(|name| name[1..].to_string());
    match elements.iter().chain(&attribute).all(|name| is_name(name)) {
        true => Ok(Value {
            elements,
            attribute,
        }),
        false => Err(format!(
            "'{section}.{key}': '{line}' isn't written as \"@number\" or \"head/number\""
        )),
    }
}

fn optional(own: &Section, key: &str) -> Result<Option<Value>, String> {
    let stated = own.text(key).map(|line| value(line, &own.name, key));
    stated.transpose()
}

/// The places of a number, of which the first that isn't empty counts.
fn values(own: &Section) -> Result<Vec<Value>, String> {
    let places = own.need_texts("number")?;
    let places = places.iter().map(|line| value(line, &own.name, "number"));
    places.collect()
}

fn other(own: &Section) -> Result<Other, String> {
    match own.text("other") {
        Some("any") => Ok(Other::Any),
        Some(_) => Err(format!(
            "'{}.other' is \"any\" or a list of elements, each with the ones it stands in",
            own.name
        )),
        None => {
            let places = own.sections("other");
            let places: Result<_, _> = places.iter().map(place).collect();
            Ok(Other::Only(places?))
        }
    }
}

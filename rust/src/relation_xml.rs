//! Links that an XML file states about one work, read at the places `[reader.relation]` describes.
//! Whatever stands outside those places is named as unread, so no answer passes it over.
use crate::xml::{self, Element};
use crate::{Link, MadeBy, Place, Record, Resolved, Stated, Unread, Unreadable, Value, unreadable};

const BESIDE: &str = "words or attributes this description doesn't read";

/// The names below the root, outermost first. `*` is any name.
type Path = Vec<String>;

struct Reference {
    element: String,
    attribute: String,
    scheme: String,
    prefix: String,
}

struct Rule {
    path: Path,
    /// Which element on the path gives the kind, by its name.
    kind: usize,
    to: String,
    reference: Option<Reference>,
    fields: Option<(String, Vec<String>)>,
}

pub struct Description {
    root: String,
    id: String,
    from: Path,
    unread: Vec<(Path, String)>,
    links: Vec<Rule>,
}

fn need(table: &Value, key: &str) -> Result<String, String> {
    table
        .get(key)
        .and_then(Value::text)
        .filter(|text| !text.trim().is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("[reader.relation] needs {key}"))
}

fn tables<'a>(table: &'a Value, key: &str) -> Result<&'a [Value], String> {
    table
        .get(key)
        .and_then(Value::array)
        .filter(|items| !items.is_empty())
        .ok_or_else(|| format!("[reader.relation] needs {key}"))
}

fn path(written: &str) -> Result<Path, String> {
    let names: Path = written.split('/').map(str::to_string).collect();
    let usable = |name: &String| {
        name == "*"
            || !name.is_empty() && !name.contains(|c: char| c.is_whitespace() || "*{}@".contains(c))
    };
    if !names.iter().all(usable) {
        return Err(format!(
            "[reader.relation] has a path it can't follow: {written}"
        ));
    }
    Ok(names)
}

fn meets(pattern: &str, name: &str) -> bool {
    pattern == "*" || name == "*" || pattern == name
}

/// Whether both can lead to the same element, or one to an element inside the other's.
fn overlap(one: &[String], other: &[String]) -> bool {
    one.iter().zip(other).all(|(a, b)| meets(a, b))
}

fn leads_to(pattern: &[String], names: &[&str]) -> bool {
    pattern.len() == names.len() && pattern.iter().zip(names).all(|(p, n)| meets(p, n))
}

fn passes(pattern: &[String], names: &[&str]) -> bool {
    pattern.len() > names.len() && pattern.iter().zip(names).all(|(p, n)| meets(p, n))
}

fn rule(table: &Value) -> Result<Rule, String> {
    let written = need(table, "path")?;
    let marked = |name: &str| name.starts_with('{') && name.ends_with('}');
    let kinds: Vec<usize> = (0..)
        .zip(written.split('/'))
        .filter(|(_, name)| marked(name))
        .map(|(at, _)| at)
        .collect();
    let [kind] = kinds[..] else {
        return Err(format!(
            "[reader.relation] needs one {{kind}} in the path {written}"
        ));
    };
    let bare: Vec<&str> = written
        .split('/')
        .map(|name| {
            if marked(name) {
                &name[1..name.len() - 1]
            } else {
                name
            }
        })
        .collect();
    let reference = table.get("reference").map(|own| {
        let [element, attribute, scheme, prefix] =
            ["element", "attribute", "scheme", "prefix"].map(|key| need(own, key));
        let (scheme, prefix) = (scheme?, prefix?);
        if !prefix.starts_with(&scheme) {
            return Err("[reader.relation] needs a prefix that starts with its scheme".to_string());
        }
        Ok(Reference {
            element: element?,
            attribute: attribute?,
            scheme,
            prefix,
        })
    });
    let fields = table.get("fields").map(|own| {
        let rest = tables(own, "rest")?;
        let rest = rest.iter().filter_map(Value::text).map(str::to_string);
        Ok::<_, String>((need(own, "first")?, rest.collect()))
    });
    Ok(Rule {
        path: path(&bare.join("/"))?,
        kind,
        to: need(table, "to")?,
        reference: reference.transpose()?,
        fields: fields.transpose()?,
    })
}

impl Description {
    pub fn new(config: &Value) -> Result<Self, String> {
        let unread = tables(config, "unread")?.iter();
        let unread = unread.map(|own| Ok((path(&need(own, "path")?)?, need(own, "what")?)));
        let own = Description {
            root: need(config, "root")?,
            id: need(config, "id")?,
            from: path(&need(config, "from")?)?,
            unread: unread.collect::<Result<_, String>>()?,
            links: tables(config, "link")?
                .iter()
                .map(rule)
                .collect::<Result<_, _>>()?,
        };
        for (at, rule) in own.links.iter().enumerate() {
            let place = rule.path.join("/");
            let others = own.links[..at].iter().map(|other| &other.path);
            if others
                .chain([&own.from])
                .any(|other| overlap(other, &rule.path))
            {
                return Err(format!(
                    "[reader.relation] describes the same place twice: {place}"
                ));
            }
            // A link never holds everything its element says, such as the days it's valid.
            let names: Vec<&str> = rule.path.iter().map(String::as_str).collect();
            let named = |(above, _): &(Path, String)| {
                above.len() < names.len()
                    && above.iter().zip(&names).all(|(a, n)| a == "*" || a == n)
            };
            if !own.unread.iter().any(named) {
                return Err(format!(
                    "[reader.relation] needs an unread path above {place}, which says what a link leaves out"
                ));
            }
        }
        Ok(own)
    }

    pub fn read(&self, data: &[u8]) -> Result<Vec<Record>, Unreadable> {
        let elements = xml::parse(data)?;
        let root = &elements[0];
        if root.name != self.root {
            return Err(unreadable("unsupported_root", root.start));
        }
        let mut numbers = Vec::new();
        self.find(&elements, root, &mut Vec::new(), &mut numbers);
        let ([number], Some(id)) = (&numbers[..], Stated::attribute(data, root, &self.id)) else {
            return Err(unreadable("not_one_identifier", root.start));
        };
        let from = Stated::text(data, number)
            .filter(|own| own.value == id.value)
            .ok_or(unreadable("conflicting_identifiers", number.start))?;
        let mut walk = Walk {
            own: self,
            data,
            elements: &elements,
            number,
            from,
            record: Record {
                id: Some(id),
                ..Record::default()
            },
        };
        walk.beside(root, &[&self.id]);
        walk.children(root, &mut Vec::new(), false)?;
        Ok(vec![walk.record])
    }

    fn find<'a>(
        &self,
        elements: &'a [Element<'a>],
        above: &'a Element<'a>,
        chain: &mut Vec<&'a str>,
        found: &mut Vec<&'a Element<'a>>,
    ) {
        for element in above.children.iter().map(|&at| &elements[at]) {
            chain.push(element.name);
            if leads_to(&self.from, chain) {
                found.push(element);
            } else if passes(&self.from, chain) {
                self.find(elements, element, chain, found);
            }
            chain.pop();
        }
    }
}

struct Walk<'a> {
    own: &'a Description,
    data: &'a [u8],
    elements: &'a [Element<'a>],
    number: &'a Element<'a>,
    from: Stated,
    record: Record,
}

impl<'a> Walk<'a> {
    fn unread(&mut self, what: String, element: &Element) {
        self.record.unread.push(Unread {
            what,
            at: Some(Place::of(element)),
        });
    }

    fn beside(&mut self, element: &Element, known: &[&str]) {
        let known = |(name, _): &(&str, String)| {
            let prefix = name.strip_prefix("xmlns:");
            known.contains(name)
                || *name == "xmlns"
                || prefix.is_some_and(|prefix| !prefix.is_empty())
        };
        if !element.text.trim().is_empty() || !element.attributes.iter().all(known) {
            self.unread(format!("{BESIDE}: {}", element.name), element);
        }
    }

    /// `named` says that an unread part around these elements already stands for what they hold.
    fn children(
        &mut self,
        above: &Element,
        chain: &mut Vec<&'a Element<'a>>,
        named: bool,
    ) -> Result<(), Unreadable> {
        let (own, elements) = (self.own, self.elements);
        for element in above.children.iter().map(|&at| &elements[at]) {
            chain.push(element);
            let names: Vec<&str> = chain.iter().map(|e| e.name).collect();
            if leads_to(&own.from, &names) {
                if !named && !element.attributes.is_empty() {
                    self.unread(format!("{BESIDE}: {}", element.name), element);
                }
            } else if let Some(rule) = own.links.iter().find(|r| leads_to(&r.path, &names)) {
                self.link(rule, chain)?;
            } else {
                let label = own.unread.iter().find(|(path, _)| leads_to(path, &names));
                let links = own.links.iter().map(|rule| &rule.path);
                let goes_on = links.chain([&own.from]).any(|path| passes(path, &names));
                if let Some((_, what)) = label {
                    self.unread(what.clone(), element);
                } else if !named && goes_on {
                    self.beside(element, &[]);
                } else if !named {
                    let what = "a part this description doesn't read";
                    self.unread(format!("{what}: {}", element.name), element);
                }
                if goes_on {
                    self.children(element, chain, named || label.is_some())?;
                }
            }
            chain.pop();
        }
        Ok(())
    }

    fn link(&mut self, rule: &Rule, chain: &[&'a Element<'a>]) -> Result<(), Unreadable> {
        let (data, elements) = (self.data, self.elements);
        let (item, group) = (chain[chain.len() - 1], chain[rule.kind]);
        let inside = |name: &str| -> Vec<&Element> {
            let children = item.children.iter().map(|&at| &elements[at]);
            children.filter(|child| child.name == name).collect()
        };
        let start = group.start + 1;
        let kind = Stated::bytes(data, start, start + group.name.len())
            .ok_or(unreadable("unsupported_structure", group.start))?;
        let mut targets = Vec::new();
        if let Some(to) = Stated::attribute(data, item, &rule.to) {
            if let Some(own) = &rule.reference {
                for element in inside(&own.element) {
                    let Some(full) = Stated::attribute(data, element, &own.attribute)
                        .filter(|full| full.value.starts_with(&own.scheme))
                    else {
                        continue;
                    };
                    let work = full.value.strip_prefix(&own.prefix);
                    if work.and_then(|rest| rest.split('&').next()) != Some(&to.value) {
                        return Err(unreadable("conflicting_identifiers", element.start));
                    }
                    targets.push((full, None));
                }
            }
            if targets.is_empty() {
                targets.push((to, None));
            }
        } else if let Some((first, rest)) = &rule.fields {
            let field = |name: &String| match inside(name)[..] {
                [one] => Stated::text(data, one),
                _ => None,
            };
            let rest: Option<Vec<Stated>> = rest.iter().map(field).collect();
            if let (Some(first), Some(rest)) = (Stated::attribute(data, item, first), rest) {
                let mut id = first.value.to_lowercase();
                for field in &rest {
                    id = format!("{id}-{}", field.value);
                }
                targets.push((first, Some(Resolved::ByFields { id, rest })));
            }
        }
        if targets.is_empty() {
            self.unread(
                format!("a link without a usable target in {}", group.name),
                item,
            );
        }
        let mut at = vec![Place::of(self.number), Place::of(group), Place::of(item)];
        at.dedup();
        for (to, resolved) in targets {
            self.record.links.push(Link {
                from: Some(self.from.clone()),
                kind: kind.clone(),
                to,
                resolved,
                made_by: MadeBy::Publisher,
                maker: None,
                details: Vec::new(),
                at: at.clone(),
            });
        }
        Ok(())
    }
}

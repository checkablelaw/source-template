//! What a Source of documents or links answers, tries against its cases and puts in a package.

use crate::digest::sha256;
use crate::inputs::Bytes;
use crate::json::{Value, object};
use crate::proof::{Format, day_of, letters, lies_in, words_outside};
use crate::record::{Basis, Detail, Extent, Link, MadeBy, Passage, Place, Region, Stated, Text};
use crate::records::{
    Document, FirstDay, Held, Options, Profile, Records, Snapshot, Support, Version, only, speaks,
};
use crate::source::{
    Finding, add_our_records, json_line, need, need_list, need_text, one_line, refuse,
    require_empty, write_package,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;

fn case_bytes_match(case: &Value, bytes: Option<&[u8]>, place: &str) -> Result<bool, String> {
    let Some(bytes) = bytes else { return Ok(false) };
    if case.get("text_sha256").is_none() && case.get("text_bytes").is_none() {
        return Ok(need_text(case, "text", place)?.as_bytes() == bytes);
    }
    if case.get("text").is_some() {
        return Err(format!("{place}: give text or its fingerprint, not both"));
    }
    let digest = need_text(case, "text_sha256", place)?;
    let count = need(case, "text_bytes", place)?.offset();
    Ok(count == Some(bytes.len()) && digest == sha256(bytes))
}

impl Profile {
    /// Not a contract the Engine knows, so it refuses the package instead of reading it as law.
    fn contract(self) -> &'static str {
        match self {
            Profile::Document => "checkablelaw.document-manifest/0.1-trial",
            Profile::Relation => "checkablelaw.relation-manifest/0.1-trial",
        }
    }

    fn index(self) -> &'static str {
        match self {
            Profile::Document => "checkablelaw.document-index/0.3-trial",
            Profile::Relation => "checkablelaw.relation-index/0.3-trial",
        }
    }
}

impl Records {
    /// Everything that identifies a file, each with the place that states it: in the file itself,
    /// or in a row of the publisher's data that names the file.
    fn identified(&self, snapshot: &Snapshot) -> Value {
        let mut all = Vec::new();
        for held in self.held(snapshot) {
            for (source, record) in self.said_about(held) {
                for (what, stated) in [
                    ("id", &record.id),
                    ("kind", &record.kind),
                    ("edition", &record.edition),
                    ("language", &record.language),
                    ("file", &record.file),
                    ("digest", &record.digest),
                ] {
                    let Some(stated) = stated else { continue };
                    all.push(object([
                        ("what", what.into()),
                        ("of", held.path.as_str().into()),
                        ("value", stated.value.as_str().into()),
                        ("stated_in", place(source, &stated.at)),
                    ]));
                }
            }
        }
        Value::Array(all)
    }

    /// Everything about one snapshot, without the words of the document.
    fn record(&self, document: &Document, version: &Version, snapshot: &Snapshot) -> Value {
        if self.profile == Profile::Relation {
            let links = self.all_links(document, snapshot).into_iter();
            return object([
                ("id", document.id.as_str().into()),
                ("kind", document.kind.as_str().into()),
                ("register", self.register(document)),
                ("validity", "not_covered_by_this_profile".into()),
                ("identified_by", self.identified(snapshot)),
                ("links", Value::Array(links.map(|(_, link)| link).collect())),
                ("links_complete", false.into()),
                ("unread", self.unread_json(snapshot)),
                ("snapshot", self.snapshot(snapshot)),
            ]);
        }
        let (status, basis, marks) = self.status(document, version);
        let marks = marks.into_iter();
        let marks = marks.map(|(held, stated)| place(held, &stated.at));
        let content = self.content(snapshot);
        let language = version.language.as_deref().unwrap_or_default();
        let named = match document.named_by_us {
            true => "this_source",
            false => "publisher",
        };
        let edition = content.filter(|_| document.edition.is_some());
        let rests = object([
            (
                "id",
                content
                    .map(|held| self.id_rests_on(held).description())
                    .into(),
            ),
            (
                "edition",
                edition
                    .map(|held| self.edition_rests_on(held).description())
                    .into(),
            ),
            (
                "language",
                content
                    .map(|held| self.language_rests_on(held, language).description())
                    .into(),
            ),
        ]);
        let mut answer = object([
            ("id", document.id.as_str().into()),
            ("id_given_by", named.into()),
            ("kind", document.kind.as_str().into()),
            ("edition", document.edition.clone().into()),
            ("language", version.language.clone().into()),
            ("rendition", version.rendition.clone().into()),
            ("rests_on", rests),
            ("identified_by", self.identified(snapshot)),
            ("languages_held", document.languages().into()),
            ("status", status.into()),
            ("status_rests_on", basis.into()),
            ("status_stated_in", Value::Array(marks.collect())),
            ("validity", "not_covered_by_this_profile".into()),
            ("application", self.application(document, snapshot)),
        ]);
        let mut dates = Vec::new();
        let mut positions = BTreeMap::new();
        let (mut places, mut speaks, mut links) = (Vec::new(), Vec::new(), Vec::new());
        for held in self.held(snapshot) {
            for (source, record) in self.said_about(held) {
                for (role, stated) in &record.dates {
                    let day = day_of(&stated.value);
                    let date = object([
                        ("date", role.name().into()),
                        ("day", day.clone().into()),
                        ("as_written", stated.value.as_str().into()),
                        ("stated_in", place(source, &stated.at)),
                    ]);
                    // Paired XML files can repeat a date. Keep its position, but cite
                    // the separate metadata even when the body was listed first.
                    if self.paired_xml {
                        let key = (role, day.unwrap_or_else(|| stated.value.clone()));
                        let at = *positions.entry(key).or_insert(dates.len());
                        if at < dates.len() {
                            if record.text.is_none() {
                                dates[at] = date;
                            }
                            continue;
                        }
                    }
                    dates.push(date);
                }
            }
            let Some(record) = held.record() else {
                continue;
            };
            for stated in &record.places {
                places.push(object([
                    ("place", stated.value.as_str().into()),
                    ("stated_in", place(held, &stated.at)),
                ]));
            }
            let text = record.text.iter().filter(|_| !Self::taken_back(status));
            speaks.extend(text.flat_map(|t| &t.commencement).map(|at| place(held, at)));
            let own = record.links.iter();
            links.extend(own.map(|link| self.link(document, held, link)));
        }
        answer.set("dates", Value::Array(dates));
        answer.set("found_in_print_at", Value::Array(places));
        answer.set("speaks_of_commencement_at", Value::Array(speaks));
        answer.set("links", Value::Array(links));
        answer.set("unread", self.unread_json(snapshot));
        answer.set("snapshot", self.snapshot(snapshot));
        answer
    }

    /// The first days that the document states, each with whom it's for. It never picks one.
    fn application(&self, document: &Document, snapshot: &Snapshot) -> Value {
        let Some(own) = &document.application else {
            return Value::Null;
        };
        let stated = |day: &FirstDay| {
            let applies = self.held(snapshot).filter_map(|held| {
                let mut all = held.record()?.applies.iter();
                let same = all.find(|own| {
                    own.from.value == day.as_written && own.condition.value == day.condition
                })?;
                Some((held, same))
            });
            let rests = match day_of(&day.as_written) {
                Some(_) => "the file itself",
                None => "Source.toml, which turns the words of the file into a day",
            };
            let at = applies.last().map(|(held, own)| {
                Value::Array(vec![
                    place(held, &own.from.at),
                    place(held, &own.condition.at),
                ])
            });
            object([
                ("from", day.from.as_str().into()),
                ("as_written", day.as_written.as_str().into()),
                ("day_rests_on", rests.into()),
                ("condition", day.condition.as_str().into()),
                ("stated_in", at.unwrap_or(Value::Null)),
            ])
        };
        let first = match own.days.is_empty() {
            true => "unknown",
            false => "depends_on_a_condition",
        };
        object([
            ("first_day", first.into()),
            ("note", own.note.as_str().into()),
            (
                "first_days",
                Value::Array(own.days.iter().map(stated).collect()),
            ),
        ])
    }

    fn unread_json(&self, snapshot: &Snapshot) -> Value {
        let parts = self.unread(snapshot).into_iter().map(|(held, what, at)| {
            object([
                ("what", what.into()),
                ("path", held.path.as_str().into()),
                ("stated_in", at.map_or(Value::Null, |at| place(held, at))),
            ])
        });
        Value::Array(parts.collect())
    }

    /// Where each file came from, once for all the places in it.
    fn source(held: &Held) -> Value {
        object([
            ("path", held.path.as_str().into()),
            ("url", held.url.clone().into()),
            ("retrieved_at", held.retrieved_at.clone().into()),
            ("size", held.data.len().into()),
            ("sha256", held.sha256.as_str().into()),
        ])
    }

    fn with_sources(&self, mut answer: Value) -> Value {
        let mut paths = BTreeSet::new();
        paths_in(&answer, &mut paths);
        let held = paths.into_iter().filter_map(|path| self.files.get(path));
        let sources: Vec<Value> = held.map(Self::source).collect();
        if !sources.is_empty() {
            answer.set("sources", Value::Array(sources));
        }
        answer
    }

    fn publisher_digest_known(&self, held: &Held) -> bool {
        let mut rows = self.rows_about(&held.path);
        rows.any(|(_, row)| row.digest.is_some())
    }

    fn snapshot(&self, snapshot: &Snapshot) -> Value {
        let file = |held: &Held| {
            let against = match self.publisher_digest_known(held) {
                true => "this Source's own record and the publisher's data",
                false => "this Source's own record only",
            };
            object([
                ("path", held.path.as_str().into()),
                ("sha256", held.sha256.as_str().into()),
                ("digest_checked_against", against.into()),
                ("id_rests_on", self.id_rests_on(held).description().into()),
            ])
        };
        let files = self.held(snapshot).map(file).collect();
        object([
            ("seen_at", self.seen(snapshot).1.into()),
            ("files", Value::Array(files)),
        ])
    }

    /// The one version that is asked for, or the answer that says what is missing.
    fn choose(&self, options: &Options) -> Result<(&Document, &Version), Value> {
        let id = options.words[0];
        let refusal = |outcome: &str| object([("outcome", outcome.into()), ("id", id.into())]);
        let mut found: Vec<&Document> = self.documents.iter().filter(|d| d.id == id).collect();
        if let Some(kind) = options.kind {
            found.retain(|document| document.kind == kind);
        }
        if found.is_empty() {
            return Err(refusal("document_not_held"));
        }
        let kinds: BTreeSet<String> = found.iter().map(|d| d.kind.clone()).collect();
        if kinds.len() > 1 {
            let mut answer = refusal("kind_needed");
            answer.set("kinds", kinds.into_iter().collect::<Vec<_>>().into());
            return Err(answer);
        }
        let editions: Vec<String> = found.iter().filter_map(|d| d.edition.clone()).collect();
        if let Some(edition) = options.edition {
            found.retain(|document| document.edition.as_deref() == Some(edition));
        }
        let [document] = found[..] else {
            let mut answer = refusal(match found.is_empty() {
                true => "edition_not_held",
                false => "edition_needed",
            });
            answer.set("editions_held", editions.into());
            return Err(answer);
        };
        let mut found: Vec<&Version> = document.versions.iter().collect();
        if let Some(asked) = options.language {
            found.retain(|own| {
                let own = own.language.as_deref();
                own.is_some_and(|own| speaks(own, asked))
            });
        }
        let languages: BTreeSet<_> = found.iter().map(|version| &version.language).collect();
        if languages.len() != 1 {
            let mut answer = refusal(match found.is_empty() {
                true => "language_not_held",
                false => "language_needed",
            });
            answer.set("kind", document.kind.as_str().into());
            answer.set("languages_held", document.languages().into());
            return Err(answer);
        }
        let renditions: Vec<String> = found.iter().filter_map(|v| v.rendition.clone()).collect();
        if let Some(asked) = options.rendition {
            found.retain(|own| own.rendition.as_deref() == Some(asked));
        }
        let [version] = found[..] else {
            let mut answer = refusal(match found.is_empty() {
                true => "rendition_not_held",
                false => "rendition_needed",
            });
            answer.set("renditions_held", renditions.into());
            return Err(answer);
        };
        Ok((document, version))
    }

    pub fn lookup(&self, options: &Options) -> Value {
        self.with_sources(self.look_up(options))
    }

    fn look_up(&self, options: &Options) -> Value {
        let (document, version) = match self.choose(options) {
            Ok(chosen) => chosen,
            Err(refusal) => return refusal,
        };
        let newest = version.newest();
        let with = |digest: &str| {
            let holds = |own: &&Snapshot| self.held(own).any(|held| held.sha256 == digest);
            version.snapshots.iter().rfind(holds)
        };
        let Some(snapshot) = options.snapshot.map_or(Some(newest), with) else {
            return object([
                ("outcome", "snapshot_not_held".into()),
                ("id", document.id.as_str().into()),
            ]);
        };
        let mut answer = object([("outcome", "record".into())]);
        let record = self.record(document, version, snapshot);
        for (key, value) in record.object().unwrap_or_default() {
            answer.set(key, value.clone());
        }
        let labels = &options.words[1..];
        if labels.is_empty() && !options.paragraphs {
            return answer;
        }
        if !labels.is_empty() {
            answer.set("asked_for", Value::from(labels.to_vec()));
        }
        // What the publisher took back isn't handed out from an older snapshot either.
        let status = self.status(document, version).0;
        if Self::taken_back(status) {
            answer.set("outcome", status.into());
            return answer;
        }
        let Some(held) = self.content(snapshot) else {
            answer.set("outcome", "no_text_held".into());
            return answer;
        };
        let Some(text) = held.text() else {
            answer.set("outcome", "unsupported_format".into());
            return answer;
        };
        if options.paragraphs {
            let outcome = match text.paragraphs.is_empty() {
                true => "paragraphs_not_read",
                false => "paragraphs",
            };
            answer.set("outcome", outcome.into());
            add_paragraphs(&mut answer, held, text, options.text);
            return answer;
        }
        let found = find(text, labels);
        let confirmed = self.unconfirmed(held).is_none();
        let show = |passage: &Passage| passage_json(held, passage, confirmed, options.text);
        match found[..] {
            // The file may still hold it under a number the reader missed, so it's never absent.
            [] => answer.set("outcome", "not_indexed".into()),
            [one] if one.basis != Basis::Unclear && one.has_certain_end() => {
                let outcome = match one.basis {
                    Basis::Marked => "found",
                    _ => "found_by_order",
                };
                answer.set("outcome", outcome.into());
                answer.set("passage", show(one));
            }
            _ => {
                let outcome = match found[..] {
                    [one] if one.basis == Basis::Unclear => "number_not_certain",
                    [_] => "end_not_certain",
                    _ => "ambiguous",
                };
                answer.set("outcome", outcome.into());
                let candidates = found.iter().map(|one| show(one)).collect();
                answer.set("candidates", Value::Array(candidates));
            }
        }
        if let ([one], false) = (&found[..], std::ptr::eq(snapshot, newest)) {
            let now = self.content(newest);
            let now = now.and_then(|held| Some((held, held.text()?)));
            let now: Option<Vec<_>> = now.map(|(held, text)| {
                let found = find(text, labels).into_iter();
                found
                    .map(|own| own.has_certain_end().then(|| words(held, &own.at)))
                    .collect()
            });
            let same = match &now.unwrap_or_default()[..] {
                [] => "not_indexed",
                [None] => "end_not_certain",
                [Some(other)] if *other == words(held, &one.at) => "same",
                [_] => "other",
                _ => "ambiguous",
            };
            answer.set("in_newest_snapshot", same.into());
        }
        answer
    }

    fn holds(&self, id: &str) -> bool {
        self.profile == Profile::Document && self.documents.iter().any(|own| own.id == id)
    }

    /// Who serves it: the register of its own set of links, or else the one of the whole Source.
    fn register(&self, document: &Document) -> Value {
        match &document.register {
            Some(own) => own.as_str().into(),
            None => self.facts.get("register").cloned().unwrap_or(Value::Null),
        }
    }

    fn link(&self, document: &Document, held: &Held, link: &Link) -> Value {
        let from = link.from.as_ref().map_or(&document.id, |from| &from.value);
        let register = self.register(document);
        // Whoever passes a link on hasn't said it a second time.
        let (made_by, asserted_by) = match &link.made_by {
            MadeBy::Publisher => ("publisher", register.clone()),
            MadeBy::Another(name) => ("another_publisher", name.as_str().into()),
            MadeBy::Machine => ("machine", Value::Null),
            MadeBy::NotStated => ("not_stated", Value::Null),
        };
        let copy = matches!(link.made_by, MadeBy::Another(_));
        let maker = link.maker.as_ref().map(|maker| maker.value.as_str());
        let resolved = link.resolved_id().map(|id| {
            object([
                ("to", id.into()),
                ("basis", "by_number".into()),
                ("made_by", "this_source".into()),
                ("held", self.holds(id).into()),
            ])
        });
        let at = link.at.iter().map(|at| place(held, at)).collect();
        let rest = link.rest().iter().map(|field| {
            object([
                ("value", field.value.as_str().into()),
                ("stated_in", place(held, &field.at)),
            ])
        });
        let stated = |value: Option<&Stated>| match value {
            Some(value) => place(held, &value.at),
            None => Value::Null,
        };
        let details = link.details.iter().map(|(detail, value)| {
            let [about, what] = detail.names();
            let mut own = object([
                ("about", about.into()),
                ("what", what.into()),
                ("value", value.value.as_str().into()),
                ("stated_in", place(held, &value.at)),
            ]);
            if let Detail::FromDate(_) = detail {
                own.set("day", day_of(&value.value).into());
            }
            own
        });
        let details: Vec<Value> = details.collect();
        let mut answer = object([
            ("from", from.as_str().into()),
            ("from_stated_in", stated(link.from.as_ref())),
            ("kind", link.kind.value.as_str().into()),
            ("kind_stated_in", stated(Some(&link.kind))),
            ("to", link.to.value.as_str().into()),
            ("to_stated_in", stated(Some(&link.to))),
            ("to_rest", Value::Array(rest.collect())),
            ("resolved", resolved.unwrap_or(Value::Null)),
            ("made_by", made_by.into()),
            ("maker_stated_as", maker.into()),
            ("maker_stated_in", stated(link.maker.as_ref())),
            ("asserted_by", asserted_by),
            ("passed_on_by", register),
            ("is_a_copy", copy.into()),
            ("from_held", self.holds(from).into()),
            ("to_held", self.holds(&link.reference()).into()),
            ("stated_in", Value::Array(at)),
        ]);
        if !details.is_empty() {
            answer.set("details", Value::Array(details));
        }
        answer
    }

    /// Every link in a snapshot, as from, kind and to, with its answer.
    fn all_links(&self, document: &Document, snapshot: &Snapshot) -> Vec<([String; 3], Value)> {
        let mut found = Vec::new();
        for held in self.held(snapshot) {
            for link in held.record().into_iter().flat_map(|record| &record.links) {
                let from = link.from.as_ref().map_or(&document.id, |from| &from.value);
                let ends = [from.clone(), link.kind.value.clone(), link.reference()];
                found.push((ends, self.link(document, held, link)));
            }
        }
        found
    }

    /// The links held from an identifier and to it, written exactly so. None held proves nothing.
    pub fn links(&self, id: &str) -> Value {
        let (mut from, mut to, mut unread) = (Vec::new(), Vec::new(), Vec::new());
        for (document, version) in self.versions() {
            let newest = version.newest();
            if let Value::Array(parts) = self.unread_json(newest) {
                unread.extend(parts);
            }
            for (ends, mut link) in self.all_links(document, newest) {
                if ends[0] == id {
                    add_link(&mut from, link.clone());
                }
                let resolved = link.get("resolved").and_then(|own| own.get("to"));
                let resolved = resolved.and_then(Value::text) == Some(id);
                if ends[2] == id || resolved {
                    let by = match ends[2] == id {
                        true => "stated_reference",
                        false => "resolved_reference",
                    };
                    link.set("reached_by", by.into());
                    add_link(&mut to, link);
                }
            }
        }
        let outcome = match from.is_empty() && to.is_empty() {
            true => "no_link_held",
            false => "links",
        };
        // So that an answer with no link still says who was asked about it, and when.
        let sets = self
            .versions()
            .filter(|(own, _)| self.profile == Profile::Relation && own.id == id);
        let sets = sets.map(|(own, version)| {
            object([
                ("kind", own.kind.as_str().into()),
                ("register", self.register(own)),
                ("snapshot", self.snapshot(version.newest())),
            ])
        });
        self.with_sources(object([
            ("outcome", outcome.into()),
            ("id", id.into()),
            ("complete", false.into()),
            ("sets_with_this_id", Value::Array(sets.collect())),
            ("validity", "not_covered_by_this_profile".into()),
            ("from_here", Value::Array(from)),
            ("to_here", Value::Array(to)),
            ("to_here_is", "derived_from_links_stated_elsewhere".into()),
            ("unread", Value::Array(unread)),
        ]))
    }

    /// What changed between each snapshot and the one before it, without quoting either.
    pub fn history(&self, options: &Options) -> Value {
        let (document, version) = match self.choose(options) {
            Ok(chosen) => chosen,
            Err(refusal) => return refusal,
        };
        let changes = version.snapshots.windows(2);
        let changes = changes.map(|pair| match self.profile {
            Profile::Document => self.change(&pair[0], &pair[1]),
            Profile::Relation => {
                let all = |snapshot| -> BTreeSet<[String; 3]> {
                    let links = self.all_links(document, snapshot).into_iter();
                    links.map(|(ends, _)| ends).collect()
                };
                let (old, new) = (all(&pair[0]), all(&pair[1]));
                let list = |links: Vec<&[String; 3]>| {
                    let links = links.into_iter().map(|link| Value::from(link.to_vec()));
                    Value::Array(links.collect())
                };
                object([
                    ("links_added", list(new.difference(&old).collect())),
                    ("links_gone", list(old.difference(&new).collect())),
                ])
            }
        });
        let changes = Value::Array(changes.collect());
        let snapshots = version.snapshots.iter().map(|own| self.snapshot(own));
        self.with_sources(object([
            ("outcome", "history".into()),
            ("id", document.id.as_str().into()),
            ("kind", document.kind.as_str().into()),
            ("edition", document.edition.clone().into()),
            ("language", version.language.clone().into()),
            ("rendition", version.rendition.clone().into()),
            ("snapshots", Value::Array(snapshots.collect())),
            ("changes", changes),
        ]))
    }

    fn change(&self, old: &Snapshot, new: &Snapshot) -> Value {
        let mut numbers: BTreeSet<Vec<String>> = BTreeSet::new();
        let digests = |own| -> BTreeSet<&str> { self.held(own).map(|h| &*h.sha256).collect() };
        let what = match (self.content(old), self.content(new)) {
            _ if digests(old) == digests(new) => "none",
            (None, None) => "record_only",
            (None, Some(_)) => "text_added",
            (Some(_), None) => "text_removed",
            (Some(before), Some(after)) => match (before.text(), after.text()) {
                (Some(a), Some(b)) => {
                    let found = |held: &Held, text: &Text, labels: &[String]| -> Vec<_> {
                        let found = find(text, labels).into_iter();
                        found.map(|passage| words(held, &passage.at)).collect()
                    };
                    for passage in a.passages.iter().chain(&b.passages) {
                        let labels = &passage.labels;
                        if found(before, a, labels) != found(after, b, labels) {
                            numbers.insert(labels.clone());
                        }
                    }
                    let inside = |held: &Held, text: &Text| {
                        let (start, end) = text.inside.unwrap_or((0, held.data.len()));
                        sha256(&held.data[start..end])
                    };
                    match inside(before, a) == inside(after, b) && numbers.is_empty() {
                        true => "record_only",
                        false => "text",
                    }
                }
                _ if before.sha256 == after.sha256 => "record_only",
                _ => "file_that_is_not_read",
            },
        };
        let numbers = numbers.into_iter().map(Value::from);
        object([
            ("from", self.seen(old).1.into()),
            ("to", self.seen(new).1.into()),
            ("changed", what.into()),
            ("numbers", Value::Array(numbers.collect())),
        ])
    }

    /// What `check-inputs` prints: a line for each snapshot, and what a person has to look at.
    pub fn describe(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.profile == Profile::Document && self.lists.is_empty() {
            lines.push(self.inputs.diagnostics.warning("no_publisher_list", None,
                "no publisher list\tinputs/retrieval.toml is this Source's own record, so nothing says which \
                 editions or files are missing"
                    .into(),
            ));
        }
        for (document, version) in self.versions() {
            let name = self.name_of(document, version);
            for snapshot in &version.snapshots {
                self.describe_snapshot(document, version, snapshot, &mut lines);
            }
            if let Some(own) = &document.application {
                let days = match own.days.len() {
                    0 => "first day unknown".into(),
                    count => format!("{count} first day(s), each with a condition"),
                };
                let note = one_line(&own.note);
                lines.push(format!("application\t{name}\t{days}: {note}"));
            }
            let mut days: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
            let held = self.held(version.newest());
            for (_, record) in held.flat_map(|held| self.said_about(held)) {
                for (role, stated) in &record.dates {
                    let day = day_of(&stated.value).unwrap_or_default();
                    days.entry(role.name()).or_default().insert(day);
                }
            }
            for (role, days) in days.iter().filter(|(_, days)| days.len() > 1) {
                let days: Vec<&str> = days.iter().map(String::as_str).collect();
                lines.push(self.inputs.diagnostics.warning(
                    "dates_differ",
                    None,
                    format!("dates differ\t{name}\t{role} {}", days.join(", ")),
                ));
            }
        }
        lines
    }

    fn describe_snapshot(
        &self,
        document: &Document,
        version: &Version,
        snapshot: &Snapshot,
        lines: &mut Vec<String>,
    ) {
        let name = self.name_of(document, version);
        let seen = self.seen(snapshot).1.unwrap_or("at an unknown time");
        let links = self.all_links(document, snapshot).len();
        let content = self.content(snapshot);
        let status = self.status(document, version).0;
        lines.push(match (self.profile, content.map(Held::text)) {
            (Profile::Relation, _) => format!("ok\t{name}\tseen {seen}\t{links} links"),
            (_, None) => format!("ok\t{name}\tseen {seen}\t{status}\tno text\t{links} links"),
            (_, Some(None)) => {
                format!("ok\t{name}\tseen {seen}\t{status}\tnot read\t{links} links")
            }
            (_, Some(Some(text))) => {
                let all = text.passages.len();
                format!("ok\t{name}\tseen {seen}\t{status}\t{all} passages\t{links} links")
            }
        });
        for (held, what, _) in self.unread(snapshot) {
            let (path, what) = (one_line(&held.path), one_line(&what));
            lines.push(self.inputs.diagnostics.warning(
                "not_read",
                Some(&held.path),
                format!("not read\t{path}\t{what}"),
            ));
        }
        for held in self.held(snapshot) {
            if !self.publisher_digest_known(held) {
                let path = one_line(&held.path);
                lines.push(self.inputs.diagnostics.warning(
                    "own_digest_only",
                    Some(&held.path),
                    format!("own digest only\t{path}\tSHA-256 {}", held.sha256),
                ));
            }
            if let Some(why) = self.unconfirmed(held) {
                let path = one_line(&held.path);
                lines.push(self.inputs.diagnostics.warning(
                    "place_not_confirmed",
                    Some(&held.path),
                    format!("place not confirmed\t{path}\t{why}. So no package"),
                ));
            }
            let uncertain = held.passages();
            let uncertain = uncertain.filter(|own| !own.has_certain_end() && !own.is_shortened());
            let uncertain = uncertain.count();
            if uncertain > 0 {
                let path = one_line(&held.path);
                lines.push(self.inputs.diagnostics.warning("end_not_certain", Some(&held.path), format!(
                    "end not certain\t{path}\t{uncertain} passage(s) without a marked end, so lookup never gives their words"
                )));
            }
            let shortened = held.passages().filter(|own| own.is_shortened()).count();
            if shortened > 0 {
                let path = one_line(&held.path);
                lines.push(self.inputs.diagnostics.warning("shortened", Some(&held.path), format!(
                    "shortened\t{path}\t{shortened} passage(s) leave out the last part of their element. Only your \
                     reader says that it doesn't belong there"
                )));
            }
        }
        let (Some(held), Profile::Document) = (content, self.profile) else {
            return;
        };
        let language = version.language.as_deref().unwrap_or_default();
        let mut rests = vec![
            ("id", "id_rests_on", self.id_rests_on(held)),
            (
                "language",
                "language_rests_on",
                self.language_rests_on(held, language),
            ),
        ];
        if document.edition.is_some() {
            rests.push(("edition", "edition_rests_on", self.edition_rests_on(held)));
        }
        for (what, code, on) in rests.into_iter().filter(|(_, _, on)| *on != Support::File) {
            let on = on.description();
            lines.push(self.inputs.diagnostics.warning(
                code,
                Some(&held.path),
                format!(
                    "{what} rests on\t{}\t{on}, so nothing notices other bytes under that name",
                    one_line(&held.path)
                ),
            ));
        }
    }

    pub fn name(&self) -> Result<String, String> {
        let package = need(&self.facts, "package", "Source.toml")?;
        let text = |key| need_text(package, key, "Source.toml");
        Ok(one_line(&format!("{} {}", text("name")?, text("version")?)))
    }

    /// Every answer that differs from `tests/cases.toml`, and everything no case is about.
    fn check_cases(&self) -> Result<Vec<Finding>, String> {
        let cases = self.inputs.cases()?;
        let mut findings: Vec<Finding> = Vec::new();
        let (mut described, mut found, mut linked) =
            (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let mut paragraphs = BTreeSet::new();
        for case in &cases {
            let title = one_line(&need_text(case, "title", "tests/cases.toml")?);
            let place = format!("tests/cases.toml, {title}");
            let id = need_text(case, "id", &place)?;
            let outcome = need_text(case, "outcome", &place)?;
            let mut differs = |what: &str| {
                findings.push(("answer_differs_from_case", format!("{title}\t{what}")));
            };
            if matches!(outcome.as_str(), "links" | "no_link_held") {
                let known = ["title", "id", "outcome", "from_here", "to_here"];
                only(case, &known, &place)?;
                let answer = self.links(&id);
                if answer.get("outcome").and_then(Value::text) != Some(&*outcome) {
                    differs("outcome");
                }
                for (side, end) in [("from_here", "to"), ("to_here", "from")] {
                    let own = need_list(&answer, side, &place)?.iter();
                    let own = own.map(|link| {
                        let mut says = vec![end, "kind", "made_by"]
                            .into_iter()
                            .map(|key| link.get(key).cloned().unwrap_or(Value::Null))
                            .collect::<Vec<_>>();
                        // A wrong edition can stand in the file too, so only the case can catch it.
                        let details = link.get("details").and_then(Value::array);
                        let details = details.unwrap_or_default().iter();
                        let details = details.map(|own| members(own, ["about", "what", "value"]));
                        let details: Vec<_> = details.collect();
                        if !details.is_empty() {
                            says.push(Value::Array(details));
                        }
                        Value::Array(says)
                    });
                    if own.collect::<Vec<_>>() != need_list(case, side, &place)? {
                        differs(side);
                    }
                }
                linked.insert(id);
                continue;
            }
            let known = [
                "title",
                "id",
                "kind",
                "edition",
                "language",
                "rendition",
                "snapshot",
                "numbers",
                "outcome",
                "status",
                "first_day",
                "dates",
                "file",
                "start",
                "end",
                "on_page",
                "extent",
                "left_out",
                "text",
                "text_bytes",
                "text_sha256",
                "paragraphs",
            ];
            only(case, &known, &place)?;
            let passage_case = matches!(
                outcome.as_str(),
                "found" | "found_by_order" | "end_not_certain"
            );
            let fingerprint = case.get("text_sha256").is_some() || case.get("text_bytes").is_some();
            if fingerprint && (!passage_case || case.get("on_page").is_some()) {
                return Err(format!(
                    "{place}: a fingerprint needs a passage with byte offsets"
                ));
            }
            let optional = |key| case.get(key).and_then(Value::text);
            let numbers = match case.get("numbers") {
                None => Vec::new(),
                Some(_) => need_list(case, "numbers", &place)?.to_vec(),
            };
            let numbers: Option<Vec<&str>> = numbers.iter().map(Value::text).collect();
            let numbers = numbers.ok_or(format!("{place}: 'numbers' isn't a list of texts"))?;
            let options = Options {
                words: [vec![&*id], numbers].concat(),
                kind: optional("kind"),
                edition: optional("edition"),
                language: optional("language"),
                rendition: optional("rendition"),
                snapshot: optional("snapshot"),
                text: true,
                paragraphs: outcome.starts_with("paragraphs"),
            };
            let answer = self.lookup(&options);
            if answer.get("outcome").and_then(Value::text) != Some(&*outcome) {
                differs("outcome");
                continue;
            }
            let Ok((document, version)) = self.choose(&options) else {
                continue;
            };
            if outcome == "record" {
                if need(case, "status", &place)? != need(&answer, "status", &place)? {
                    differs("status");
                }
                let application = answer.get("application");
                if let Some(own) = application.and_then(|own| own.get("first_day"))
                    && need(case, "first_day", &place)? != own
                {
                    differs("first_day");
                }
                let own = need_list(&answer, "dates", &place)?.iter();
                let own = own.map(|date| members(date, ["date", "day"]));
                if own.collect::<Vec<_>>() != need_list(case, "dates", &place)? {
                    differs("dates");
                }
                described.insert(self.name_of(document, version));
            } else if outcome == "paragraphs" {
                let mut own = Vec::new();
                for paragraph in need_list(&answer, "paragraphs", &place)? {
                    let at = need(paragraph, "stated_in", &place)?;
                    own.push(match at.get("on_page") {
                        Some(on_page) => on_page.clone(),
                        None => members(at, ["start", "end"]),
                    });
                    paragraphs.insert(need_text(at, "path", &place)?);
                }
                if own != need_list(case, "paragraphs", &place)? {
                    differs("paragraphs");
                }
            } else if passage_case {
                let candidate = answer.get("candidates").and_then(Value::array);
                let passage = match candidate {
                    Some([one]) => one,
                    _ => need(&answer, "passage", &place)?,
                };
                let at = need(passage, "stated_in", &place)?;
                let file = need_text(case, "file", &place)?;
                let offset = |key| case.get(key).and_then(Value::offset);
                let bytes = self
                    .files
                    .get(&file)
                    .and_then(|held| held.data.get(offset("start")?..offset("end")?));
                let own = passage.get("text").and_then(Value::text).map(str::as_bytes);
                let expected = if case.get("on_page").is_some() {
                    Some(
                        need(case, "text", &place)?
                            .text()
                            .ok_or_else(|| format!("{place}: expected text"))?
                            .as_bytes(),
                    )
                } else {
                    bytes
                };
                if case.get("on_page").is_none() && !case_bytes_match(case, expected, &place)? {
                    findings.push(("case_differs_from_file", title.clone()));
                    continue;
                }
                for (key, own) in [
                    ("file", at.get("path")),
                    ("start", at.get("start")),
                    ("end", at.get("end")),
                    ("on_page", at.get("on_page")),
                ] {
                    if own != case.get(key) {
                        differs(key);
                    }
                }
                // An uncertain end gives a location but deliberately no quotation.
                if (own.is_some() || outcome != "end_not_certain") && own != expected {
                    differs("text");
                }
                // On a page no element shows where a passage ends, so there the case has to say it.
                let whole = Value::from("whole");
                let expected = match (case.get("extent"), at.get("on_page")) {
                    (None, None) => Some(&whole),
                    (stated, _) => stated,
                };
                let own = need(passage, "extent", &place)?;
                if expected != Some(own) {
                    let expected = expected.map_or("nothing".into(), json_line);
                    let own = json_line(own);
                    differs(&format!(
                        "extent: the case says {expected}, the reader {own}"
                    ));
                }
                match (passage.get("left_out"), case.get("left_out")) {
                    (None, None) => (),
                    (Some(rest), Some(stated)) => {
                        only(
                            stated,
                            &["start", "end", "text", "text_sha256", "text_bytes"],
                            &place,
                        )?;
                        let at = |key| rest.get(key).and_then(Value::offset);
                        let bytes = self
                            .files
                            .get(&file)
                            .and_then(|held| held.data.get(at("start")?..at("end")?));
                        if members(rest, ["start", "end"]) != members(stated, ["start", "end"])
                            || !case_bytes_match(stated, bytes, &place)?
                        {
                            differs("left_out");
                        }
                    }
                    _ => differs("left_out"),
                }
                found.insert(file);
            }
        }
        for (document, version) in self.versions() {
            let name = self.name_of(document, version);
            if self.profile == Profile::Relation {
                let links = self.all_links(document, version.newest());
                let about = |(ends, _): &([String; 3], Value)| {
                    linked.contains(&ends[0]) || linked.contains(&ends[2])
                };
                if !links.is_empty() && !links.iter().any(about) {
                    findings.push(("links_without_case", name));
                }
                continue;
            }
            if !described.contains(&name) {
                findings.push(("document_without_record_case", name));
            }
            let packed = self.packed(document, version).into_iter();
            for held in packed.flat_map(|snapshot| self.held(snapshot)) {
                let readable = held.text().is_some_and(|text| !text.passages.is_empty());
                if readable && !found.contains(&held.path) {
                    findings.push(("text_without_found_case", one_line(&held.path)));
                }
                let given = held.text().is_some_and(|text| !text.paragraphs.is_empty());
                if given && !paragraphs.contains(&held.path) {
                    findings.push(("paragraphs_without_case", one_line(&held.path)));
                }
            }
        }
        Ok(findings)
    }

    /// The snapshots whose files go into a package: not one with a text that was taken back.
    fn packed<'a>(&self, document: &Document, version: &'a Version) -> Vec<&'a Snapshot> {
        let gone = Self::taken_back(self.status(document, version).0);
        let keep = |own: &&Snapshot| !gone || self.content(own).is_none();
        version.snapshots.iter().filter(keep).collect()
    }

    pub(crate) fn check_readings(&self) -> Result<(), String> {
        for held in self.files.values() {
            if let Some(why) = self.unconfirmed(held) {
                let path = one_line(&held.path);
                return Err(format!("place_not_confirmed\t{path}\t{why}"));
            }
        }
        refuse(self.check_cases()?)
    }

    /// Writes the package, and gives the pin of its `source.json`.
    pub fn build_package(&self, out: &Path) -> Result<String, String> {
        require_empty(&self.inputs, out)?;
        self.check_readings()?;
        let mut package: BTreeMap<String, Bytes> = BTreeMap::new();
        let mut add = |held: &Held| package.insert(held.path.clone(), held.data.clone());
        let mut documents = Vec::new();
        for path in &self.lists {
            add(&self.files[path]);
        }
        for (document, version) in self.versions() {
            let packed = self.packed(document, version);
            let mut snapshots = Vec::new();
            for snapshot in &version.snapshots {
                if !packed.iter().any(|own| std::ptr::eq(*own, snapshot)) {
                    let (status, rests_on, marks) = self.status(document, version);
                    let marks = marks.into_iter();
                    let marks = marks.map(|(held, stated)| place(held, &stated.at));
                    snapshots.push(object([
                        ("status", status.into()),
                        ("status_rests_on", rests_on.into()),
                        ("status_stated_in", Value::Array(marks.collect())),
                        ("snapshot", self.snapshot(snapshot)),
                        ("held", false.into()),
                    ]));
                    continue;
                }
                self.held(snapshot).for_each(|held| {
                    add(held);
                });
                let mut entry = self.record(document, version, snapshot);
                entry.set("held", true.into());
                let content = self.content(snapshot);
                let text = content.and_then(|held| Some((held, held.text()?)));
                let passages = text.into_iter().flat_map(|(held, text)| {
                    let own = text.passages.iter();
                    own.map(move |passage| passage_json(held, passage, true, false))
                });
                entry.set("passages", Value::Array(passages.collect()));
                // Never complete: nothing here can tell what the reader missed.
                entry.set("passages_complete", false.into());
                if let Some((held, text)) = text {
                    add_paragraphs(&mut entry, held, text, false);
                }
                snapshots.push(entry);
            }
            documents.push(object([
                ("id", document.id.as_str().into()),
                ("kind", document.kind.as_str().into()),
                ("edition", document.edition.clone().into()),
                ("language", version.language.clone().into()),
                ("rendition", version.rendition.clone().into()),
                ("snapshots", Value::Array(snapshots)),
            ]));
        }
        add_our_records(&self.inputs, &mut package)?;
        let source = |held: &Held| {
            let mut source = Self::source(held);
            source.set("in_package", package.contains_key(&held.path).into());
            source
        };
        let sources = self.files.values().map(source).collect();
        let index = object([
            ("format", self.profile.index().into()),
            ("sources", Value::Array(sources)),
            ("records", Value::Array(documents)),
        ]);
        let index = index.page() + "\n";
        package.insert("records.json".into(), Rc::new(index.into_bytes()));
        let mut manifest = object([("contract", self.profile.contract().into())]);
        for key in ["package", "profile", "jurisdiction", "register", "rights"] {
            manifest.set(key, need(&self.facts, key, "Source.toml")?.clone());
        }
        // Our own record of what we fetched never counts as the publisher's list.
        manifest.set("publisher_lists", self.lists.clone().into());
        manifest.set("own_file_list", "inputs/retrieval.toml".into());
        manifest.set("records", "records.json".into());
        write_package(out, manifest, package)
    }
}

fn members<const N: usize>(value: &Value, keys: [&str; N]) -> Value {
    let own = keys.map(|key| value.get(key).cloned().unwrap_or(Value::Null));
    Value::Array(own.into())
}

/// Adds a link, or only its place when another answer of the same register already states it. Two
/// that stand in one file stay two links.
fn add_link(links: &mut Vec<Value>, link: Value) {
    let says = |link: &Value| {
        let all = |key| {
            let own = link.get(key).and_then(Value::array).unwrap_or_default();
            let own = own
                .iter()
                .map(|own| members(own, ["about", "what", "value"]));
            own.collect::<Vec<_>>()
        };
        let own = members(
            link,
            [
                "from",
                "kind",
                "to",
                "resolved",
                "made_by",
                "maker_stated_as",
                "asserted_by",
                "passed_on_by",
            ],
        );
        (own, all("to_rest"), all("details"))
    };
    let known = links.iter_mut().find(|own| {
        let (mut here, mut there) = (BTreeSet::new(), BTreeSet::new());
        paths_in(own, &mut here);
        paths_in(&link, &mut there);
        here.is_disjoint(&there) && says(own) == says(&link)
    });
    let Some(known) = known else {
        links.push(link);
        return;
    };
    let also = known.get("also_stated_in").and_then(Value::array);
    let mut also = also.unwrap_or_default().to_vec();
    let at = link.get("stated_in").cloned().unwrap_or(Value::Null);
    also.push(object([("stated_in", at)]));
    known.set("also_stated_in", Value::Array(also));
}

fn find<'a, L: AsRef<str>>(text: &'a Text, labels: &[L]) -> Vec<&'a Passage> {
    let same = |own: &&Passage| {
        let asked = labels.iter().map(AsRef::as_ref);
        own.labels.iter().map(String::as_str).eq(asked)
    };
    text.passages.iter().filter(same).collect()
}

/// What stands there: the bytes as they are, or the letters on a page.
fn words(held: &Held, at: &Place) -> Vec<u8> {
    match at {
        Place::Bytes { start, end } => held.data[*start..*end].to_vec(),
        Place::Page { words, .. } => letters(words).into_bytes(),
    }
}

fn region_json(region: &Region) -> Value {
    // Whole numbers, because the Engine reads no others.
    let tenths = region.tenths.map(|tenth| Value::from(tenth as usize));
    object([
        ("page", (region.page as usize).into()),
        ("box", Value::Array(tenths.into())),
    ])
}

/// The value of every `path` in an answer.
fn paths_in<'a>(answer: &'a Value, found: &mut BTreeSet<&'a str>) {
    for (key, value) in answer.object().unwrap_or_default() {
        match value.text().filter(|_| key == "path") {
            Some(path) => {
                found.insert(path);
            }
            None => paths_in(value, found),
        }
    }
    for value in answer.array().unwrap_or_default() {
        paths_in(value, found);
    }
}

/// A place in a held file. `sources` says where that file came from.
fn place(held: &Held, at: &Place) -> Value {
    let mut answer = object([("path", held.path.as_str().into())]);
    let digest = match at {
        Place::Bytes { start, end } => held.digest(*start, *end),
        Place::Page { .. } => sha256(&words(held, at)),
    };
    match at {
        Place::Bytes { start, end } => {
            answer.set("start", (*start).into());
            answer.set("end", (*end).into());
            answer.set("sha256", digest.into());
        }
        Place::Page { regions, .. } => {
            let regions = regions.iter().map(region_json).collect();
            answer.set("on_page", Value::Array(regions));
            answer.set(
                "box_is",
                "tenths of a point from the top left of the MediaBox".into(),
            );
            answer.set("sha256_of_letters_and_digits", digest.into());
        }
    }
    answer
}

fn text_at(held: &Held, at: &Place) -> String {
    match at {
        Place::Bytes { start, end } => {
            String::from_utf8_lossy(&held.data[*start..*end]).into_owned()
        }
        Place::Page { words, .. } => words.clone(),
    }
}

/// All paragraphs in the order of the file, when the reader gives them. The number of a passage
/// stands with the paragraph it begins with, which doesn't say that it ends there too.
fn add_paragraphs(answer: &mut Value, held: &Held, text: &Text, with_words: bool) {
    if text.paragraphs.is_empty() {
        return;
    }
    let bytes = |at: &Place| match at {
        Place::Bytes { start, end } => Some((*start, *end)),
        Place::Page { .. } => None,
    };
    let own: Vec<_> = text.paragraphs.iter().map(bytes).collect();
    let mut opens: Vec<Vec<Vec<String>>> = vec![Vec::new(); own.len()];
    for passage in &text.passages {
        let Some((start, end)) = bytes(&passage.at) else {
            continue;
        };
        let lies_in =
            |own: &Option<(usize, usize)>| own.is_some_and(|(a, b)| start <= a && b <= end);
        if let Some(first) = own.iter().position(lies_in) {
            opens[first].push(passage.labels.clone());
        }
    }
    let markup = held.format == Format::Markup;
    let paragraphs = text.paragraphs.iter().zip(opens).map(|(at, opens)| {
        let element = bytes(at).filter(|_| markup).map(|(start, _)| {
            let name = held.data[start + 1..].iter();
            let name = name.take_while(|b| !b.is_ascii_whitespace() && !b"/>".contains(b));
            String::from_utf8_lossy(&name.copied().collect::<Vec<_>>()).into_owned()
        });
        let in_the_text = match (bytes(at), text.inside) {
            (Some((start, end)), Some((a, b))) => a <= start && end <= b,
            _ => true,
        };
        let mut own = object([
            ("element", element.into()),
            ("in_the_text", in_the_text.into()),
            ("opens", opens.into()),
            ("stated_in", place(held, at)),
        ]);
        if with_words {
            own.set("text", text_at(held, at).into());
        }
        own
    });
    let paragraphs = Value::Array(paragraphs.collect());
    let places: Vec<&Place> = text.paragraphs.iter().collect();
    let whole = markup && words_outside(&held.data, text.inside, &places).is_empty();
    answer.set("paragraphs", paragraphs);
    answer.set("every_word_is_in_one", whole.into());
}

fn passage_json(held: &Held, passage: &Passage, confirmed: bool, text: bool) -> Value {
    let basis = match passage.basis {
        Basis::Marked => "publisher_mark",
        Basis::Order => "order",
        Basis::Unclear => "nothing",
    };
    let extent = match passage.extent {
        Extent::Whole => "whole",
        Extent::HoldsOthers => "holds_other_numbers",
        Extent::OpeningOnly => "opening_only",
        Extent::Shortened { .. } => "shortened_element",
        Extent::EndNotCertain => "element_with_uncertain_end",
    };
    let by = match (&passage.at, confirmed) {
        (_, false) => "nothing",
        _ if passage.is_shortened() => {
            "bounds of one element, cut before an element in it that the reader chose"
        }
        (Place::Bytes { .. }, true) => "bounds of one element or object",
        (Place::Page { .. }, true) => "the same words on the page, read by another route",
    };
    let mut answer = object([
        ("numbers", passage.labels.clone().into()),
        ("number_rests_on", basis.into()),
        ("extent", extent.into()),
        ("confirmed_by", by.into()),
        ("stated_in", place(held, &passage.at)),
    ]);
    if let Some(language) = &passage.language {
        answer.set("language", language.value.as_str().into());
        answer.set("language_stated_in", place(held, &language.at));
    }
    let around = passage.language.as_ref().map(|own| &own.value);
    let others = held
        .passages()
        .filter(|other| lies_in(&other.at, &passage.at));
    let others = others.filter_map(|other| other.language.as_ref().map(|own| &own.value));
    let others: BTreeSet<&String> = others.filter(|own| Some(*own) != around).collect();
    if !others.is_empty() {
        let others: Vec<String> = others.into_iter().cloned().collect();
        answer.set("languages_in_it", others.into());
    }
    if !passage.reasons.is_empty() {
        answer.set("reasons", passage.reasons.clone().into());
    }
    // Nothing in the file shows where such a passage ends, so nobody gets its words as a quotation.
    if text && passage.has_certain_end() {
        answer.set("text", text_at(held, &passage.at).into());
    }
    if let Extent::Shortened { element, left_out } = passage.extent {
        let piece = |(start, end)| place(held, &Place::Bytes { start, end });
        answer.set("left_out", piece(left_out));
        answer.set("element", piece(element));
    }
    answer
}

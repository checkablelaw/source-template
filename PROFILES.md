# Documents and links

The core also builds Sources that hold no law: papers, rulings, codes and other documents, or sets of links between them. Nothing in such a Source has a day in force, so no answer says that something was in force.

This is a trial. The contracts below end in `-trial`, they can still change, and no released Engine installs these packages yet.

| `profile` in `Source.toml` | For | Your reader |
| --- | --- | --- |
| left out, or `law` | Laws, by article and day | A description in `Source.toml`, Rust, Python or another language |
| `document` | Documents, by identifier and passage | `[reader.document]` for paired XML files, or Rust |
| `relation` | Links that a publisher serves as one set | `[reader.relation]` for one OData answer or XML file, or Rust |

Any other profile is refused. The rules for laws are the same as without these profiles.

## Try it

You need the same Rust and C linker as for the main example.

```sh
cargo build --release --locked --manifest-path rust/Cargo.toml --examples
cd profiles/document
../../rust/target/release/examples/document check-inputs
../../rust/target/release/examples/document lookup kst-90001-7 1 --text
../../rust/target/release/examples/document build-package /tmp/papers
cd ../relation
../../rust/target/release/examples/relation links ECLI:XX:HC:2031:12
../../rust/target/release/examples/relation build-package /tmp/links
```

`build-package` needs an empty or new folder. It ends with `pin` and the SHA-256 of the package's `source.json`. That file has the size and SHA-256 of every other file, so the pin settles the whole package.

## Make your own Source

Keep the core out of your repository and pin it by commit:

```toml
[dependencies]
checkable-source = { git = "https://github.com/checkablelaw/source-template", rev = "<commit>" }
```

Your repository then holds `Cargo.toml`, `Cargo.lock`, `src/main.rs`, `Source.toml`, `tests/cases.toml` and `inputs/`. A later core is another `rev`: build again and compare the two packages before you keep it.

Your `main.rs` gives the core one function, which gets the bytes of a file and returns its records:

```rust
fn main() -> std::process::ExitCode {
    checkable_source::run(|readers| readers.records = Box::new(|data| Ok(read(data))))
}
```

[`examples/document.rs`](rust/examples/document.rs) and [`examples/relation.rs`](rust/examples/relation.rs) are whole readers. [`record.rs`](rust/src/record.rs) describes every field.

A reader returns one `Record` for a document or a set of links, and one for each row of a publisher's list. Every value is a `Stated`: the value and the place that states it. The core compares the value with the bytes at that place, and refuses the Source when they differ. Leave out what the file doesn't state.

### Places

- In XML and JSON, a place is a start and end in bytes. A passage has to be one whole element or object, or [an element without its last part](#an-element-without-its-last-part).
- In a PDF, a place is one or more boxes on numbered pages, because the words aren't in the file's bytes. The package gives each box in whole tenths of a point. Set `readers.page` to a function that finds the words in a box by another route than your reader, such as recognising the letters in a picture of the page. Without it there's no package.
- A part you saw and couldn't read goes in `unread`. Every answer about that document names it.

### An element without its last part

Some publishers put the heading of the next passage in the last lines of the one before it. For XML, your reader can end the passage before that heading:

```rust
at: Place::Bytes { start: 120, end: 480 },
extent: Extent::Shortened { element: (120, 560), left_out: (480, 560) },
```

The core refuses the Source unless all of this holds:

| Rule | Refused as |
| --- | --- |
| `element` is one whole element | `passage_is_not_one_element` |
| The passage and `left_out` make up `element`, in that order, without a gap or overlap | `parts_are_not_the_element` |
| `left_out` starts where an element inside it starts | `cut_is_not_before_an_element` |
| Both parts have words | `shortened_part_without_words` |
| The file is XML | `shortened_outside_xml` |

That shows that nothing got lost. It doesn't show that the part you left out is a heading: a cut one paragraph too early passes every rule above. Only a case can catch that. `check-inputs` and `build-package` print how many passages are shortened, and a file can have shortened passages that no case is about.

So `lookup` never answers `found` for such a passage, whatever its case says. It answers `end_not_certain`, with one entry in `candidates`: the passage with `"extent": "shortened_element"`, and `left_out` and `element`, all with their places and SHA-256. It leaves out the words, also with `--text`, so nobody takes the cut for a quotation. The bytes of the passage aren't XML you can parse: the end tags are in `left_out`.

### A passage whose end nothing marks

A ruling may print `11.` at the start of a paragraph, with nothing in the markup that shows whether consideration 11 goes on in the next one. Give that paragraph as the place, with `Extent::EndNotCertain`, and say why in `reasons`. `lookup` answers `end_not_certain` with the place, the reasons and never a text, so nobody quotes half a consideration. Without a reason the core refuses it as `uncertain_end_without_reason`.

`reasons` can stand on any passage, such as one whose number may be quoted. Write them in your own words, because every answer repeats them.

When a passage isn't in the language of its file, give its `language`, with the place that says so. When passages inside it have other languages, the core adds them as `languages_in_it`. The `language` of the whole answer is the one of the file, so read these two first.

### Every paragraph

Put every paragraph, heading, cell and note in `Text::paragraphs` when a reader of the document needs all of it, numbered or not:

```sh
../../rust/target/release/examples/document lookup <id> --paragraphs --text
```

The documents in `profiles/document` have no list, so there you get `paragraphs_not_read`. The example reader makes one for a file with `<text paragraphs="all">`.

Each paragraph in the answer has its `element`, its place with a SHA-256, and in `opens` the numbers of the passages that begin there. `in_the_text` is `false` for one that stands beside the text, such as the publisher's summary. A paragraph is one whole element, and its place is certain. That doesn't tell where a numbered passage ends, so `lookup <id> 11` can answer `end_not_certain` while the same paragraph stands in this list with its words.

In XML and HTML, the core refuses a list that isn't the whole text:

| Refused as | When |
| --- | --- |
| `words_outside_every_paragraph` | A letter or digit of the text stands in no paragraph. Name a part you can't read in `unread` |
| `paragraph_without_words` | There's nothing to read in it |
| `paragraph_is_not_one_element` | Its place isn't one whole element |
| `paragraphs_not_in_order` | It stands before the end of the one before it |

When a file has the number in an element of its own beside the paragraph, list that element too. `every_word_is_in_one` is `false` when a part is unread, and in every format but XML and HTML, where the core can't check it. A document without a list answers `paragraphs_not_read`.

`build-package` needs a case with the outcome `paragraphs` for every file that has a list, and otherwise ends in `paragraphs_without_case`. Its `paragraphs` are all the places, as `[[start, end], …]`.

### Dates

Each date has a role, such as `published_on` or `signed_on`. Take `issued_on` when the publisher only says that something was issued, as `DCTERMS.issued` does.

A date is about the whole record, never about one passage. `concluded_on` is the day of the treaty that the publisher files the record under. The printed text can be a later amendment with a day of its own, so don't show `concluded_on` beside a quoted article.

The core reads `2031-03-04`, also with a time behind it, `20310304`, `04-03-2031`, `04.03.2031`, and a day with the whole name of the month in English or Dutch: `4 March 2031` or `4 maart 2031`. It refuses any other form as `date_not_understood`.

### Links

A link has `from`, `kind` and `to`, each in the publisher's own words, and every place that states it. More than one place is fine, such as three rows of a SPARQL answer.

- `resolved` is the identifier you made from the reference. It stands apart from `to`, and it holds the reference's numbers, all of them and in their order.
- When the file spreads a reference over fields, such as `90002` and `B`, `to` is the first and `Resolved::ByFields` has the others. The package lists those in `to_rest`.
- `made_by` says who made the link: the publisher, another publisher, a machine or `not_stated`. A copy of another publisher's link stays a copy and never confirms the original.
- `details` holds what else the file says there about `from` or `to`: the edition of `to` it goes to, the day on which that edition is looked at (`as_known_on`), a date of `from`, or who gave `from`. A link to another edition is another link.
- When two files in one register state the same link, it's one link, and `also_stated_in` has the other places.
- `sets_with_this_id` names each set that was asked for this identifier, with its register and time, also when it holds no link.
- A link is stored in the direction the file states. The way back is marked as derived.
- `no_link_held` never means that there is no link.

## `Source.toml`

`[package]` and `[rights]` are the same as for laws, with `profile = "document"` or `profile = "relation"` in `[package]` and without `language`. Leave out `[reader]` for a reader you compile yourself. The core refuses unknown keys, `in_force`, `coverage` and `shown`.

For a snapshot with one XML file of facts and one of text, describe the two files in the same table. This example reads the identifier from `<meta name="key" content="X"/>` in both files. It takes the kind only from a `type` with `scheme="category"`.

```toml
[reader.document]
metadata = "facts/meta"
embedded = ["paper/meta"]
id = "key"
kind = "type"
scheme = "category"
kinds = ["notice"]
language = "lang"
published_on = "day"
text = ["paper/body"]
other = ["number"]
quoted = ["paper/body/section/quote"]
passage = [{path = "paper/body/section", number = "number"}]
```

The core follows each path from the root. It reads `number` from the passage itself. A section inside `quote` stays in the quotation. An unexpected element in the text file stops the reading of that document, even if it comes after `body`.

To flag a passage for review, add a rule for its exact path:

```toml
[[reader.document.signal]]
path = "paper/body/section"
ordered = [["comes", "into force"]]
```

`ordered` looks for two phrases at word boundaries. It matches “comes into force” and “comes 1 into force”, but not “comes1 into force”. A period, question mark, exclamation mark or ellipsis ends the search for the second phrase, even if the period ends an abbreviation.

`phrases` looks for a continuous string, even inside a word. For example, `phrases = ["force"]` also matches “enforcement”. A footnote number between two words breaks the match for a phrase that spans them.

A rule for a path replaces the shared `phrases` there. `speaks_of_commencement_at` points to the element. It doesn't tell you when the law takes effect.

If a word can span an element, include its name in `other` and in `signal_inline` under `[reader.document]`. With `signal_inline = ["i"]`, both kinds of signal read `fo<i>rc</i>e` as `force`. Other tags separate words, even when two paragraphs touch. Comments and CDATA boundaries never add spaces.

If the metadata sometimes omits the language, set `allow_missing_language = true` in `[reader.document]`. Keep `language` so the core can check it when present. The core names the file with the missing field and uses the version's language without attributing it to the publisher. A conflicting language still stops the build.

For a heading like `<head><name>Sole</name><title>section</title></head>`, give the passage rule `number = "head/nr"` and `unnumbered = { heading = "Sole section", label = "sole" }`. Only a missing `nr` triggers the comparison. The words in the heading's child elements must match in order and case. An empty or repeated `nr` stops the reading.

Use `annex = ["paper/appendix"]` to report an appendix as unread. Use `ignore = ["paper/notes"]` only for material outside the body that you have checked and want to leave out entirely. The core skips the whole subtree. An ignored path cannot overlap `text`, `embedded` or `annex`.

A kind outside `kinds` stops the build. Review the files yourself before sharing them: the list of kinds cannot tell you whether a notice names a person.

### Links in `[reader.relation]`

`format` chooses the form of the file: `"odata"` for a JSON answer or `"xml"`. The core refuses a key of the other form. It reads every set and compares every case before `restore` places a file, and refuses the whole dataset when one of them fails.

This example describes an XML file about one work:

```toml
[reader.relation]
format = "xml"
root = "sheet"
id = "key"
from = "about/number"
unread = [
  { path = "links/own", what = "the days of each link" },
  { path = "changes", what = "the subject of each change" },
]

[[reader.relation.link]]
path = "links/own/{*}/*"
to = "key"
reference = { element = "ref", attribute = "doc", scheme = "kite:", prefix = "kite:c:" }

[[reader.relation.link]]
path = "changes/day/{source}/paper"
to = "id"
fields = { first = "sort", rest = ["year", "number"] }
```

- `root` is the outermost element, and `id` its attribute with the identifier. `from` is the one element that repeats it. The core refuses the file as `not_one_identifier` when either is missing or `from` occurs twice, and as `conflicting_identifiers` when they differ.
- A path starts below the root, and `*` stands for any name. In a link, braces mark the element whose name is the kind of the link. Two links can't describe the same place.
- `to` is the attribute with the other end. With `reference`, each child element whose attribute starts with `scheme` gives a link of its own. After `prefix` it has to name the same work as `to`, up to the first `&`.
- Without `to`, `fields` builds the identifier: the attribute `first` in lower case and the words of each element in `rest`, with hyphens between them.
- `unread` names what a link leaves out, in your own words. Every link needs such a path above it, because the core reads no days or subjects. Any other element, attribute or words outside these paths is reported as `not read` by the core itself, and so is a link without a usable target.

A restored file keeps its name, which ends in `.xml` or `.WTI` for XML and in `.json` for OData. `check source restore --fetch` doesn't download them: use `--from-package`.

For `document`:

- Each `[[documents]]` has an `id`, a `kind`, an optional `edition`, and one or more `[[documents.versions]]`.
- A version has a `language` such as `en` or `en-GB`, of at most 35 characters, an optional `rendition` (`xml`, `html`, `json`, `pdf` or `text`), and `snapshots`, the oldest first. Each snapshot is a list of files.
- `id_given_by` is `this_source` when the publisher gives no identifier.
- `lists` names the publisher's own lists. Put it at the top of the file, above `[package]`. Leave it out when there are none. `inputs/retrieval.toml` is your own record and never counts as the publisher's.
- `[documents.application]` is for a document that says itself when it starts to apply. `first_day` is `"unknown"`, or a list of `{ from = "...", as_written = "...", condition = "..." }` with a day for each group it names. `note` says what isn't settled. It's quoted, and it never answers a question about a day.

For `relation`, each `[[link_sets]]` has an `id`, a `kind` and `snapshots`. With more than one set, each also needs its own `register`: the publisher that serves it. Otherwise the core would name one publisher for another's link. The package gives the `register` of every set, also when there's only one.

In both profiles, leave `url` or `retrieved_at` out of `inputs/retrieval.toml` when nobody recorded it. When no publisher's list gives a digest for a file, `check-inputs` prints `own digest only` with its SHA-256. Compare that with one you noted somewhere else, because whoever changes the file can change its entry too.

## `tests/cases.toml`

A case is an answer you worked out yourself from the publisher's file. `build-package` refuses the Source when the reader gives another one. TOML has no null, so write `false` where the answer has `null`.

In a case about links, each link is `[<other end>, <kind>, <made by>]`. A link with details needs a fourth member that states all of them, such as `[["to", "edition", "2030-01-01"]]`. A wrong edition can stand in the file too, so nothing but a case catches it.

A case with the outcome `end_not_certain`, or one that starts with `found`, can state `extent`: how much of the passage its place covers.

| `extent` | Meaning |
| --- | --- |
| `whole` | The whole passage |
| `opening_only` | The start of it. Nothing in the file marks where the rest ends, and the outcome is `end_not_certain` |
| `holds_other_numbers` | The passage, with numbers in it that don't belong to it |
| `element_with_uncertain_end` | The element it begins in. Nothing shows where it ends, and the outcome is `end_not_certain` |
| `shortened_element` | The passage, without the last part of its element. The outcome is `end_not_certain`, and the case also has `left_out`: the `start`, `end` and `text` of that part |

On a page of a PDF, `extent` is required, because no element shows where a passage ends. In XML and JSON, a case without it expects `whole`. A missing, unknown or different value is refused as `answer_differs_from_case`.

The core only compares the reader's value with yours. It doesn't read the page to see whether a passage goes on, so look at the page yourself and don't copy the value from the reader. `check-inputs` doesn't read the cases.

## The package

| File | What it is |
| --- | --- |
| `source.json` | Contract `checkablelaw.document-manifest/0.1-trial` or `checkablelaw.relation-manifest/0.1-trial`, package name and version, rights, and every other file with its size and SHA-256 |
| `records.json` | Format `checkablelaw.document-index/0.3-trial` or `checkablelaw.relation-index/0.3-trial`: where each file came from, and every record, passage and link with its places |
| `inputs/` | The publisher's files, `retrieval.toml` and `PROVENANCE.md`, byte for byte |

The core reads every file once, checks it and packs those same bytes. From `Source.toml`, `source.json` takes what stands in `[package]`, `[rights]` and `lists`. The documents and links stand in `records.json`. `Source.toml` and `tests/cases.toml` themselves aren't in the package. A check of your own goes in [`readers.inputs`](rust/README.md#check-the-files-yourself-first).

`source.json` keeps `publisher_lists` apart from `own_file_list`. An index is never complete: `passages_complete` and `links_complete` are always `false`.

A text that the publisher took back isn't in the package. Its record stays, with the status and the place that says so.

## Not supported yet

- A reader in Python.
- A description of links in several XML files as one set, or in another form than the two above.
- A passage that is a run of several elements, without one element around it.
- XML with a DOCTYPE.
- HTML that isn't also well-formed XML, apart from `br`, `meta`, `link` and other elements that HTML never closes.
- A document that you know only by its digest, because you may not keep the file.
- The titles of a law, the days on which a link is valid, or what a ruling decided.
- A check of the places in plain text. Such a Source has no package.

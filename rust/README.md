# The core

One program that checks a Source's frozen files, tries its reader and builds its package. Once it's built, it works offline. [The main README](../README.md) takes you through a Source from start to finish. This page is for describing a format, writing a reader and looking up what the core can't do.

Every rule about what a package may say is in the core. A reader only says where the articles are, in whatever language it's written.

| You have | You write |
| --- | --- |
| XML where each article is an element with its number in it | Tables under `[reader]` in `Source.toml` |
| A format that needs code, and you write Rust | A small `main.rs` on top of the core |
| A format that needs code, and you write Python or anything else | A program that prints JSON, named in `Source.toml` |

All three give the same package.

## Install

You need Rust 1.88 or later and a C linker. In the repository's folder:

```sh
cargo build --release --locked --manifest-path rust/Cargo.toml
```

The core uses the crate `toml` and what that needs: `toml_datetime`, `toml_parser`, `serde_spanned` and `winnow`. The first build downloads them. After that, you can add `--offline`.

The program is then `rust/target/release/checkable-source`. It's one file: copy it to a machine with the same operating system and processor, and it runs there without Rust. A program built on Linux needs the same or a newer C library than yours. For one that needs none, run `rustup target add x86_64-unknown-linux-musl` and add `--target x86_64-unknown-linux-musl` to the build.

You need Python only for a reader written in Python: 3.9 or later. With a program that's already built, such a reader needs no Rust and no C linker.

## Describe a format in `Source.toml`

`[reader]` says how to read the files. The example's own [`Source.toml`](../Source.toml) describes Examplia's XML. A key that doesn't exist, or half a description, stops every command. So does text such as `//` or `title;` where the name of an element or attribute belongs.

| Key in `[reader]` | Meaning |
| --- | --- |
| `article_looks_like` | What the number of one article looks like: `9` is digits, `a` is small letters or none, anything else is itself. `["9a", "9:9a"]` allows two shapes. Nothing else can be stated absent. Don't give a shape that fits a range, such as `9-9` when `5-9` means five articles |
| `unit` | `"sibling_elements"` when an article or paragraph can be several elements beside each other. Leave it out when each is one element. [What a second reading does and doesn't show](#what-a-second-reading-does-and-doesnt-show) has the rules |
| `article_span` | The exact sequence of children to quote, followed by one metadata element. Requires `unit = "sibling_elements"` and both XML readings below. |

For `<article><head>1</head><al>Tea.</al><record>2025</record></article>`, put these lines in `[reader]`:

```toml
unit = "sibling_elements"
article_span = { content = ["head", "al"], metadata = "record" }
```

Both readings take the number and status from the article as before. They return the original bytes from `<head>` through `</al>`. The second reading marks the trailing `record` as `no_law` only there. Both require those three direct children in order, with only whitespace around and between them. An extra word or child makes the edition unreadable. Without `article_span`, the reader returns the whole article.

Check that the publisher puts no law inside `record` and no editorial text inside the quoted elements. The names alone cannot prove that. Keep the original file and update the expected bytes and offsets in your cases.

A place is `"@attribute"`, `"element/element"` or `"element/@attribute"`. `in`, `number`, `skip`, `no_law` and the publisher's own words are lists, also with only one item.

### The first reading: `[reader.edition]`

```toml
[reader.edition]
format = "examplia_xml"
root = "act"
article = { element = "article", in = ["act", "chapter"], number = ["@number", "head/number"] }
paragraph = { element = "para", in = ["article"], number = ["@number"] }
status = { attribute = "@status", current = ["valid"], repealed = ["gone", "gone, in part"] }
skip = ["quote"]
other = [{ element = "chapter", in = ["act"] }, { element = "title", in = ["act", "chapter"] }]
```

| Key | Meaning |
| --- | --- |
| `format` | A name, used in `not_<format>` for a file that isn't XML |
| `root` | The file's outermost element |
| `work`, `edition` | The place where the file names its law and edition, counted from the outermost element. Leave a key out when the file doesn't name it |
| `article`, `paragraph` | The `element`, the elements it may stand directly `in`, and the places of its `number`, counted from the element itself. The first place that isn't empty counts |
| `path` | An attribute with a unique path. Without it, the path is made from the numbers |
| `status` | The `attribute` with the publisher's marks, and the publisher's own words for `current`, `not_yet_in_force` and `repealed`. Give every word that occurs, because a file with another one isn't read. Leave `status` out when the file marks nothing: [the status](../README.md#the-status-of-an-article) of everything is then `unknown` |
| `skip` | Elements to pass over, such as quoted law |
| `other` | Every other element that may occur, with the ones it may stand in, or `"any"` |

List the elements in `other` when you can. With `other = "any"`, the first reading says nothing about an element the publisher adds later.

### The second reading: `[reader.second]`

This table describes the format again, for [separate code](../README.md#read-each-file-twice).

| Key | Meaning |
| --- | --- |
| `article`, `paragraph` | The `element` and its `number`. A place is here `"@attribute"` or the name of the first element inside |
| `status` | The marks, with the same keys as in `[reader.edition]` |
| `no_law` | Elements nobody could ask about, such as a title, and an element that only holds an article's or paragraph's number. Each name has to occur in a file your reader can read |
| `skip` | Elements whose articles belong to another text |

### The publisher's list: `[reader.list]`

This table only works for a list about one law, named once outside the rows. For a list that names the law in each row, name a program or write that reader in Rust.

| Key | Meaning |
| --- | --- |
| `row` | The `element` of a row, and the outermost element that it stands `in` |
| `work` | The place of the law, counted from the outermost element |
| `edition`, `from`, `until`, `file`, `address`, `sha512` | The places of what the row says, counted from the row. Leave out what the list doesn't have. `edition` and `from` have to be there |
| `withdrawn` | Where the row says whether the publisher took the edition back, and the publisher's own words for yes and no: `{ at = "@withdrawn", yes = ["yes"], no = ["no"] }`. Leave it out when the list has no such mark. A row with another word isn't read |
| `other` | As in `[reader.edition]` |

### Programs: `[reader.programs]`

`edition`, `list`, `parts` and `digests` each name [a program that reads instead](#write-a-reader-in-python-or-another-language). `inputs` names [a check of your own](#a-check-of-your-own-as-a-program). Each is a list of words, so a word can have a space in it: `["python3", "my reader.py"]`.

## Write a reader in Rust

[`examples/own_reader.rs`](examples/own_reader.rs) reads the same example by code. Copy it over `src/main.rs`, change `read` and `read_publisher_list`, and build again. `run` hands it each file's bytes and does everything else. You can replace one reading and leave the others to `Source.toml`. Keep `[reader]` with `article_looks_like` there in any case, because a law without `[reader]` is refused.

An existing reader crate fits behind it the same way: turn its units into `Unit` and return them.

### Check the files yourself first

A Source can have a check of its own, such as comparing the files with the publisher's catalogue. Set it as `readers.inputs`, and not in `main` before `run`:

```rust
run(|readers| {
    readers.inputs = Some(Box::new(|inputs| {
        let catalogue = inputs.get("inputs/catalogue.xml").ok_or("the catalogue isn't there")?;
        my_check(catalogue, inputs)
    }));
    readers.edition = Box::new(|data| Ok(read(data)));
})
```

The core reads each file once when a command starts, and calls this check before its own. `inputs.get(path)` gives the bytes that the core then checks, reads and packs. `inputs.paths()` names them: `Source.toml`, `tests/cases.toml`, `outline.json`, `inputs/retrieval.toml`, `inputs/PROVENANCE.md` and every file recorded in `inputs/`. When the check gives an error, the command stops and nothing is written. `read` doesn't call it, because it prints one file without any check.

Take every file from `inputs`. A check that opens the file on disk looks at other bytes than the ones in the package when the file changes in between. Give a program that has to look at a file its bytes on standard input, for the same reason.

When a command of your own has to read a file that isn't in `inputs`, such as a download, use `checkable_source::read_file(folder, "items/1")`. It gives the bytes of a regular file below `folder`. It refuses a link or a named pipe as `not_a_regular_file`, without waiting, and a path that leaves the folder as `not_below_the_folder`.

## Write a reader in Python, or another language

A law has to be [XML](../README.md#xml-pdf-and-other-formats), whatever reads it. Name a program in `[reader.programs]`. It replaces the description of that one reading, so remove `[reader.edition]`, `[reader.list]` or `[reader.second]`:

```toml
[reader]
article_looks_like = ["9a"]

[reader.programs]
edition = ["python3", "python/python_reader.py"]
list = ["python3", "python/python_reader.py"]
parts = ["python3", "python/python_reader.py"]
```

The core runs the program in the Source's folder with `edition`, `list`, `parts` or `digests` as last argument, and the file on standard input. It reads one JSON object from standard output. Every field below is required unless it says otherwise, and one that isn't listed is refused.

`edition` gives `{"work": ..., "edition": ..., "units": [...]}`, with `null` for a law or edition the file doesn't name. A unit is:

```json
{"article": "2", "paragraph": "1", "path": "/Article2/Para1", "parents": ["Article2"], "start": 450, "end": 516, "status": "current"}
```

`status` is `current`, `not_yet_in_force`, `repealed` or `unknown`. [The status of an article](../README.md#the-status-of-an-article) says when to use which.

### Days, references and other texts

A reader that finds more in the file can return it. All of this is optional, and `[reader.edition]` can't describe it. But as soon as an `edition` answer has any of it, every article, paragraph and text needs both days fields:

| Field | On | Meaning |
| --- | --- | --- |
| `effective_from` | Unit and text | The first day of this text as the file states it, `null` when the file states none, or `"unknown"` when your reader can't tell |
| `retroactive_amendments` | Unit and text | The changes the file says reach back to an earlier day, `[]` when it prints none, or `"unknown"` |
| `headings` | Unit | The headings above it, from the outside in: `{"kind": "chapter", "label": "Chapter", "number": "2", "title": null}` |
| `references` | Unit | What it refers to: `{"work": "<law>", "jci": "<Juriconnect address>"}`. The Engine finds the other end only for Dutch addresses that start with `jci1.3:c:` |

A change that reaches back has these fields, and every place in it lies between its own `start` and `end`:

```json
{"back_to": "2026-01-01", "dates": [{"date": "2026-01-01", "scope": null, "start": 610, "end": 650}], "notices": [], "editorial": [], "paragraphs": [{"number": "2", "start": 660, "end": 700}], "start": 600, "end": 710}
```

Next to `units`, `texts` lists the texts outside the articles, such as a preamble or an annex. `kind` is optional:

```json
{"kind": "preamble", "path": "/Preamble", "start": 120, "end": 380, "status": "current", "effective_from": "2024-01-01", "retroactive_amendments": []}
```

The index then says `texts_complete`: `true` only when the second reading leaves no words outside the articles, these texts and the parts with `no_law`. Words in an attribute don't count, so state a text that has them there. That says nothing about the articles: [when an index is complete](#when-an-index-is-complete) has other rules.

`check-inputs` compares `effective_from` with the first day in `in_force`. A change that reaches back counts from its `back_to`. When `retroactive_amendments` is `"unknown"`, or a `back_to` is `null`, the text counts as one without a day.

- When every article and paragraph starts later, the edition is refused as `edition_begins_before_its_text`. Those that are `not_yet_in_force` don't count here.
- When only some articles, paragraphs or `texts` start later, the line `text starts after its edition began` names them. That can be right, for instance for a paragraph added during the edition. A lookup still gives the text from the edition's first day. One that's `not_yet_in_force` is only named when no article or paragraph is in force yet.

When the file states one first day for the whole law or edition, return that day for each article and paragraph. Return `"unknown"` when a day in the file may mean something else, such as the day of signature or the day a change reaches back to. A name of an edition that looks like a day isn't a first day.

No second reading confirms these fields. `check-inputs` prints `only your reader states this` with the counts, so compare those with the file. A `found` case can give `effective_from` and `retroactive_amendments` too, and `build-package` then compares them. TOML has no null, so write `false` in a case where the answer has `null`: `effective_from = false`.

`list` gives `{"rows": [...]}`. `until` may be left out, and `file` and `sha512` may be `null`. When the row states the full address of the file or its archive, add it as `address`, as the list writes it. Leave it out when you worked it out yourself. When the row says whether the publisher took the edition back, add `withdrawn` as `true` or `false`. Never work it out from what the list lacks:

```json
{"work": "EX-LANTERN", "edition": "2024-01-01", "in_force": {"from": "2024-01-01", "until": "2024-12-31"}, "file": "EX-LANTERN_2024-01-01.xml", "sha512": null}
```

`parts` gives `{"parts": [...]}`, or `{"parts": null}` without a second route for the file:

```json
{"start": 450, "end": 516, "article": "2", "paragraph": "1", "no_law": false, "status": "current"}
```

Work out `status` here by the second route too. For a part that's no article or paragraph, write `unknown`.

`digests` is only for a publisher with a [`digest_list`](../README.md#digests-in-a-list-of-their-own). It gives `{"rows": [...]}`, with one row for each file and its SHA-512 in 128 lowercase hex digits:

```json
{"file": "EX-LANTERN_2024-01-01.xml", "sha512": "<128 hex digits>"}
```

In Rust, set `readers.digests`.

A file that can't be read gives `{"unreadable": {"reason": "...", "at": 0}}` for `edition`, `list` and `digests`.

`checkable-source read edition <file>`, `read list <file>` and `read parts <file>` print what the tables under `[reader]` describe in this form, so you can compare your program with a table before you remove it. The file can be anywhere, but not a link or a named pipe. Without `<file>`, they read standard input.

The folder [`python/`](../python) reads the example this way. [`python_reader.py`](../python/python_reader.py) turns what `reader.py` and `witness.py` return into JSON and checks nothing. To try it, copy `python/Source.toml` over `Source.toml`.

### A check of your own as a program

Name a program as `inputs` in `[reader.programs]` to check your files, for instance against the publisher's catalogue. For `check-inputs`, `lookup` and `build-package`, the core runs it in the Source's folder with `inputs` as last argument, before its own checks.

On standard input it gets every file that the core checks and packs, in the order of their paths. Each file is one line with its number of bytes, a tab and its path, followed by exactly that many bytes. The next file starts right after them. Take every file from there, because the one on disk can have changed since.

It prints one of these two answers:

```json
{"accepted": true}
```

```json
{"refused": "Source.toml names another language than the catalogue"}
```

Write the reason on one line, without the publisher's text. Any other answer stops the command, and so does a program that fails or can't start.

`accepted` switches none of the core's checks off. It also proves nothing about your rights or about who published a file, because you wrote the program. `check-inputs` and `build-package` then print `own check, not reviewed`, with the command. A Source without a check of its own gets the line `no check of its own`.

## Check `Source.toml` by itself

`manifest` checks everything that `Source.toml` says by itself. It reads no other file and runs no program, so a program that isn't built yet is fine:

```sh
rust/target/release/checkable-source manifest
```

It prints one line of JSON, spread over more lines here:

```json
{
  "format": 1,
  "workspace": false,
  "packages": [
    {
      "path": ".",
      "jurisdiction": "xx",
      "name": "examplia",
      "version": "0.1.0",
      "profile": "law",
      "language": "en",
      "register": "EXAMPLIA",
      "rights": {
        "retain": "permitted",
        "redistribute": "permitted",
        "attribution": "permitted",
        "evidence": "complete",
        "attribution_text": null
      },
      "reader": "described",
      "programs": []
    }
  ]
}
```

- With [several packages in one repository](../README.md#several-packages-in-one-repository), run it in the root. It also checks the `Source.toml` of every member, and `packages` has them in the order of `members`.
- `evidence` is `complete`, `missing`, or `incomplete` when an item lacks its statement, source or day. `manifest` doesn't see whether `inputs/PROVENANCE.md` repeats `attribution_text`, and `check-inputs` does.
- `reader` is `described`, `programs`, or `own_build` for [documents and links](../PROFILES.md). The list `programs` has the `use` and the `command` of each program.

| Exit code | Meaning |
| --- | --- |
| 0 | Every `Source.toml` is right |
| 1 | One is wrong. Standard output stays empty. Standard error has a code, the file or member, and the reason, with tabs in between. The file has a line number when one place is wrong |
| 2 | The command itself is wrong |

`manifest --stdin` reads one `Source.toml` from standard input and touches no file. A mistake then stands on standard output too, also with exit code 1 and without any text from the input:

```json
{"format": 1, "errors": [{"code": "unknown_key", "line": 7, "field": "package"}]}
```

`line` and `field` can be `null`. Both forms stop at the first 100 mistakes.

| Code | Meaning |
| --- | --- |
| `too_large` | The file is over 4 MiB |
| `not_utf8`, `malformed_toml` | The file can't be read |
| `unknown_key` | `field` is the table with a key that doesn't exist, `null` outside any table |
| `wrong_type` | `field` is the key with another kind of value |
| `wrong_package`, `wrong_rights`, `wrong_reader` | Something in `[package]`, `[rights]` or `[reader]` |
| `wrong_contents` | Something in `works`, `documents`, `link_sets` or `lists` |
| `workspace_root` | Only with `--stdin`: it's the root of a workspace, and the members can't be seen |
| `wrong_member` | Only without `--stdin`: a member isn't there, stands there twice, lies outside the root, is a workspace itself, lies inside another member, or has the jurisdiction and name of another |
| `missing_file` | Only without `--stdin`: there's no `Source.toml` in this folder |
| `wrong_name` | Only without `--stdin`: the file is called `source.toml`, or another spelling of `Source.toml` |
| `former_file` | Only without `--stdin`: a file of [an older core](../README.md#move-from-an-older-core) stands beside `Source.toml` |

## What a second reading does and doesn't show

`build-package` refuses a file that was read once. The core's second reading is separate code: it walks over the tags without the parser or the mapping of the first, and it has its own table, `[reader.second]`. Every article and paragraph must have the same number, start, end and status in both, and the second must account for the whole file.

That catches a slip in one of the two. It doesn't catch a mistake both make:

- You write both descriptions. When you misread the format, both are wrong in the same way.
- When the programs for `edition` and `parts` use the same function, the core can't see it. `check-inputs` and `lookup` name who made the second reading.

A unit has to be one whole element, even without a second reading. To get a wrong place past that, both readings and your own cases have to agree on another whole element.

Some publishers put no element around a section: a heading and its paragraphs just follow each other, as in `<p>1 Tea</p><p>Tea is hot.</p>`. Set `unit = "sibling_elements"` in `[reader]` for those. A unit is then one or more whole elements with the same parent, and only blanks and comments between them. Loose text, an XML instruction or a cut-off element in between is refused as `unit_is_not_whole_siblings`.

This check is weaker than the one for a single element. A section that misses its last paragraph, or takes in the next heading, is still a run of whole elements. Only the second reading and your cases can catch that, so let the second reading find the end by another route, such as the publisher's table of contents. `[reader.edition]` can't describe such a section, so it needs a reader in code or a program.

### Raised numbers such as 3¹

Some registers put article 3¹ between 3 and 4. When both readings drop the raised 1, or when the file has article 3¹ inside the element of article 3, a question about article 3(1) can get the text of article 3¹(1).

`build-package` looks at the text of each article outside its numbered paragraphs. It refuses with `raised_number_without_case` when that has the article's own number with a raised one behind it. That's `3¹`, or `3<sup>1</sup>` with any element name, also in CDATA or escaped, inside an article your reader calls 3 or 31. The message names the paragraph that comes next. When that paragraph belongs to another article, let your reader refuse the file, or give the other article its own number. When the text only refers to article 3¹, add a `found` case for the named paragraph. The core never changes a number itself. `check-inputs` and `lookup` don't make this check.

It doesn't see:

- a raised number that's only in an attribute, as in `<nr raised="1">3</nr>`. `[reader.edition]` can't read such a number either, so write a reader in code
- a letter, such as a heading `3a` inside article 3
- a number in words, or one split another way, such as `3 (1)`

A case only settles it when you wrote it from the publisher's file. One that you copy from your reader's answer repeats the mistake.

## When an absence counts

`absent_in_edition` needs a [complete index](#when-an-index-is-complete), or an entry in `outline.json`, a second reading, and no place left where the article or paragraph could be. Otherwise the answer is `not_indexed`, in `lookup` and in the package, and `check-inputs` names the places.

A label counts as one article or paragraph when it's one number with its letters: `8`, `8.`, `(8)`, `8a`, `8 A`, `8 bis`, and for a paragraph also `1.2`, `1(a)`, `2°` and `§ 2`. These stay open:

- several numbers or a range: `7 and 8`, `5-9`, `(2)(3)`, `2t4`
- a range without an end: `5-`, `5 ff.`, `2 e.v.`, `5 vlg.`
- a number followed by a loose `f`, `v` or `s`: `5 f.`, `2 v.`
- two numbers with a colon as a paragraph: `2:4`
- a number in words, or a paragraph's label with letters or digits other than a to z and 0 to 9: `三`, `Ⅲ`, `γ`
- a Roman numeral, for the paragraph with that number: `ii` keeps paragraph 2 open
- the same number in another spelling, or a piece of it: `3rd`, `3ª`, `3me`, `3o` and `3(a)` keep paragraph 3 open

When your reader finds article 3 twice, no longer number that starts with 3 counts as absent, such as 3a, 31 or 3¹. One of the two can be that article, with the rest of its number lost.

`3d` counts as paragraph 3d. Where a publisher means the third paragraph by it, don't state paragraph 3 absent.

A label such as `77ff` can be article 77ff, or article 77 and the ones after it. The core takes it as one article only when the file counts on to it: the article just before it has to be `77ee` or `77fe`. A lone `77ff` stays open, and so does `77 ff.` everywhere.

In titles and other parts without law, the core finds the number itself, in any capitals and with or without a space before its letter. It also finds a range such as `5-9`, `5 to 9` or `3:10-3:18`, and an open one such as `5 ff.`. Tags in between don't hide any of these, so `<b>7</b>a` is 7a. Two things look like a range and aren't, although each number in them still counts:

- a day written as `01-07-2012` or `2012-07-01`, also when it fills an element of its own right after another one, as in `<nr>800</nr><day>18-12-2091</day>`
- an attribute's value of one or two letters, a number and a dash, as in `code="m1-251"`; `5-9` and `Articles 5-9` in an attribute do count as a range

The core doesn't find:

- numbers in words or Roman numerals: `Articles five to nine`, `Articles V-IX`
- a range that starts with a word: `from Article 5`
- words that aren't in `RANGES` or `ONWARDS` in [`src/absence.rs`](src/absence.rs)
- a number with another mark in it: `7-a` for 7a, or `L. 121-1` for L121-1

It doesn't search the text of an article that has its own number, because an article that mentions another isn't that other. So a sentence like `Articles 5-9 have lapsed` inside article 1 doesn't keep article 7 open. Nor does a reference to an annex whose file isn't in `inputs/`.

No check knows whether a reason in a mention is true, or whether a part you called `no_law` has no law. `check-inputs` and `build-package` therefore print two lines with the bytes to read. `absence rests on your reasons` names every mention. `absence rests on parts without law` names every part without law that holds text, and every such element with an attribute. It leaves these out, so read them yourself:

- a comment, or an XML instruction such as `<?law Article seven?>`
- text in an attribute of an opening tag that is a part of its own

In a large law, `absence not proven` can name thousands of places in one line.

### When an index is complete

An index says `complete: true` when it lists every article of the edition and every numbered paragraph. `lookup` can then answer `absent_in_edition` even when `check-inputs` says the entry in `outline.json` alone doesn't prove absence.

To include a schedule outside the articles, put `texts = [{ element = "schedule", in = ["act"] }]` in `[reader.edition]`. Set `path` to the attribute that identifies each article, paragraph and schedule, for example `"@id"`. With `check_coverage = true` in `[reader.second]`, the index records each matching schedule's path, status and byte range in `texts`. A schedule under a different parent does not match. Check `complete` in each built index: a successful build can still leave text unaccounted for.

With `check_coverage = true`, you can also describe `effective_from`, `retroactive_amendments`, `headings` and `references` in `[reader.edition]`. For example, `effective_from = { attribute = "since", paragraphs = "same_status_article" }` lets a paragraph inherit its article's first day if their status matches. Without a rule for retroactive changes, or when the file lacks the metadata element that rule names, the index records `unknown`. Check [these fields](#days-references-and-other-texts) against the file yourself. The second reading doesn't confirm them.

The core checks each edition separately. For a complete index, all of these must hold:

- Both readings found the same articles and paragraphs. If both run programs, they must use different commands.
- Every other piece of the file is a text your reader states, or a part that the second reading calls `no_law`. No recorded file is outside every edition.
- Each label stands for one article or paragraph, and none is there twice. An article's label looks exactly like a shape in `article_looks_like`. A paragraph's label is a number, with or without small letters behind it: `2` or `2a`, and not `(2)`, `2.`, `02`, `2(a)`, `2o` or `ii`.
- No other element has the name that an article or paragraph has in this file, whatever its capitals or prefix. When both readings skip an article, or call it `no_law`, its name still shows it.
- An article with paragraphs has no words or elements beside them, except in parts with `no_law`. Such words or elements can be a paragraph under another name, such as a formula in an image. An empty element without attributes, such as `<br/>`, may stay, and so may an element around the paragraphs. That one can have an `id`, `eId`, `wId`, `GUID`, `class`, `lang` or `xmlns`, whatever their capitals or prefix, and no other attribute, because another can hold the text or the image of a paragraph: `<item text="Gone."><para n="3">...</para></item>`, or a `style` with `url(two.png)`. A heading can consist of several parts, if together they cover all of it. An element with words that has a part of its own only counts for itself, not for the element around it. So with `num` in the `no_law` of `[reader.second]`, `<item text="Gone."><num>2</num></item>` still leaves the edition incomplete. An element without words, such as an image, has to be in a part that is a whole element. Otherwise nobody sees it among the tags.
- Between the first and the last tag of the file, no XML instruction and no comment with a letter or digit stands outside a paragraph, an article without paragraphs, a text your reader states, or a whole element with `no_law`. An instruction such as `<?include two.xml?>` can bring in an article, and a comment can hold one. An instruction that only marks a page counts too, because the core can't tell the two apart. A publisher who puts those between articles or paragraphs, as EU consolidations in Formex can, gets no complete index.

[`hidden_law_cases.json`](src/tests/hidden_law_cases.json) has laws that break the last two rules, and laws beside them that don't.

`check-inputs` prints `complete` or `not complete` for each edition, with the first reason and its place. An amendment that quotes an article in the publisher's own notes also keeps an edition from being complete. State what's absent in `outline.json` then.

A complete index only answers a question that is written the way its own labels are. These give `not_indexed`:

- another spelling, such as article `01`, `8A` or `Article 8`, or paragraph `(2)`, `2e` or `2nd`
- a paragraph of an article for which the index lists none, because that article can have paragraphs without a number, or under another name

A lookup first looks for the exact label, and then in the index's own list of absences. Only after both does it use this rule:

1. Take the labels to compare with. For a paragraph of an article that the index lists, those are the paragraphs of that article. For any other question, those are the articles, and the question is the article.
2. One of them has to have the same form as the question. The form is the label with `9` for each run of the digits 0 to 9 and the letters a to z right behind it, or `09` when the run starts with a zero. Every other character stays. So `8a` and `12` are both `9`, `(8)` is `(9)` and `8A` is `9A`.
3. None of them may have the same pieces as the question. The pieces are the runs of digits and the runs of letters, in lower case and without leading zeros. Every character except 0 to 9 with Unicode's property `Alphabetic`, or in its categories for numbers (`Nd`, `Nl` and `No`), counts as a letter, so `²`, `º` and `ⓐ` do too. Other marks and spaces only separate the runs. Leave out a run of letters when the last piece you kept is a number and the run is one of these ordinals: `e`, `de`, `ste`, `er`, `re`, `ère`, `ere`, `st`, `nd`, `nde`, `rd`, `th`, `me`, `eme`, `ème`, `ieme`, `ième`, `o`, `ro`, `do`, `to`, `mo`, `vo`, `no`, `te`, `º`, `ª`, `ᵉ` or `ᵉʳ`. So `1er`, `1º`, `1st er` and `01` are all 1, and `L. 1-12` isn't `L. 11-2`.
4. When both hold, the answer is `absent_in_edition`. Otherwise it's `not_indexed`.

The Engine has to follow the same rule, because the index can't enforce it. [`absence_questions.json`](src/tests/absence_questions.json) has labels, questions and answers to test it with.

The core misses these:

- an article under a name that no article or paragraph has, when both readings call it `no_law` or your reader calls it a text
- an article or paragraph written inside the element of another one, such as a heading `Article 2` in the middle of article 1, unless it stands beside paragraphs of article 1 and outside `no_law`
- a paragraph of which only the number is left, such as `<num>2</num>` with `num` in `no_law`
- an article outside the others with its text in an attribute, such as `<section text="Gone."><title>Article 2</title></section>` with `title` in `no_law`
- a tag that your own second reading calls `no_law`, such as `<item text="Gone.">`. Only return the tags of headings that way, and those of the article or paragraph itself
- an article whose heading covers more than its number, such as article 5 under `Articles 5 to 9`
- an article or paragraph in an attribute on the tag of another article or paragraph, or on an element around the articles, such as `<article n="2" next="3. Gone.">`
- an article or paragraph in a comment, or brought in by an instruction, before the first or after the last tag of the file, or inside a paragraph, an article without paragraphs, a text or a whole element with `no_law`
- a letter that a publisher uses for an ordinal and that isn't in the list above, such as `1d` for the first paragraph
- two commands that run the same code

A heading that only mentions an article doesn't count against an index, and neither does a text outside the articles, such as an annex with numbers of its own. The Engine tells readers about those texts in `unserved_texts`.

## Limits

- A description in `[reader]` can't work out a number, for instance `71b` from `071B`. That needs a reader in code.
- It reads one kind of article element and one kind of paragraph element. The BWB's `enig-artikel` and a paragraph outside an article need code too.
- `status` takes one attribute, on the article or paragraph itself or on an element around it. A publisher that marks repealed text in another way, such as with an element of its own or a date, needs a reader in code. The core can't see a mark you didn't describe when it's in another place.
- A misspelt attribute in one of the two `status` tables is refused as `status_differs_from_second_reading`. With the same mistake in both, everything is `unknown`, and only your cases, your outline and the `status` lines of `check-inputs` show it: `all 5 unknown`.
- A paragraph can have another status than its article. Article 2 can be `current` while article 2(2) is `repealed`, so look at the paragraphs too.
- `check-inputs` and `build-package` show a line break in a value from your files or reader as `\n`, and a backslash as `\\`. Every other control character and line separator gets an escape too, so a value never starts a line of its own. The package keeps each value as it is.
- When you misread what a mark means, both readings are wrong in the same way. Add a case for every mark the publisher uses, in every edition that has it.
- A wrong name in the `no_law` of `[reader.second]` that does occur in a file isn't refused. With `["title", "annex"]`, an article that stands in an annex can be stated absent. The annex is then among the places in `absence rests on parts without law`, by its bytes and not by its name.
- XML has to be UTF-8, with ASCII names and without a DOCTYPE.
- In the BWB register, `status` of an article or paragraph can't be `unknown`, because the BWB marks each article. [When a BWB text has no status](../README.md#when-a-bwb-text-has-no-status) says what to do then.
- A preamble outside the articles can keep an edition [incomplete](#when-an-index-is-complete). Include it in `texts` if it has a path of its own.
- An edition is one file. A publisher that spreads an edition over more files leaves the others in no edition, and each absence then needs a mention of them.
- Two editions in force and shown on the same days are refused. [Editions without an end date](../README.md#editions-without-an-end-date) says what to do with a publisher such as CELLAR.
- In a large law, stating an absence can take hundreds of mentions, because each piece of text in an article without paragraphs is a place to read. The answer then stays `not_indexed`.
- A reader's program runs with your rights. Only run one you trust. To shut it in, set `CHECKABLE_RUN_WITH` to the full path of a program of yours: the core then starts that one, with the whole command as its arguments. The maker of the Source chose those arguments, so don't let your program read them as its own options.

## Test the core

```sh
cd rust
cargo test --locked --offline
cargo build --release --locked --offline --bins --examples
cd ..
rust/target/release/checkable-source build-package /tmp/by-description
rust/target/release/examples/own_reader build-package /tmp/by-code
diff -r /tmp/by-description /tmp/by-code
```

`python3 rust/compare_readers.py` sends 6,000 damaged copies of the example's files to the description in `Source.toml`, `own_reader` and the reader in `python/`. It exits with 1 when two of them read the same file differently. It needs the build with `--examples` above.

[`THIRD-PARTY-LICENSES.txt`](THIRD-PARTY-LICENSES.txt) has the licence texts of everything in a released core. `python3 rust/licences.py --check` fails when it's out of date, and the same command without `--check` writes it again. Both need Rust 1.88.0 with the component `rust-src` and the targets `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`.

A crate can leave out a notice that its own repository has. [`notices/upstream.json`](notices/upstream.json) lists the repository, commit and licence files checked for each crate, and the texts added from there. When you change a crate's version, check its repository again and update that list: until you do, both commands fail.

## Package a source-core release

1. Put `Source.lock`, both Linux musl binaries, `LICENSE`, `NOTICE` and `THIRD-PARTY-LICENSES.txt` in `prepared/`.
2. In a trusted clone of `checkablelaw/actions` at `../actions`, find the reviewed commit that added this exact lock as `source-check/cores/<version>.lock`. Set `ACTIONS_COMMIT` to its full SHA. Keep its parent in the clone.
3. From the root of `source-template`, run this with GNU tar and a new output directory:

```sh
cargo +1.88.0 run --locked --manifest-path rust/Cargo.toml --example package_release -- \
  prepared ../actions "$ACTIONS_COMMIT" dist
```

The command checks both binaries against the lock and reads the lock and official caller from the Actions commit. It writes `dist/source-core-<version>.tar.gz` and the individual assets in `dist/source-core-<version>/`. Both contain `source-check.toml` beside `Source.lock`. The CLI uses that file to pair the workflow with the lock. The command publishes nothing.

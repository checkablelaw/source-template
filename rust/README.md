# The core

One program that checks a Source's frozen files, tries its reader and builds its package. It works offline and has no dependencies. [The main README](../README.md) takes you through a Source from start to finish. This page is for describing a format, writing a reader and looking up what the core can't do.

Every rule about what a package may say is in the core. A reader only says where the articles are, in whatever language it's written.

| You have | You write |
| --- | --- |
| XML where each article is an element with its number in it | Lines in `reader.conf` |
| A format that needs code, and you write Rust | A small `main.rs` on top of the core |
| A format that needs code, and you write Python or anything else | A program that prints JSON, named in `reader.conf` |

All three give the same package.

## Install

You need Rust 1.88 or later and a C linker. In the repository's folder:

```sh
cargo build --release --locked --offline --manifest-path rust/Cargo.toml
```

The program is then `rust/target/release/checkable-source`. It's one file: copy it to a machine with the same operating system and processor, and it runs there without Rust. There is no download yet. A program built on Linux needs the same or a newer C library than yours. For one that needs none, run `rustup target add x86_64-unknown-linux-musl` and add `--target x86_64-unknown-linux-musl` to the build.

You need Python only for a reader written in Python: 3.9 or later. With a program that's already built, such a reader needs no Rust and no C linker.

## Describe a format in `reader.conf`

Each line is `key = value`. A comment starts with `#` and has a line of its own. The example's own [`reader.conf`](../reader.conf) describes Examplia's XML. A key that doesn't exist, or half a description, stops every command. So does text such as `//` or `title;` where the name of an element or attribute belongs.

| Key | Meaning |
| --- | --- |
| `format` | A name, used in `not_<format>` for a file that isn't XML |
| `root` | The file's outermost element |
| `work`, `edition` | Where the file names its law and edition. Leave a line out when it doesn't |
| `article`, `paragraph` | The element, and the elements it may stand directly in: `para in article` |
| `article.number`, `paragraph.number` | Where the number is. `a \| b` takes the first that isn't empty |
| `path` | An attribute with a unique path. Without it, the path is made from the numbers |
| `status` | The attribute with the publisher's marks, such as `@status`. Leave it out when the file marks nothing: [the status](../README.md#the-status-of-an-article) of everything is then `unknown` |
| `status.current`, `status.not_yet_in_force`, `status.repealed` | The publisher's own words for each, with `\|` between them: `gone \| gone, in part`. Write them as the file does, without quotes. Give every word that occurs, because a file with another one isn't read |
| `skip` | Elements to pass over, such as quoted law |
| `other` | Every other element that may occur, as `title in act`, or `any` |
| `list.withdrawn`, `list.withdrawn.yes`, `list.withdrawn.no` | Where a row of the list says whether the publisher took the edition back, and its own words for yes and no, with `\|` between them. Leave all three out when the list has no such mark. A row with another word isn't read |
| `list.row`, `list.work`, `list.edition`, `list.from`, `list.until`, `list.file`, `list.address`, `list.sha512`, `list.other` | The same for the publisher's list of editions. This only works for a list about one law, named once outside the rows. For a list that names the law in each row, name a program in `list.program` or write that reader in Rust |
| `second.article`, `second.article.number`, `second.paragraph`, `second.paragraph.number` | The second reading, described again |
| `second.status`, `second.status.current`, `second.status.not_yet_in_force`, `second.status.repealed` | The marks, described again |
| `second.no_law` | Elements nobody could ask about, such as a title, and an element that only holds an article's or paragraph's number. Each name has to occur in a file your reader can read |
| `second.skip` | Elements whose articles belong to another text |
| `article.looks_like` | What the number of one article looks like: `9` is digits, `a` is small letters or none, anything else is itself. `9a \| 9:9a` allows two shapes. Nothing else can be stated absent. Don't give a shape that fits a range, such as `9-9` when `5-9` means five articles |
| `unit` | `sibling_elements` when an article or paragraph can be several elements beside each other. Leave the line out when each is one element. [What a second reading does and doesn't show](#what-a-second-reading-does-and-doesnt-show) has the rules |

A place is `@attribute`, `element/element` or `element/@attribute`. An article's or paragraph's number is counted from its own element, and what a row of the list says from that row. `work`, `edition` and `list.work` are counted from the file's outermost element. In `second.` lines a place is `@attribute` or the name of the first element inside.

Put a space between names, as in `article = article in act chapter` or `second.no_law = title note`. In `other` and `list.other`, each element comes with its own parents, so put a comma before the next element: `title in act, note in article para`.

List the elements in `other` when you can. With `other = any`, the first reading says nothing about an element the publisher adds later.

## Write a reader in Rust

[`examples/own_reader.rs`](examples/own_reader.rs) reads the same example by code. Copy it over `src/main.rs`, change `read` and `read_publisher_list`, and build again. `run` hands it each file's bytes and does everything else. You can replace one reading and leave the others to `reader.conf`.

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

The core reads each file once when a command starts, and calls this check before its own. `inputs.get(path)` gives the bytes that the core then checks, reads and packs. `inputs.paths()` names them: `facts.json`, `cases.json`, `outline.json`, `reader.conf`, and what is recorded in `inputs/`. When the check gives an error, the command stops and nothing is written. `read` doesn't call it, because it prints one file without any check.

Take every file from `inputs`. A check that opens the file on disk looks at other bytes than the ones in the package when the file changes in between. Give a program that has to look at a file its bytes on standard input, for the same reason.

When a command of your own has to read a file that isn't in `inputs`, such as a download, use `checkable_source::read_file(folder, "items/1")`. It gives the bytes of a regular file below `folder`. It refuses a link or a named pipe as `not_a_regular_file`, without waiting, and a path that leaves the folder as `not_below_the_folder`.

## Write a reader in Python, or another language

Name a program in `reader.conf`. It replaces the description of that one reading, so remove those lines:

```text
edition.program = python3 python/python_reader.py
list.program = python3 python/python_reader.py
parts.program = python3 python/python_reader.py
article.looks_like = 9a
```

The core runs the program in the Source's folder with `edition`, `list` or `parts` as last argument, or `digests` for the program in `digests.program`, and the file on standard input. It reads one JSON object from standard output. Every field below is required unless it says otherwise, and one that isn't listed is refused.

`edition` gives `{"work": ..., "edition": ..., "units": [...]}`, with `null` for a law or edition the file doesn't name. A unit is:

```json
{"article": "2", "paragraph": "1", "path": "/Article2/Para1", "parents": ["Article2"], "start": 450, "end": 516, "status": "current"}
```

`status` is `current`, `not_yet_in_force`, `repealed` or `unknown`. [The status of an article](../README.md#the-status-of-an-article) says when to use which.

### Days, references and other texts

A reader that finds more in the file can return it. All of this is optional, and `reader.conf` can't describe it. But as soon as an `edition` answer has any of it, every article, paragraph and text needs both days fields:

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

No second reading confirms these fields. `check-inputs` prints `only your reader states this` with the counts, so compare those with the file. A `found` case can give `effective_from` and `retroactive_amendments` too, and `build-package` then compares them.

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

`checkable-source read edition <file>`, `read list <file>` and `read parts <file>` print what `reader.conf` describes in this form, so you can compare your program with it. The file can be anywhere, but not a link or a named pipe. Without `<file>`, they read standard input.

The folder [`python/`](../python) reads the example this way. [`python_reader.py`](../python/python_reader.py) turns what `reader.py` and `witness.py` return into JSON and checks nothing. To try it, copy `python/reader.conf` over `reader.conf`. A Source made from the earlier Python template can keep its two files: put them in this folder, let both return `status` instead of `repealed`, and move the pattern `ARTICLE` to `article.looks_like`.

### A check of your own as a program

Name a program in `inputs.program` to check your files, for instance against the publisher's catalogue. For `check-inputs`, `lookup` and `build-package`, the core runs it in the Source's folder with `inputs` as last argument, before its own checks.

On standard input it gets every file that the core checks and packs, in the order of their paths. Each file is one line with its number of bytes, a tab and its path, followed by exactly that many bytes. The next file starts right after them. Take every file from there, because the one on disk can have changed since.

It prints one of these two answers:

```json
{"accepted": true}
```

```json
{"refused": "facts.json names another language than the catalogue"}
```

Write the reason on one line, without the publisher's text. Any other answer stops the command, and so does a program that fails or can't start.

`accepted` switches none of the core's checks off. It also proves nothing about your rights or about who published a file, because you wrote the program. `check-inputs` and `build-package` then print `own check, not reviewed`, with the command. A Source without a check of its own gets the line `no check of its own`.

## What a second reading does and doesn't show

`build-package` refuses a file that was read once. The core's second reading is separate code: it walks over the tags without the parser or the mapping of the first, and it has its own lines in `reader.conf`. Every article and paragraph must have the same number, start, end and status in both, and the second must account for the whole file.

That catches a slip in one of the two. It doesn't catch a mistake both make:

- You write both descriptions. When you misread the format, both are wrong in the same way.
- When both programs in `reader.conf` use the same function, the core can't see it. `check-inputs` and `lookup` name who made the second reading.

A unit has to be one whole element, even without a second reading. To get a wrong place past that, both readings and your own `cases.json` have to agree on another whole element.

Some publishers put no element around a section: a heading and its paragraphs just follow each other, as in `<p>1 Tea</p><p>Tea is hot.</p>`. Set `unit = sibling_elements` for those. A unit is then one or more whole elements with the same parent, and only blanks and comments between them. Loose text, an XML instruction or a cut-off element in between is refused as `unit_is_not_whole_siblings`.

This check is weaker than the one for a single element. A section that misses its last paragraph, or takes in the next heading, is still a run of whole elements. Only the second reading and your cases can catch that, so let the second reading find the end by another route, such as the publisher's table of contents. `reader.conf` can't describe such a section, so it needs a reader in code or a program.

### Raised numbers such as 3¹

Some registers put article 3¹ between 3 and 4. When both readings drop the raised 1, or when the file has article 3¹ inside the element of article 3, a question about article 3(1) can get the text of article 3¹(1).

`build-package` looks at the text of each article outside its numbered paragraphs. It refuses with `raised_number_without_case` when that has the article's own number with a raised one behind it. That's `3¹`, or `3<sup>1</sup>` with any element name, also in CDATA or escaped, inside an article your reader calls 3 or 31. The message names the paragraph that comes next. When that paragraph belongs to another article, let your reader refuse the file, or give the other article its own number. When the text only refers to article 3¹, add a `found` case for the named paragraph. The core never changes a number itself. `check-inputs` and `lookup` don't make this check.

It doesn't see:

- a raised number that's only in an attribute, as in `<nr raised="1">3</nr>`. `reader.conf` can't read such a number either, so write a reader in code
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

An index says `complete: true` when it lists every article of the edition, and every numbered paragraph of each article that has any. `lookup` can then answer `absent_in_edition` without an entry in `outline.json`. You can't set it: the core works it out for each edition, and only for an index with the [days, headings and texts](#days-references-and-other-texts) that your own reader states. In doubt it's `false`. All of these have to hold:

- Both readings found the same articles and paragraphs, and two different commands made them.
- Every other piece of the file is a text your reader states, or a part that the second reading calls `no_law`. No recorded file is outside every edition.
- Each label stands for one article or paragraph, and none is there twice. An article's label looks exactly like `article.looks_like`. A paragraph's label is a number, with or without small letters behind it: `2` or `2a`, and not `(2)`, `2.`, `02`, `2(a)`, `2o` or `ii`.
- No other element has the name that an article or paragraph has in this file, whatever its capitals or prefix. When both readings skip an article, or call it `no_law`, its name still shows it.
- An article with paragraphs has no words or elements beside them, except in parts with `no_law`. Such words or elements can be a paragraph under another name, such as a formula in an image. An empty element without attributes, such as `<br/>`, may stay, and so may an element around the paragraphs. That one can have an `id`, `eId`, `wId`, `GUID`, `class`, `lang` or `xmlns`, whatever their capitals or prefix, and no other attribute, because another can hold the text or the image of a paragraph: `<item text="Gone."><para n="3">...</para></item>`, or a `style` with `url(two.png)`. A heading can consist of several parts, if together they cover all of it. An element with words that has a part of its own only counts for itself, not for the element around it. So with `num` in `second.no_law`, `<item text="Gone."><num>2</num></item>` still leaves the edition incomplete. An element without words, such as an image, has to be in a part that is a whole element. Otherwise nobody sees it among the tags.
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
- a paragraph of which only the number is left, such as `<num>2</num>` with `num` in `second.no_law`
- an article outside the others with its text in an attribute, such as `<section text="Gone."><title>Article 2</title></section>` with `title` in `second.no_law`
- a tag that your own second reading calls `no_law`, such as `<item text="Gone.">`. Only return the tags of headings that way, and those of the article or paragraph itself
- an article whose heading covers more than its number, such as article 5 under `Articles 5 to 9`
- an article or paragraph in an attribute on the tag of another article or paragraph, or on an element around the articles, such as `<article n="2" next="3. Gone.">`
- an article or paragraph in a comment, or brought in by an instruction, before the first or after the last tag of the file, or inside a paragraph, an article without paragraphs, a text or a whole element with `no_law`
- a letter that a publisher uses for an ordinal and that isn't in the list above, such as `1d` for the first paragraph
- two commands that run the same code

A heading that only mentions an article doesn't count against an index, and neither does a text outside the articles, such as an annex with numbers of its own. The Engine tells readers about those texts in `unserved_texts`.

## Limits

- `reader.conf` can't work out a number, for instance `71b` from `071B`. That needs a reader in code.
- It reads one kind of article element and one kind of paragraph element. The BWB's `enig-artikel` and a paragraph outside an article need code too.
- `status` takes one attribute, on the article or paragraph itself or on an element around it. A publisher that marks repealed text in another way, such as with an element of its own or a date, needs a reader in code. The core can't see a mark you didn't describe when it's in another place.
- A misspelt attribute in `status` or `second.status` is refused as `status_differs_from_second_reading`. With the same mistake in both, everything is `unknown`, and only your cases, your outline and the `status` lines of `check-inputs` show it: `all 5 unknown`.
- A paragraph can have another status than its article. Article 2 can be `current` while article 2(2) is `repealed`, so look at the paragraphs too.
- `check-inputs` and `build-package` show a line break in a value from your files or reader as `\n`, and a backslash as `\\`. Every other control character and line separator gets an escape too, so a value never starts a line of its own. The package keeps each value as it is.
- When you misread what a mark means, both readings are wrong in the same way. Add a case for every mark the publisher uses, in every edition that has it.
- A wrong name in `second.no_law` that does occur in a file isn't refused. With `title annex`, an article that stands in an annex can be stated absent. The annex is then among the places in `absence rests on parts without law`, by its bytes and not by its name.
- XML has to be UTF-8, with ASCII names and without a DOCTYPE.
- In the BWB register, `status` of an article or paragraph can't be `unknown`, because the BWB marks each article. [When a BWB text has no status](../README.md#when-a-bwb-text-has-no-status) says what to do then.
- `reader.conf` only describes articles and paragraphs. The index has the texts outside them, references and headings when your own reader states them. Only [an index with those](#when-an-index-is-complete) can call itself complete.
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

`python3 rust/compare_readers.py` sends 6,000 damaged copies of the example's files to `reader.conf`, `own_reader` and the reader in `python/`. It exits with 1 when two of them read the same file differently. It needs the build with `--examples` above.

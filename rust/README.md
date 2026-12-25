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
| `repealed` | An attribute and the value that means repealed: `@status gone`. Everything after the attribute is the value, without quotes: `@status gone, in part`. Leave the line out when the file doesn't say, and the status is `null` |
| `skip` | Elements to pass over, such as quoted law |
| `other` | Every other element that may occur, as `title in act`, or `any` |
| `list.row`, `list.work`, `list.edition`, `list.from`, `list.until`, `list.file`, `list.sha512`, `list.other` | The same for the publisher's list of editions. This only works for a list about one law, named once outside the rows. For a list that names the law in each row, name a program in `list.program` or write that reader in Rust |
| `second.article`, `second.article.number`, `second.paragraph`, `second.paragraph.number` | The second reading, described again |
| `second.no_law` | Elements nobody could ask about, such as a title, and an element that only holds an article's or paragraph's number. Each name has to occur in a file your reader can read |
| `second.skip` | Elements whose articles belong to another text |
| `article.looks_like` | What the number of one article looks like: `9` is digits, `a` is small letters or none, anything else is itself. `9a \| 9:9a` allows two shapes. Nothing else can be stated absent. Don't give a shape that fits a range, such as `9-9` when `5-9` means five articles |

A place is `@attribute`, `element/element` or `element/@attribute`. An article's or paragraph's number is counted from its own element, and what a row of the list says from that row. `work`, `edition` and `list.work` are counted from the file's outermost element. In `second.` lines a place is `@attribute` or the name of the first element inside.

Put a space between names, as in `article = article in act chapter` or `second.no_law = title note`. In `other` and `list.other`, each element comes with its own parents, so put a comma before the next element: `title in act, note in article para`.

List the elements in `other` when you can. With `other = any`, the first reading says nothing about an element the publisher adds later.

## Write a reader in Rust

[`examples/own_reader.rs`](examples/own_reader.rs) reads the same example by code. Copy it over `src/main.rs`, change `read` and `read_publisher_list`, and build again. `run` hands it each file's bytes and does everything else. You can replace one reading and leave the others to `reader.conf`.

An existing reader crate fits behind it the same way: turn its units into `Unit` and return them.

## Write a reader in Python, or another language

Name a program in `reader.conf`. It replaces the description of that one reading, so remove those lines:

```text
edition.program = python3 python/python_reader.py
list.program = python3 python/python_reader.py
parts.program = python3 python/python_reader.py
article.looks_like = 9a
```

The core runs the program in the Source's folder with `edition`, `list` or `parts` as last argument and the file on standard input. It reads one JSON object from standard output. Every field below is required, and one that isn't listed is refused.

`edition` gives `{"work": ..., "edition": ..., "units": [...]}`, with `null` for a law or edition the file doesn't name. A unit is:

```json
{"article": "2", "paragraph": "1", "path": "/Article2/Para1", "parents": ["Article2"], "start": 420, "end": 486, "repealed": false}
```

`list` gives `{"rows": [...]}`. `until` may be left out, and `file` and `sha512` may be `null`:

```json
{"work": "EX-LANTERN", "edition": "2024-01-01", "in_force": {"from": "2024-01-01", "until": "2024-12-31"}, "file": "EX-LANTERN_2024-01-01.xml", "sha512": null}
```

`parts` gives `{"parts": [...]}`, or `{"parts": null}` without a second route for the file:

```json
{"start": 420, "end": 486, "article": "2", "paragraph": "1", "no_law": false}
```

A file that can't be read gives `{"unreadable": {"reason": "...", "at": 0}}` for `edition` and `list`.

`checkable-source read edition <file>`, `read list <file>` and `read parts <file>` print what `reader.conf` describes in this form, so you can compare your program with it.

The folder [`python/`](../python) reads the example this way. [`python_reader.py`](../python/python_reader.py) turns what `reader.py` and `witness.py` return into JSON and checks nothing. To try it, copy `python/reader.conf` over `reader.conf`. A Source made from the earlier Python template can keep its two files: put them in this folder, and move the pattern `ARTICLE` to `article.looks_like`.

## What a second reading does and doesn't show

`build-package` refuses a file that was read once. The core's second reading is separate code: it walks over the tags without the parser or the mapping of the first, and it has its own lines in `reader.conf`. Every article and paragraph must have the same number, start and end in both, and the second must account for the whole file.

That catches a slip in one of the two. It doesn't catch a mistake both make:

- You write both descriptions. When you misread the format, both are wrong in the same way.
- When both programs in `reader.conf` use the same function, the core can't see it. `check-inputs` and `lookup` name who made the second reading.
- In plain text without marks around an article, a second reading copied from the first confirms nothing.

In XML a unit has to be one whole element, and in a `.tsv` file whole lines, even without a second reading. To get a wrong place past that, both readings and your own `cases.json` have to agree on another whole element.

## When an absence counts

`absent_in_edition` needs an entry in `outline.json`, a second reading, and no place left where the article or paragraph could be. Otherwise the answer is `not_indexed`, in `lookup` and in the package, and `check-inputs` names the places.

A label counts as one article or paragraph when it's one number with its letters: `8`, `8.`, `(8)`, `8a`, `8 A`, `8 bis`, and for a paragraph also `1.2`, `1(a)`, `2°` and `§ 2`. These stay open:

- several numbers or a range: `7 and 8`, `5-9`, `(2)(3)`, `2t4`
- a range without an end: `5-`, `5 ff.`, `2 e.v.`, `5 vlg.`
- a number followed by a loose `f`, `v` or `s`: `5 f.`, `2 v.`
- two numbers with a colon as a paragraph: `2:4`
- a number in words, or a paragraph's label with letters or digits other than a to z and 0 to 9: `三`, `Ⅲ`, `γ`
- a Roman numeral, for the paragraph with that number: `ii` keeps paragraph 2 open
- the same number in another spelling, or a piece of it: `3rd`, `3ª`, `3me`, `3o` and `3(a)` keep paragraph 3 open

`3d` counts as paragraph 3d. Where a publisher means the third paragraph by it, don't state paragraph 3 absent.

A label such as `77ff` can be article 77ff, or article 77 and the ones after it. The core takes it as one article only when the file counts on to it: the article just before it has to be `77ee` or `77fe`. A lone `77ff` stays open, and so does `77 ff.` everywhere.

In titles and other parts without law, the core finds the number itself, in any capitals and with or without a space before its letter. It also finds a range such as `5-9`, `5 to 9` or `3:10-3:18`, and an open one such as `5 ff.`. Tags in between don't hide any of these, so `<b>7</b>a` is 7a. A day written as `01-07-2012` isn't a range, but its numbers 1, 7 and 2012 still count. The core doesn't find:

- numbers in words or Roman numerals: `Articles five to nine`, `Articles V-IX`
- a range that starts with a word: `from Article 5`
- words that aren't in `RANGES` or `ONWARDS` in [`src/absence.rs`](src/absence.rs)
- a number with another mark in it: `7-a` for 7a, or `L. 121-1` for L121-1

It doesn't search the text of an article that has its own number, because an article that mentions another isn't that other. So a sentence like `Articles 5-9 have lapsed` inside article 1 doesn't keep article 7 open. Nor does a reference to an annex whose file isn't in `inputs/`.

No check knows whether a reason in a mention is true, or whether a part you called `no_law` has no law. `check-inputs` and `build-package` therefore print two lines with the bytes to read. `absence rests on your reasons` names every mention. `absence rests on parts without law` names every part without law that holds text, and every such element with an attribute. It leaves these out, so read them yourself:

- a comment, or an XML instruction such as `<?law Article seven?>`
- text in an attribute of an opening tag that is a part of its own
- in plain text, words between `<` and `>` when every tag in the file happens to pair up

In a large law, `absence not proven` can name thousands of places in one line.

## Limits

- `reader.conf` can't work out a number, for instance `71b` from `071B`. That needs a reader in code.
- It reads one kind of article element and one kind of paragraph element. The BWB's `enig-artikel` and a paragraph outside an article need code too.
- The core can't tell a misspelt attribute or value in `repealed` from an edition without repealed articles. `check-inputs` and `build-package` print `nothing is marked as repealed` for each such edition.
- `repealed` takes one value. An article marked `lapsed` counts as in force when `reader.conf` says `gone`, also when other articles in the edition are marked `gone`. The line `marked as repealed` names the ones each edition has, and only the file can tell you whether that's all. A paragraph of a repealed article counts as repealed too, so `2, 2(1)` can come from one mark. A publisher that uses more than one value needs a reader in code.
- `check-inputs` and `build-package` show a line break in a value from your files or reader as `\n`, and a backslash as `\\`. Every other control character and line separator gets an escape too, so a value never starts a line of its own. The package keeps each value as it is.
- Add a case for a repealed article or paragraph in every edition that has one, and for every mark the publisher uses: `build-package` refuses when the case and the reader differ.
- A value in `repealed` that isn't one plain word, such as `gone, in part`, is refused until an article or paragraph has it. The core can't tell it from a value with a remark behind it.
- A wrong name in `second.no_law` that does occur in a file isn't refused. With `title annex`, an article that stands in an annex can be stated absent. The annex is then among the places in `absence rests on parts without law`, by its bytes and not by its name.
- XML has to be UTF-8, with ASCII names and without a DOCTYPE.
- In the BWB register, `repealed` can't be `null`, because the BWB marks each repeal.
- The core indexes articles and paragraphs. It doesn't index the texts outside them, references or headings, and it never calls an index complete.
- An edition is one file. A publisher that spreads an edition over more files leaves the others in no edition, and each absence then needs a mention of them.
- Two editions in force and shown on the same days are refused. [Editions without an end date](../README.md#editions-without-an-end-date) says what to do with a publisher such as CELLAR.
- In a large law, stating an absence can take hundreds of mentions, because each piece of text in an article without paragraphs is a place to read. The answer then stays `not_indexed`.
- A reader's program runs with your rights. Only run one you trust.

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

`python3 rust/compare_with_reference.py` compares the core with a separate implementation, the earlier Python template, which it takes from Git at commit `cf9f8a0`. It sends that template's tests to the core, reads 6,000 damaged files with every reader and compares the packages. It lists each difference that's on purpose and exits with 1 on any other. It needs Python 3.12 or later, this template's own Git history and the build with `--examples` above, because it also runs `own_reader`.

# The compiled core

One program that checks a Source's frozen files, tries its reader and builds its package. It works offline and needs no Python. This is a candidate under review: nothing here is published, and the commands in [the main README](../README.md) keep working.

Every rule about what a package may say is in this core. A reader only says where the articles are, in whatever language it's written.

| You have | You write |
| --- | --- |
| XML where each article is an element with its number in it | Lines in `reader.conf` |
| A format that needs code, and you write Rust | A small `main.rs` on top of the core |
| A format that needs code, and you write Python or anything else | A program that prints JSON, named in `reader.conf` |

All three give the same package, in the format `checkablelaw.source-manifest/0.1` with the index `checkablelaw.source-index/0.1`.

## Install

To build it, you need Rust 1.88 or later and a C linker. Only installing those takes a network: the core has no dependencies.

```sh
cargo build --release --locked --offline --manifest-path rust/Cargo.toml
```

The program is then `rust/target/release/checkable-source`. It's one file: copy it to a machine with the same operating system and processor, and it runs there without Rust. There is no download yet. Building it on Linux gives a program that needs the same or a newer C library than yours. For one that needs none, add `--target x86_64-unknown-linux-musl` after `rustup target add x86_64-unknown-linux-musl`.

You need Python only for a reader written in Python.

## Try it

Run these in the repository's folder.

```sh
alias core=rust/target/release/checkable-source
core check-inputs
core lookup EX-LANTERN 2 2024-05-01 --paragraph 1
core build-package /tmp/lantern
```

`build-package` also compares every answer in `cases.json`, so it's the test of your Source. The outcomes and the records `facts.json`, `cases.json`, `outline.json` and `inputs/RETRIEVAL.tsv` are as the main README describes them, with these differences:

- `publisher_sha512` may be `null`, and the package then says so. Never fill in your own digest.
- `repealed` may be `null` when the file doesn't say. In the BWB register that's refused, because the BWB marks each repeal.
- A file in `inputs/` that belongs to no edition, such as an annex published on its own, is a place where any article could be. A `mention` can point at it with `"file": "inputs/..."`.
- An article whose number stands for more than one, such as `7 and 8`, `5-9` or `5 ff.`, is such a place too.
- In XML a unit has to be one whole element, and in a `.tsv` file whole lines. This holds even without a second reading.
- `lookup` says in `confirmed_by` what confirms the place of the text. When the list is empty, nothing did.

## Describe a format in `reader.conf`

Each line is `key = value`. The example's own [`reader.conf`](../reader.conf) describes Examplia's XML. A key that doesn't exist, or half a description, stops every command.

| Key | Meaning |
| --- | --- |
| `format` | A name, used in `not_<format>` for a file that isn't XML |
| `root` | The file's outermost element |
| `work`, `edition` | Where the file names its law and edition. Leave a line out when it doesn't |
| `article`, `paragraph` | The element, and the elements it may stand directly in: `para in article` |
| `article.number`, `paragraph.number` | Where the number is. `a \| b` takes the first that isn't empty |
| `path` | An attribute with a unique path. Without it, the path is made from the numbers |
| `repealed` | An attribute and the value that means repealed: `@status gone`. Leave it out when the file doesn't say, and the status is `null` |
| `skip` | Elements to pass over, such as quoted law |
| `other` | Every other element that may occur, as `title in act`, or `any` |
| `list.row`, `list.work`, `list.edition`, `list.from`, `list.until`, `list.file`, `list.sha512`, `list.other` | The same for the publisher's list of editions |
| `second.article`, `second.article.number`, `second.paragraph`, `second.paragraph.number` | The second reading, described again |
| `second.no_law` | Elements nobody could ask about, such as a title |
| `second.skip` | Elements whose articles belong to another text |
| `article.looks_like` | What an article number looks like: `9` is digits, `a` is small letters or none, anything else is itself. `9a \| 9:9a` allows two shapes. Nothing else can be stated absent |

A place is `@attribute`, `element/element` or `element/@attribute`, counted from the unit. In `second.` lines it's `@attribute` or the name of the first element inside.

`other = any` is easy and hides news: an element the publisher adds tomorrow passes unseen by the first reading.

## Write a reader in Rust

[`examples/own_reader.rs`](examples/own_reader.rs) reads the same example by code. Copy it over `src/main.rs`, change `read` and `read_publisher_list`, and build again. `run` hands it each file's bytes and does everything else. You can replace one reading and leave the others to `reader.conf`.

An existing reader crate fits behind it the same way: turn its units into `Unit` and return them.

## Write a reader in Python, or another language

Name a program in `reader.conf`. It replaces the description of that one reading:

```text
edition.program = python3 python_reader.py
list.program = python3 python_reader.py
parts.program = python3 python_reader.py
article.looks_like = 9a
```

Replace the lines that describe those readings, but keep `article.looks_like`. The core runs the program in the Source's folder with `edition`, `list` or `parts` as last argument and the file on standard input. It reads one JSON object from standard output:

```json
{"work": "EX-LANTERN", "edition": "2024-01-01", "units": [{"article": "2", "paragraph": "1", "path": "/Article2/Para1", "parents": ["Article2"], "start": 420, "end": 486, "repealed": false}]}
```

`list` gives `{"rows": [...]}`, `parts` gives `{"parts": [...]}` or `{"parts": null}`, and a file that can't be read gives `{"unreadable": {"reason": "...", "at": 0}}`. `core read edition <file>`, `core read list <file>` and `core read parts <file>` print what `reader.conf` describes in this form.

[`python_reader.py`](../python_reader.py) does this for the template's `reader.py` and `witness.py`, so both stay usable as they are. It checks nothing. That's what keeps one set of rules.

## What a second reading does and doesn't show

`build-package` refuses a file that was read once. The core's second reading is separate code: it walks over the tags without the parser or the mapping of the first, and it has its own lines in `reader.conf`. Every article and paragraph must have the same number, start and end in both, and the second must account for the whole file.

That catches a slip in one of the two. It doesn't catch a mistake both make:

- You write both descriptions. When you misread the format, both are wrong in the same way.
- When both programs in `reader.conf` use the same function, the core can't see it. `check-inputs`, `lookup` and the notes name who made the second reading, so a reviewer can look.
- In plain text without marks around an article, a second reading copied from the first confirms nothing.

A wrong place in XML has to be another whole element to pass, and then both readings and your own `cases.json` have to agree on it.

## When an absence counts

`absent_in_edition` needs an entry in `outline.json`, a second reading, and no place left where the article or paragraph could be. Otherwise the answer is `not_indexed`, in `lookup` and in the package, and `check-inputs` names the places.

A paragraph label counts as one paragraph only when it's one number or letter, such as `2`, `(2)`, `2a` or `b`. `2-`, `2 ff.`, `2 e.v.`, `2 usw.`, `2 bis` and `iii` can stand for more, or for a number in another spelling. A Roman numeral also counts as its number: `ii` keeps paragraph 2 open.

In titles and other parts without law, the core finds the number itself, a range such as `5-9` or `5 to 9`, and an open range such as `5 ff.`. It doesn't find:

- numbers in words or Roman numerals: `Articles five to nine`, `Articles V-IX`
- a range that starts with a word: `from Article 5`
- other abbreviations than the ones in `RANGES` and `ONWARDS` in [`src/absence.rs`](src/absence.rs)

It doesn't search the text of an article that has its own number, because an article that mentions another isn't that other. So a sentence like `Articles 5-9 have lapsed` inside article 1 doesn't keep article 7 open. Nor does a reference to an annex whose file isn't in `inputs/`.

No check knows whether a reason in a mention is true. `check-inputs` therefore prints `absence rests on your reasons` and `absence rests on parts without law` with the places to read.

## Limits

- `reader.conf` can't work out a number, for instance `71b` from `071B`. That needs a reader in code.
- It reads one kind of article element and one kind of paragraph element. The BWB's `enig-artikel` and a paragraph outside an article need code too.
- XML has to be UTF-8, with ASCII names and without a DOCTYPE.
- The core indexes articles and paragraphs. It doesn't index the texts outside them, references or headings, and it never calls an index complete.
- An edition is one file. A publisher that spreads an edition over more files leaves the others in no edition, and each absence then needs a mention of them.
- Two editions in force and shown on the same days are refused. A publisher that gives no end dates, such as CELLAR, can therefore have one consolidation per law here until someone decides what ends an edition.
- In a large law, stating an absence can take hundreds of mentions, because each piece of text in an article without paragraphs is a place to read. The answer then stays `not_indexed`.
- A reader's program runs with your rights. Only run one you trust.

## Repeat the checks

```sh
cd rust
cargo test --locked --offline
cargo build --release --locked --offline --bins --examples
cd ..
rust/target/release/checkable-source build-package /tmp/by-description
rust/target/release/examples/own_reader build-package /tmp/by-code
diff -r /tmp/by-description /tmp/by-code
python3 rust/compare_with_reference.py
```

The last one is for the trial only and needs Python 3.12 or later. It takes the starter at commit `7ce6859` from Git, sends its tests to the core, reads 6,000 damaged files with every reader and compares the packages. It lists each difference that's on purpose and exits with 1 on any other.

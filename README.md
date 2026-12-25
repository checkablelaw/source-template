# Checkable Law source template

A starter for a new Checkable Law Source: a publisher's files, frozen byte for byte, with a reader that finds an article in the edition that was in force on a given day. It comes with an invented law from an invented country, Examplia, so you can run it before you have any data.

One program, the core, checks the files, tries the reader and builds the package. You describe your publisher's format in `reader.conf`, or write a reader in Rust, Python or another language. [The core's page](rust/README.md) says how.

You need Rust 1.88 or later and a C linker. [The Rust book](https://doc.rust-lang.org/book/ch01-01-installation.html) says how to install both on Linux, macOS and Windows. On Debian or Ubuntu, `sudo apt install gcc` gives you the linker. The core has no dependencies, so after installing those you need no account, service or network. Some commands under [Replace the example](#replace-the-example) also use `perl` and `shasum`. Making your own repository from this template and asking for a review take a GitHub account.

## Try it

Choose 'Use this template' on GitHub and clone your new repository, then run these commands in its folder.

1. Build the core. The second line gives it a short name in this terminal.

   ```sh
   cargo build --release --locked --offline --manifest-path rust/Cargo.toml
   alias core=rust/target/release/checkable-source
   ```

2. Check the frozen files.

   ```sh
   core check-inputs
   ```

   ```text
   ok	inputs/EX-LANTERN/EX-LANTERN_2023-01-01.pdf	own and publisher digest	not read
   ok	inputs/EX-LANTERN/EX-LANTERN_2024-01-01.xml	own and publisher digest	names its edition	read twice, again by the core's own tag scan
   ok	inputs/EX-LANTERN/EX-LANTERN_2025-01-01.xml	own and publisher digest	names its edition	read twice, again by the core's own tag scan
   nothing is marked as repealed	EX-LANTERN 2024-01-01	check in the file that this is right, because a misspelt attribute or value gives the same
   marked as repealed	EX-LANTERN 2025-01-01	1 of 8 articles and paragraphs: 2(2). Check in the file that no other is repealed, because one with another mark counts as in force
   days rest on the publisher's word	EX-LANTERN 2025-01-01	in force after 2025-01-01: The register lists every edition and states the last day of each one that has ended. (inputs/PROVENANCE.md, checked on 2026-12-22)
   absence rests on parts without law	EX-LANTERN 2024-01-01	{"article": "3", "paragraph": null}	1 part(s) with words: bytes 171 to 203
   ```

   The last four lines ask a person to look, and `build-package` prints them too. The 2024 edition has no repealed article or paragraph, and the 2025 edition has one: article 2(2). The 2025 edition has no end date, so its later days count only because of what the publisher says. Article 3 counts as absent from the 2024 edition because bytes 171 to 203, the title, hold no article.

3. Look up article 2(1) on a day in 2024.

   ```sh
   core lookup EX-LANTERN 2 2024-05-01 --paragraph 1
   ```

   ```json
   {
     "outcome": "found",
     "edition": "2024-01-01",
     "path": "/Article2/Para1",
     "start": 420,
     "end": 486,
     "repealed": false,
     "confirmed_by": [
       "bounds of one element or line",
       "second reading by the core's own tag scan"
     ],
     "text": "<para number=\"1\">A paper lantern holds at most two candles.</para>"
   }
   ```

   `start` and `end` are byte offsets into the file, and `confirmed_by` says what else found the same place. Ask for 2025-05-01 and the answer is three candles, from the next edition.

4. Build the package. This also asks every question in `cases.json` and refuses when an answer differs, so it's the test of your Source.

   ```sh
   core build-package /tmp/lantern
   ```

## Outcomes

| Outcome | Meaning | Try `lookup EX-LANTERN` with |
| --- | --- | --- |
| `found` | The edition has the article | `2 2024-05-01` |
| `absent_in_edition` | The article isn't in the edition: you wrote that down in `outline.json`, and two readings of the file agree | `3 2024-05-01` |
| `not_indexed` | The reader found no such article, but its absence isn't proven, so it may still be there | `9 2024-05-01` |
| `edition_not_held` | The edition is known, but its file isn't here | `3 2022-05-01` |
| `unsupported_format` | The file is here, and the reader can't read it | `1 2023-05-01` |
| `ambiguous_in_edition` | More than one article fits | None in the example |
| `outside_coverage` | The Source makes no claim about that day | `1 2026-01-01` |
| `work_not_in_package` | The Source doesn't have that law | Any other work |

A damaged file gets no outcome. Every command stops with exit code 1 and names the file.

## Replace the example

1. Replace the folder `inputs/EX-LANTERN/` with the publisher's files, unchanged, and the publisher's own list of editions.
2. Write a row for each file in `inputs/RETRIEVAL.tsv`: its address, when you retrieved it, its size (`wc -c <file>`) and your SHA-256 (`shasum -a 256 <file>`).
3. Describe the Source in `facts.json`: its name, jurisdiction, language and rights, and each edition with the days it was in force. Give each law one entry with all its editions. List every edition the publisher lists for the days you cover, and give one you don't hold `"held": false`. Remove `open_end`. When your publisher leaves out end dates, read [Editions without an end date](#editions-without-an-end-date) first, because other rules apply.
4. Rewrite `inputs/PROVENANCE.md` for your files and `CONTRIBUTORS.md` for your repository. In `NOTICE`, keep the lines about the code and replace the ones about the example. Check that the publisher lets you redistribute the files before you make the repository public.
5. Describe your publisher's formats in `reader.conf`, as [the core's page](rust/README.md#describe-a-format-in-readerconf) says, or write a reader. Leave the `second.` lines out for now: every command except `build-package` works without them. Empty `outline.json` to `{}`, because the checks refuse outlines for editions you don't hold. When `check-inputs` says `not read` for a file your reader should read, `core read edition <file>` gives the reason and the byte. `unsupported_structure` is often an element that `other` doesn't list. If you named your own program in `edition.program`, run that program instead, with `edition` as argument and the file on standard input.
6. Replace the lookups in `cases.json`, as [the next section](#write-down-the-right-answers) says. A case that expects `absent_in_edition` fails until step 8, because one reading can't prove an absence.
7. Add an outline to `outline.json` for each edition where you want to state that an article is absent. `check-inputs` refuses an outline for a file your reader can't read.
8. Add the second reading, as [Read each file twice](#read-each-file-twice) says.
9. Remove the folder `python/` when you don't use it, and the jobs `readers` and `comparison` from `.github/workflows/ci.yml`. Run `check-inputs` and `build-package` again, then replace this README.

Leave the rest of `rust/` as it is, apart from a reader you write in `rust/src/main.rs`.

### Write down the right answers

`build-package` refuses when your reader's answer differs from `cases.json` or `outline.json`. That only proves something when you write the cases from the publisher's file, and check every line of the outline against it.

A `found` case in `cases.json` states the exact `text`, its first byte as `start`, the byte after its last one as `end`, and whether it's `repealed`, or `null` when the file doesn't say. This command finds the place of a text without the reader:

```sh
perl -0777 -ne 'BEGIN { $t = shift } $n = () = /\Q$t\E/g; $s = index $_, $t; print "$n $s ", $s + length $t, "\n"' '<para number="1">A paper lantern holds at most two candles.</para>' inputs/EX-LANTERN/EX-LANTERN_2024-01-01.xml
```

```text
1 420 486
```

The first number is how often the text occurs. When it isn't 1, the command gives the place of the first occurrence only. Give every edition your reader can read at least one `found` case. Include a whole article, a paragraph, a letter outside ASCII and a repealed paragraph when the law has them.

`outline.json` holds an object per law, with an outline per edition: `{"<law>": {"<edition>": {"absent": [], "lines": []}}}`. An outline has two required fields.

`lines` is the whole file, line by line, with a row in place of each article and paragraph: its article number, its paragraph number, whether it's repealed, its first byte and the byte after its last one. `["2", "1", false, 420, 486]` is article 2(1), and `["2", null, false, 395, 499]` is article 2 as a whole. Text on one line in the file is split where a row goes in, but not at the end of an article with paragraphs: `</article></act>` stays one line. A lookup in an edition without an outline that answers `not_indexed` prints the lines your reader makes. Use them to see that every article and paragraph has its own row. Take the numbers from the publisher's file by another route, such as the command above or a second parser: a wrong end that you copy from your reader stays wrong.

`absent` lists the articles and paragraphs that aren't in the edition, or is `[]`:

```json
"absent": [{"article": "3", "paragraph": null}, {"article": "2", "paragraph": "2"}]
```

Read the whole file yourself before you add one, annexes included. An entry covers one question: article 3 as a whole says nothing about article 3(1). `check-inputs` refuses an entry that either reading did find. A package never claims to be complete, and a missing article or paragraph you don't list gives `not_indexed`.

An entry only counts when nothing is left where the article could still be. Otherwise the answer stays `not_indexed`, and `check-inputs` prints `absence not proven` with the places to read:

- text your reader left out, such as an annex: each annex that the second reading returns as its own part is a place of its own
- for an article, any part inside another article that the second reading returns without a number, such as a list
- for a paragraph, the text of its article outside the paragraphs, so all of an article without paragraphs
- markup, titles and other parts without law where the number occurs, for an article also inside other articles
- an article whose label can stand for the one you ask about, such as `7 and 8`, `5-9`, `5 ff.` or `Final article`
- for a paragraph, any paragraph of the same article whose label can stand for it or hold it, such as `2-4`, `2 ff.` or `iii`
- a file in `RETRIEVAL.tsv` that belongs to no edition in `facts.json`, such as an annex the publisher keeps apart: it counts for every law and edition

[When an absence counts](rust/README.md#when-an-absence-counts) says which labels and titles the core understands, and which it doesn't. State an absence in the spelling the file uses.

`mentions` is where you state that you read such a place and that the article isn't in it. Take this file, which ends with a line break. Article 1 is bytes 0 to 21 and the annex is bytes 22 to 47:

```text
Article 1
Tea is hot.
Annex
Cups hold 7 ounces.
```

The reader finds article 1 and leaves the annex out, so article 7 could still be in the annex. Read it, then write down the exact bytes, their SHA-256 and what they hold instead:

```json
"absent": [{"article": "7", "paragraph": null, "mentions": [
  {"at": [22, 47], "sha256": "594199a3348275aeeca1ffa982c79bf426b155e004ca8404f9af7d45b45e06af",
   "reason": "the annex gives a cup size and has no article 7"}
]}]
```

A file that belongs to no edition needs one mention for the whole file. Read all of it, then give its path in `file` instead of `at`, with the SHA-256 from `RETRIEVAL.tsv`:

```json
{"file": "inputs/<law>/annex.xml", "sha256": "<its SHA-256>", "reason": "the annex lists tide times and has no articles"}
```

`mentions` stays in your repository: the package only says that article 7 is absent.

Give every place its own mention and its own reason. When two entries point at the same place, each says why its own article isn't there: a copied reason proves neither. Don't quote a protected text in the reason. This gives the SHA-256 of the bytes: `dd bs=1 skip=22 count=25 if=<file> 2>/dev/null | shasum -a 256`, where `count` is the end minus the start. A place that changed, is missing or doesn't belong there leaves the absence unproven. No check can tell whether a reason is true, so `check-inputs` prints `absence rests on your reasons` with the entry and the bytes a reviewer has to read.

### Read each file twice

A reader that skips an article, or ends it one byte early, gives no error: the package lacks the article or holds a cut-off text. A second reading that finds other places or numbers shows the mistake. So `build-package` refuses an edition your reader can read until it's read twice. `check-inputs` and `lookup` work without it, and `check-inputs` then reports `read once, so no package`. An outline doesn't replace the second reading, because one copied from your reader has the same mistakes.

For XML, the core has a second reading of its own. You describe the format again in the `second.` lines of `reader.conf`, and separate code follows them. For any other format, name a program in `parts.program`. For the file with the annex above, a list made by hand is enough:

```sh
#!/bin/sh
# parts.sh, named in reader.conf as: parts.program = sh parts.sh
# The SHA-256 is that of the file: article 1, then the annex.
case $(shasum -a 256 | cut -c 1-64) in
  20ec454c81b89111ab083d51043b997c73106e0a41d17f0951cc24b3d8279921) cat <<'PARTS' ;;
{"parts": [
  {"start": 0, "end": 21, "article": "1", "paragraph": null, "no_law": false},
  {"start": 22, "end": 47, "article": null, "paragraph": null, "no_law": false}
]}
PARTS
  *) echo '{"parts": null}' ;;
esac
```

`null` instead of the list says that there is no second route for a file.

The second reading returns every article and paragraph with its place, and everything else in the file. `check-inputs` refuses an article or paragraph whose number, start or end differs between the two, one that the second reading finds more often, and any text it passes over. An article or paragraph your reader doesn't have at all is only counted, as `1 only in the second reading`, and answers `not_indexed`. Set `no_law` only on a part nobody could ask about, such as markup or a title. An annex, a preamble or a recital is a part without `no_law`.

A second reading only proves something when it takes another route than the reader: another parser, numbers from another place in the file, the publisher's table of contents or a list made by hand. The core can't see whether two programs share their rules. `check-inputs` names who made the second reading, so a reviewer can look.

### The edition a file names

When a file states its own law and edition, the reader returns them, and `check-inputs` refuses the file if they differ from `facts.json`. This catches a publisher who puts the wrong text under the right name, with digests that agree. When the file states no edition, leave `work` and `edition` out of `reader.conf`, or return `null`. `check-inputs` then reports `names no edition`, and only the publisher's list ties the text to its edition.

### Two editions for the same day

A publisher can replace an edition by another one for the same days, for instance to correct a mistake. Both stay in `facts.json`, each with its own `shown`: the days on which the publisher showed that edition. `lookup` answers from the edition that was in force on the day you ask about and shown on the day in `--as-known-on`. Without that option it takes the day in `generated_at`, when the publisher made its list. Days run on Amsterdam time, as in the Engine. A case in `cases.json` can state `as_known_on` too, and needs it for an edition that was replaced.

| Outcome | Meaning |
| --- | --- |
| `not_shown` | No edition in force on that day was shown on the day in `--as-known-on` |
| `outside_knowledge` | The day in `--as-known-on` ends after the publisher made its list |
| `not_confirmed` | The edition was registered after the day in `--as-known-on`, and the register was already live at the end of that day |

A register is live from the moment the publisher adds each edition to it on publication. When you know that moment, state it for the law in `facts.json` as `register_live_from`, and how you know it as `register_live_from_basis`: `publisher_stated` or `inferred_from_register`. Without it, `lookup` never answers `not_confirmed`.

`check-inputs` refuses two editions that were in force and shown on the same days within your coverage, unless the publisher withdrew one and you mark it in `facts.json`. A withdrawn edition has `"held": false` and a `withdrawn` object:

```json
"withdrawn": {"how": "item_deleted", "last_seen_generated_at": "2026-11-01T09:00:00+00:00"}
```

`last_seen_generated_at` is the `generated_at` of the last publisher's list that showed the edition as live, or `null` when you never saw such a list. `how` is `removed_from_manifest`, `item_deleted` or, with `null`, `deleted_unseen`. An edition with `removed_from_manifest` has to be missing from the publisher's list, so nothing checks its days. Any other edition has to be in it. On the days when a withdrawn edition and another one were both shown, `lookup` stops and names them, because only the Engine can weigh a withdrawn edition.

Give an edition `"held": false` while no question can reach it, for instance because the publisher shows it only after `generated_at`. It can't have a `found` case, and `build-package` refuses a readable edition without one.

### Editions without an end date

Some publishers state when an edition starts, but not when it ends. Then only its first day is proven. `check-inputs` refuses a longer `coverage` as `end_not_stated`, unless the publisher explains what a missing end date means. Don't fill in an end date yourself: that another edition exists doesn't say when this one stopped.

What you can do depends on that explanation:

- Without one, only the first day counts. CELLAR, the EU's repository, gives each consolidation a date and no end. Give each consolidation a Source of its own, with the publisher's full list, only that edition in `facts.json`, and `coverage` from and until its date. A question about that day gets the edition's text, and any other day gets `outside_coverage`. Leave the files of the other editions out of `inputs/`: a file that belongs to no edition leaves every absence unproven until you mention it. For each earlier edition without an end, `check-inputs` prints `end not known`, because it may still have been in force.
- When the publisher says that an edition without an end is still in force, quote that in `facts.json`, next to the law's `coverage`, with its source and the day you checked it:

  ```json
  "open_end": {"statement": "<what the publisher says>", "source": "<where it says so>", "checked_on": "2026-12-22"}
  ```

  `coverage` can then run until the day in `generated_at`, because a list says nothing about the days after it was made. `check-inputs` prints the statement as `days rest on the publisher's word`. It refuses the statement as `open_end_contradicted` when the list has a later edition that had already begun, unless the publisher showed the two on different days and `shown` says so. When the statement is refused, remove `open_end` and give each edition a Source of its own with one day, as above.

The core can't see that a list is incomplete, so freeze the publisher's whole list. The core takes an end date the publisher does state as written, `9999-12-31` included. A day in `coverage` on which no edition was in force is refused as `day_without_edition`.

### Two digests

Your SHA-256 in `RETRIEVAL.tsv` shows that a file hasn't changed since you retrieved it. `publisher_sha512` in `facts.json` is the digest the publisher states in its own list, and shows that you hold the file the publisher describes. Neither shows that the text is correct law.

`check-inputs` compares each edition in `facts.json` with one row of the publisher's list: the law, the edition, the days it was in force, the file's name and the digest. An edition with `removed_from_manifest` has no row to compare. The check doesn't compare `shown` and `registered_at`, so check those yourself: a wrong `shown` can pick the wrong edition. The reader of that list must return what each row states and nothing you worked out yourself.

If the publisher states no SHA-512, write `null`. Never fill in your own. `check-inputs` then reports `own digest only`, and the package says that the publisher states none. Without a digest, only the name ties a file to its edition. `check-inputs` therefore refuses a file when its name fits more than one edition in the list or more than one file in `inputs/`. A list that also gives the folders can tell them apart.

### XML, PDF and other formats

A reader takes a file's bytes and returns every article and paragraph with its place in those bytes, and whether it's repealed. When it can't read the whole file, it says so, and half a file never passes for a whole one. If you write one, keep the publisher's text out of labels, paths, case titles and error messages: the checks print those, and a CI log can be public. The example reads one invented XML format. It keeps the 2023 edition as a PDF and answers `unsupported_format`.

A PDF rarely stores an article as one run of readable bytes. You can still hold PDFs and check their digests.

The Engine is Checkable Law's program that installs Sources and answers lookups. It isn't public. It comes with a separate digest check, which expects each unit to start with `<` and end with `>`. Units in any other format, such as plain text or a table with separators, fail that check even when the Engine installs the package and answers from it.

## Build the package

```sh
core build-package <empty-folder>
```

This writes the files, an index for each edition the reader can read, and `source.json`. The format is `checkablelaw.source-manifest/0.1`, with the index `checkablelaw.source-index/0.1`.

The Engine isn't public, so you can't install the package yourself. `lookup` only tries your reader. It refuses when the reader differs from `outline.json`, but doesn't compare the answer with `cases.json`. `build-package` does.

## Known limitations

- `check-inputs` works in stages: damaged files first, then differences with the publisher's list, then problems in the text. Run it again after each repair.
- When the second reading stops with an error, repair that first. Other findings about the text appear only afterwards.
- A second reading that copies the reader's rules repeats its mistakes. `check-inputs` then says `read twice`. In XML, a cut-off article is still refused, because a unit has to be one whole element. In plain text, only a case, an outline made by another route or a reviewer can catch it.
- No command notices an annex in a separate file that isn't in `inputs/`, even when the law refers to it. Check whether the publisher keeps annexes apart before you state an absence.
- `not read` can also mean a mistake in your reader. Check that you only see it for files you know your reader can't read.
- `publisher_digest_mismatch` can also mean that `facts.json` gives the wrong path for an edition.
- The core reads XML in UTF-8 only. A file in another encoding is `not read`.

[The core's page](rust/README.md#limits) lists the limits of `reader.conf`.

## What doesn't update by itself

- The law. Nothing fetches new editions or notices a correction by the publisher. You retrieve the files and update `RETRIEVAL.tsv`, `facts.json`, `cases.json` and `outline.json`.
- The rights statement. Check it again when you add files.
- This template. Your repository is a copy and doesn't receive later changes. That includes the core in `rust/` and the actions in `.github/workflows/ci.yml`.

## Ask for a review

There is no command or form to submit a Source. Open an issue in [checkablelaw/.github](https://github.com/checkablelaw/.github/issues) with the address of your repository, the commit to review and the output of `check-inputs` and `build-package`.

A package that builds doesn't make a Source Verified. It shows that your files are unchanged and that your reader gives the answers you wrote down. A mistake that both readings make can still pass. Without a case or an outline, nothing checks `repealed`, and nothing ever checks `path` and `parents`. Someone else has to check your answers against the publisher, and also:

- whether the second reading takes another route than the reader
- whether each part with `no_law` holds nothing anyone could ask about
- whether `article.looks_like` fits only the number of one article
- whether the reason in each mention is true for the bytes or the file it points at
- whether the publisher says what `open_end` quotes, and whether its list is complete
- whether an edition without an end date in `facts.json` has none in the publisher's list either
- whether `generated_at` is when the publisher made its list, and not later than you retrieved it

## Licence

The code and the runnable examples are under the [Apache License 2.0](LICENSE). The documentation and the invented files are under [CC BY 4.0](LICENSE-docs.txt). [The notice](NOTICE) says which is which. A publisher's files keep their own terms.

# Checkable Law source template

A starter for a new Checkable Law Source: a publisher's files, frozen byte for byte, with a reader that finds an article in the edition that was in force on a given day. It comes with an invented law from an invented country, Examplia, so you can run it before you have any data.

One program, the core, checks the files, tries the reader and builds the package. You describe your publisher's format in `Source.toml`, or write a reader in Rust, Python or another language. [The core's page](rust/README.md) says how. The files of a law have to be XML, also with a reader of your own.

This page is about laws. For papers, rulings and other documents, or for links between them, read [Documents and links](PROFILES.md).

You need Rust 1.88 or later and a C linker. [The Rust book](https://doc.rust-lang.org/book/ch01-01-installation.html) says how to install both on Linux, macOS and Windows. On Debian or Ubuntu, `sudo apt install gcc` gives you the linker. The first build downloads the crate `toml` and what it needs. After that, you need no account, service or network. Some commands under [Replace the example](#replace-the-example) also use `perl` and `shasum`. Making your own repository from this template and asking for a review take a GitHub account.

## Try it

Choose 'Use this template' on GitHub and clone your new repository, then run these commands in its folder.

1. Build the core. The second line gives it a short name in this terminal.

   ```sh
   cargo build --release --locked --manifest-path rust/Cargo.toml
   alias core=rust/target/release/checkable-source
   ```

2. Check the frozen files.

   ```sh
   core check-inputs
   ```

   ```text
   ok	inputs/EX-LANTERN/EX-LANTERN_2023-01-01.pdf	own digest, and the one in the list	not read
   ok	inputs/EX-LANTERN/EX-LANTERN_2024-01-01.xml	own digest, and the one in the list	names its edition	read twice, again by the core's own tag scan
   ok	inputs/EX-LANTERN/EX-LANTERN_2025-01-01.xml	own digest, and the one in the list	names its edition	read twice, again by the core's own tag scan
   no check of its own	only Source.toml says that the list is the publisher's and complete, when it was made, which language the files are in, when each edition was shown and what an edition without an end means. Compare all of this with the publisher
   edition not read	EX-LANTERN 2023-01-01	inputs/EX-LANTERN/EX-LANTERN_2023-01-01.pdf	not_examplia_xml at byte 0	unsupported_format	no article in this whole edition can be found or cited
   status	EX-LANTERN 2024-01-01	5 current; 0 not_yet_in_force; 0 repealed; 0 unknown
   status	EX-LANTERN 2025-01-01	7 current; 2 not_yet_in_force: 4, 4(1); 1 repealed: 2(2); 0 unknown
   first day not compared with the file	EX-LANTERN 2024-01-01, EX-LANTERN 2025-01-01	for at least one article, paragraph or other text the reader returns no first day or a change of unknown reach, so a mistake that the list and Source.toml share can pass
   days rest on your statement	EX-LANTERN 2025-01-01	in force after 2025-01-01: The register lists every edition and states the last day of each one that has ended. (inputs/PROVENANCE.md, checked on 2026-12-22)
   absence rests on parts without law	EX-LANTERN 2024-01-01	{"article": "3", "paragraph": null}	1 part(s) with words: bytes 171 to 203
   ```

   The last seven lines ask a person to look, and `build-package` prints them too. A program of your own can [check your files too](rust/README.md#a-check-of-your-own-as-a-program). The 2023 edition is a PDF, which this reader can't read, so every lookup in it answers `unsupported_format`. An edition like that doesn't stop the build, unless `tests/cases.toml` expects another answer there, `outline.json` describes it or the reader finds no article in any file. When a command stops after reading, it still prints the line `edition not read` for each such edition. In the 2025 edition, article 4 isn't in force yet and article 2(2) is repealed. [The status of an article](#the-status-of-an-article) says what each word means. The 2025 edition has no end date, so its later days count only because of what `Source.toml` states about it. Article 3 counts as absent from the 2024 edition because bytes 171 to 203, the title, hold no article.

3. Look up article 2(1) on a day in 2024.

   ```sh
   core lookup EX-LANTERN 2 2024-05-01 --paragraph 1
   ```

   ```json
   {
     "outcome": "found",
     "edition": "2024-01-01",
     "path": "/Article2/Para1",
     "start": 450,
     "end": 516,
     "status": "current",
     "confirmed_by": [
       "bounds of one element",
       "second reading by the core's own tag scan"
     ],
     "text": "<para number=\"1\">A paper lantern holds at most two candles.</para>"
   }
   ```

   `start` and `end` are byte offsets into the file, and `confirmed_by` says what else found the same place. Ask for 2025-05-01 and the answer is three candles, from the next edition.

4. Build the package. This also asks every question in `tests/cases.toml` and refuses when an answer differs, so it's the test of your Source.

   ```sh
   core build-package /tmp/lantern
   ```

## Outcomes

| Outcome | Meaning | Try `lookup EX-LANTERN` with |
| --- | --- | --- |
| `found` | The edition has the article | `2 2024-05-01` |
| `absent_in_edition` | The article isn't in the edition: two readings of the file agree, and you wrote it down in `outline.json` or the index is [complete](rust/README.md#when-an-index-is-complete) | `3 2024-05-01` |
| `not_indexed` | The reader found no such article, but its absence isn't proven, so it may still be there | `9 2024-05-01` |
| `edition_not_held` | The edition is known, but its file isn't here | `3 2022-05-01` |
| `unsupported_format` | The file is here, and the reader can't read it | `1 2023-05-01` |
| `ambiguous_in_edition` | More than one article fits | None in the example |
| `outside_coverage` | The Source makes no claim about that day | `1 2026-01-01` |
| `work_not_in_package` | The Source doesn't have that law | Any other work |

A damaged file gets no outcome. Every command stops with exit code 1 and names the file.

## Replace the example

1. Replace the folder `inputs/EX-LANTERN/` with the publisher's files, unchanged, and the publisher's own list of editions.
2. Write a `[[files]]` entry for each file in `inputs/retrieval.toml`: its address, when you retrieved it, its size (`wc -c <file>`) and your SHA-256 (`shasum -a 256 <file>`). Leave out an address or time that nobody recorded.
3. Describe the Source in `Source.toml`: its name, jurisdiction, register, language and rights, and each edition with the days it was in force. Leave out what the publisher doesn't state, because TOML has no null. The core refuses a key it doesn't know. Give each law one `[[works]]` with all its editions. Every edition needs a `publication_status`, also one you don't hold: what the publisher calls it, such as `consolidation`, or `unknown`. A table such as `[works.publisher_manifest]` belongs to the last `[[works]]` above it. List every edition the publisher lists for the days you cover, and give one you don't hold `held = false`. Remove `[works.open_end]`. When your publisher leaves out end dates, read [Editions without an end date](#editions-without-an-end-date) first, because other rules apply. End `coverage` no later than the day the publisher made its list, unless one of the cases in [Days after the list was made](#days-after-the-list-was-made) applies.
   - `jurisdiction` is two lowercase letters, such as `nl` or `eu`.
   - `package.name` is lowercase letters, digits and single hyphens, such as `example-law`. Leave out `source-` and the jurisdiction: the Registry makes `nl-example-law` of `nl` and `example-law`. The name of your repository is free.
   - `package.version` looks like `0.1.0` or `0.2.0-beta.1`.
   - `work` and `edition` become part of a path in the package, so each has at most 200 bytes, no `/` or `\`, and no `.` in front.
   - `[rights]` needs `retain`, `redistribute` and `attribution`, each `permitted`, `forbidden` or `unknown`. Write `unknown` until you know. These are limits on keeping the files, passing them on and naming the publisher, so no command here stops on `forbidden` or `unknown`. The Registry only keeps files with `retain` as `permitted`.
   - `attribution` can also be `required`, when the publisher wants to be named by whoever passes the files on. [Name the publisher](#name-the-publisher) shows the text that goes with it.
   - `[[rights.evidence]]` says what each of those values rests on: the licence or other legal ground for the publisher's files. Each item needs a `statement`, a `source` and the day you checked it in `checked_on`. Without that, `check-inputs` and `build-package` print `no ground for the rights` for a law, and go on. The licence of the code in this repository says nothing about those files.
4. Rewrite `inputs/PROVENANCE.md` for your files, and [show in it which words are the law](#show-which-words-are-the-law). Rewrite `CONTRIBUTORS.md` for your repository. In `NOTICE`, keep the lines about the code and replace the ones about the example. Check that the publisher lets you redistribute the files before you make the repository public.
5. Describe your publisher's formats under `[reader]` in `Source.toml`, as [the core's page](rust/README.md#describe-a-format-in-sourcetoml) says, or write a reader. Leave `[reader.second]` out for now: every command except `build-package` works without it. Remove `outline.json`, because the checks refuse outlines for editions you don't hold. When `check-inputs` says `edition not read` for a file your reader should read, the same line gives the reason and the byte. `unsupported_structure` is often an element that `other` doesn't list.
6. Replace the lookups in `tests/cases.toml`, as [the next section](#write-down-the-right-answers) says. A case that expects `absent_in_edition` fails until step 8, because one reading can't prove an absence.
7. Write an outline in a new `outline.json` for each edition where you want to state that an article is absent. `check-inputs` refuses an outline for a file your reader can't read.
8. Add the second reading, as [Read each file twice](#read-each-file-twice) says.
9. Remove the folder `python/` when you don't use it, and the jobs `readers` and `licences` from `.github/workflows/ci.yml`. Run `check-inputs` and `build-package` again, then replace this README.

Leave the rest of `rust/` as it is, apart from a reader you write in `rust/src/main.rs`.

### Write down the right answers

`build-package` refuses when your reader's answer differs from `tests/cases.toml` or `outline.json`. That only proves something when you write the cases from the publisher's file, and check every line of the outline against it.

A `found` case in `tests/cases.toml` states the exact `text`, its first byte as `start`, the byte after its last one as `end`, and its [`status`](#the-status-of-an-article). Leave out `paragraph` when you ask for a whole article. Put a text with quotes or line breaks between `'''`: TOML drops a line break right after the first `'''`, and keeps one before the last. This command finds the place of a text without the reader:

```sh
perl -0777 -ne 'BEGIN { $t = shift } $n = () = /\Q$t\E/g; $s = index $_, $t; print "$n $s ", $s + length $t, "\n"' '<para number="1">A paper lantern holds at most two candles.</para>' inputs/EX-LANTERN/EX-LANTERN_2024-01-01.xml
```

```text
1 450 516
```

The first number is how often the text occurs. When it isn't 1, the command gives the place of the first occurrence only. Give every edition your reader can read at least one `found` case. Include a whole article, a paragraph, a letter outside ASCII, and a text that's repealed or not yet in force, when the law has them.

To keep a quotation out of a `found` case, replace `text` with both `text_sha256` and `text_bytes`. Keep `start`, `end`, `edition` and `status`. Take the bytes from the publisher's file, from `start` up to but excluding `end`. Record their SHA-256 as 64 lowercase hex digits and their count as an integer. Choose the passage independently of the reader. `build-package` checks the digest and count against that edition and compares the answer byte for byte with the passage. The package still contains the source file.

`outline.json` holds an object per law, with an outline per edition: `{"<law>": {"<edition>": {"absent": [], "lines": []}}}`. An outline has two required fields.

`lines` is the whole file, line by line, with a row in place of each article and paragraph: its article number, its paragraph number, its status, its first byte and the byte after its last one. `["2", "1", "current", 450, 516]` is article 2(1), and `["2", null, "current", 410, 529]` is article 2 as a whole. Text on one line in the file is split where a row goes in, but not at the end of an article with paragraphs: `</article></act>` stays one line. A lookup in an edition without an outline that answers `not_indexed` prints the lines your reader makes. Use them to see that every article and paragraph has its own row. Take the numbers from the publisher's file by another route, such as the command above or a second parser: a wrong end that you copy from your reader stays wrong.

`absent` lists the articles and paragraphs that aren't in the edition, or is `[]`:

```json
"absent": [{"article": "3", "paragraph": null}, {"article": "2", "paragraph": "2"}]
```

Read the whole file yourself before you add one, annexes included. An entry covers one question: article 3 as a whole says nothing about article 3(1). `check-inputs` refuses an entry that either reading did find. A missing article or paragraph you don't list gives `not_indexed`, unless the index is [complete](rust/README.md#when-an-index-is-complete).

An entry only counts when nothing is left where the article could still be. Otherwise the answer stays `not_indexed`, and `check-inputs` prints `absence not proven` with the places to read:

- text your reader left out, such as an annex: each annex that the second reading returns as its own part is a place of its own
- for an article, any part inside another article that the second reading returns without a number, such as a list
- for a paragraph, the text of its article outside the paragraphs, so all of an article without paragraphs
- markup, titles and other parts without law where the number occurs, for an article also inside other articles
- an article whose label can stand for the one you ask about, such as `7 and 8`, `5-9`, `5 ff.` or `Final article`
- for a paragraph, any paragraph of the same article whose label can stand for it or hold it, such as `2-4`, `2 ff.` or `iii`
- a file in `inputs/retrieval.toml` that belongs to no edition in `Source.toml`, such as an annex the publisher keeps apart: it counts for every law and edition

[When an absence counts](rust/README.md#when-an-absence-counts) says which labels and titles the core understands, and which it doesn't. State an absence in the spelling the file uses.

`mentions` is where you state that you read such a place and that the article isn't in it. Take this file, which ends with a line break. Article 1 is bytes 6 to 47 and the annex is bytes 48 to 82:

```xml
<act>
<article number="1">Tea is hot.</article>
<annex>Cups hold 7 ounces.</annex>
</act>
```

The reader finds article 1 and leaves the annex out, so article 7 could still be in the annex. Read it, then write down the exact bytes, their SHA-256 and what they hold instead:

```json
"absent": [{"article": "7", "paragraph": null, "mentions": [
  {"at": [48, 82], "sha256": "be63b88fbda260435158266b5a9ac2129c752e3639f5be227819fcac1b6f913b",
   "reason": "the annex gives a cup size and has no article 7"}
]}]
```

A file that belongs to no edition needs one mention for the whole file. Read all of it, then give its path in `file` instead of `at`, with the SHA-256 from `inputs/retrieval.toml`:

```json
{"file": "inputs/<law>/annex.xml", "sha256": "<its SHA-256>", "reason": "the annex lists tide times and has no articles"}
```

`mentions` stays in your repository: the package only says that article 7 is absent.

Give every place its own mention and its own reason. When two entries point at the same place, each says why its own article isn't there: a copied reason proves neither. Don't quote a protected text in the reason. This gives the SHA-256 of the bytes: `dd bs=1 skip=48 count=34 if=<file> 2>/dev/null | shasum -a 256`, where `count` is the end minus the start. A place that changed, is missing or doesn't belong there leaves the absence unproven. No check can tell whether a reason is true, so `check-inputs` prints `absence rests on your reasons` with the entry and the bytes a reviewer has to read.

### Read each file twice

A reader that skips an article, or ends it one byte early, gives no error: the package lacks the article or holds a cut-off text. A second reading that finds other places or numbers shows the mistake. So `build-package` refuses an edition your reader can read until it's read twice. `check-inputs` and `lookup` work without it, and `check-inputs` then reports `read once, so no package`. An outline doesn't replace the second reading, because one copied from your reader has the same mistakes.

The core has a second reading of its own. You describe the format again in `[reader.second]`, and separate code follows that. When that table can't describe it, name a program as `parts` in `[reader.programs]`. For the file with the annex above, a list made by hand is enough:

```sh
#!/bin/sh
# parts.sh, named in [reader.programs] as: parts = ["sh", "parts.sh"]
# The SHA-256 is that of the file: article 1, then the annex.
case $(shasum -a 256 | cut -c 1-64) in
  a20df3e5ead22a7a9590ef504efd28e8d2b5df10bf38c25a8104ab6361cd7a73) cat <<'PARTS' ;;
{"parts": [
  {"start": 0, "end": 6, "article": null, "paragraph": null, "no_law": true, "status": "unknown"},
  {"start": 6, "end": 47, "article": "1", "paragraph": null, "no_law": false, "status": "unknown"},
  {"start": 48, "end": 82, "article": null, "paragraph": null, "no_law": false, "status": "unknown"},
  {"start": 83, "end": 90, "article": null, "paragraph": null, "no_law": true, "status": "unknown"}
]}
PARTS
  *) echo '{"parts": null}' ;;
esac
```

`null` instead of the list says that there is no second route for a file.

The second reading returns every article and paragraph with its place, and everything else in the file. `check-inputs` refuses an article or paragraph whose number, start, end or status differs between the two, one that the second reading finds more often, and any text it passes over. An article or paragraph your reader doesn't have at all is only counted, as `1 only in the second reading`, and answers `not_indexed`. Set `no_law` only on a part nobody could ask about, such as markup or a title. An annex, a preamble or a recital is a part without `no_law`.

A second reading only proves something when it takes another route than the reader: another parser, numbers from another place in the file, the publisher's table of contents or a list made by hand. The core can't see whether two programs share their rules. `check-inputs` names who made the second reading, so a reviewer can look.

### The status of an article

An edition can hold articles that don't apply on its days: repealed ones, and new ones that start later, sometimes with their full text. So every article and paragraph has a status, taken only from the publisher's marks in the file:

| `status` | Meaning |
| --- | --- |
| `current` | The article itself has the publisher's mark for text in force |
| `not_yet_in_force` | It's marked as starting later, or something around it is |
| `repealed` | It's marked as repealed, or something around it is |
| `unknown` | The file doesn't say |

`repealed` goes before `not_yet_in_force`. Both hold for everything inside the element with the mark, such as every article in a repealed chapter. `current` doesn't: an article without a mark is `unknown`, also in a chapter that's in force. A paragraph follows its article, unless its own mark says it's repealed or not yet in force.

A mark you didn't describe is never guessed. The whole edition is then `not read`, with `unsupported_status` and the byte where the first element with such a mark starts. Both readings have to give the same status, or there's no package.

When your publisher marks nothing, everything is `unknown`. Don't write `current` because nothing says otherwise. `lookup` still finds the text and shows `"status": "unknown"`, so a reader knows that the file doesn't say whether it's in force. Checkable's Engine finds the text too, but it makes a citation only for text that's `current`.

#### When a BWB text has no status

The BWB marks its articles, so there `unknown` is refused as `status_unknown_in_bwb`. The line says how many articles and paragraphs have no status, why, and which ones: `2, 2(1)` is article 2 and its first paragraph. A paragraph is named when its article has no mark. What to do depends on the reason:

| The line says | What to do |
| --- | --- |
| `[reader] doesn't describe the publisher's marks` | Add the lines below |
| `the file has no '@status' on the article itself` | Look at the opening tag of the articles it names. If the mark is there under another name, correct it in `status` of both readings. If there's no mark, the publisher left it out, and there's no package with this file |
| `your own reader returns 'unknown'` | Return the publisher's mark as `status`, in the second reading too. If the file has no mark, keep `unknown`: there's no package with this file |

The BWB writes its mark on the article, as in `<artikel status="goed">`. These lines say what each word means, once for each reading. Add each `status` to the table of that name that you already have in `Source.toml`:

```toml
[reader.edition]
status = { attribute = "@status", current = ["goed"], not_yet_in_force = ["nogniet"], repealed = ["vervallen"] }

[reader.second]
status = { attribute = "@status", current = ["goed"], not_yet_in_force = ["nogniet"], repealed = ["vervallen"] }
```

Then set `status` in your `found` cases to what the file says, and update the rows in `outline.json` if you have them. Run `check-inputs` again: its `status` lines count the articles and paragraphs for each status. With `status` for one reading only, it gives `status_differs_from_second_reading`.

### The edition a file names

When a file states its own law and edition, the reader returns them, and `check-inputs` refuses the file if they differ from `Source.toml`. This catches a publisher who puts the wrong text under the right name, with digests that agree. When the file states no edition, leave `work` and `edition` out of `[reader.edition]`, or return `null` from your own reader. `check-inputs` then reports `names no edition`, and only the publisher's list ties the text to its edition.

#### The name of an edition in the BWB

The BWB names an edition by its first day and a number, such as `2025-01-01_0`. For this register the Engine makes the address in a citation from that name. With `2025-01-01` alone, the publisher sends a reader on to another edition, which can say something else. So `check-inputs` compares the address with the file in the publisher's list and with the `url` you downloaded from, and refuses a difference as `cited_address_differs`. That `url` has to be the whole address in the register, with `http` or `https`. A mirror or a missing `url` is refused too. The core can't see whether you wrote down the address you really used.

Take the name from the list with `edition = "@label"` in `[reader.list]`, and use the same name in `Source.toml` and `tests/cases.toml`. Leave `edition` out of `[reader.edition]`: the file itself states only the day. This applies to `jurisdiction = "nl"` with `register = "BWB"`. In every other register an edition is called what its own publisher calls it, which can be a day.

### Two editions for the same day

A publisher can replace an edition by another one for the same days, for instance to correct a mistake. Both stay in `Source.toml`, each with its own `shown`: the days on which the publisher showed that edition. `lookup` answers from the edition that was in force on the day you ask about and shown on the day in `--as-known-on`. Without that option it takes the day in `generated_at`, when the publisher made its list. The day of the change belongs to the new edition, so `shown` of the old one ends the day before. A case in `tests/cases.toml` can state `as_known_on` too, and needs it for an edition that was replaced.

The days in `shown` and `--as-known-on` are days in Amsterdam, because the Engine counts them there. When your publisher is in another time zone, work out the day in Amsterdam from the time it states. Then write `shown_in = "Europe/Amsterdam"` next to `generated_at`. Without it, `check-inputs` refuses a list from another zone as `shown_clock_not_stated` when an edition within your coverage was replaced or withdrawn. A time in UTC counts as another zone too. `check-inputs` can't check the conversion, so it prints `shown days rest on your conversion`. It also can't see that a country shares Amsterdam's offset for part of the year only, so convert those days yourself.

Leave `until` out of `shown` while the publisher still shows the edition. Some publishers write a day far ahead then, such as `9999-12-31`. The core refuses every `until` after the day the list was made: the Engine would tell readers that the edition was replaced.

| Outcome | Meaning |
| --- | --- |
| `not_shown` | No edition in force on that day was shown on the day in `--as-known-on` |
| `outside_knowledge` | The day in `--as-known-on` ends after the publisher made its list |
| `not_confirmed` | The edition was registered after the day in `--as-known-on`, and the register was already live at the end of that day. Or nobody knows when the publisher showed it |

A register is live from the moment the publisher adds each edition to it on publication. When you know that moment, state it for the law, next to `coverage`, as `register_live_from`, and how you know it as `register_live_from_basis`: `publisher_stated` or `inferred_from_register`. Without it, `lookup` only answers `not_confirmed` for an edition with an unknown `shown`.

When the publisher states neither when it showed an edition nor when it registered it, leave out both `shown` and `registered_at`. Any question with `--as-known-on` then gets `not_confirmed`. A question without it gets its normal answer from `lookup`. The Engine only does the same when `generated_at_basis` is `http_date`, and otherwise answers `not_confirmed` too. When the publisher gives a registration time without a time zone, that's no moment you can compare: leave out both then too, and quote the time as it stands in `inputs/PROVENANCE.md`. A withdrawn edition needs both, because the Engine refuses it without them.

Without a `shown`, the Engine only gives a text when it knows the one download the file came from. The core writes that into the package as an observation, with the `url` and `retrieved_at` from the file's entry in `inputs/retrieval.toml`. It names the publisher as the origin, so don't let it do that for a copy you got from someone else. `check-inputs` refuses an entry without a full address and a time such as `2026-12-02T10:00:00Z` as `no_single_download`.

The observation also says how that address follows from the publisher's list. For [a file from an archive](#a-file-from-an-archive) that's the address of the ZIP, so keep the ZIP in `inputs/` with a full address. An observation follows one of two ways, never both:

- The list states the address. The reader returns it as `address`, as the list writes it, and the observation has it as `catalogue_item`. It can only differ from the `url` in `inputs/retrieval.toml` by `http` or `https`. When the publisher redirected you from it, put it in `redirected_from`, in the entry of the file you downloaded.
- The list states no address, but you can work it out from what the list does state. Say how with `address_pattern`, next to the law's `coverage` in `Source.toml`:

```toml
address_pattern = "https://laws.example/{identifier}/{date}/text.html"
```

`{identifier}` is the law's identifier and `{date}` the edition's first day. When the publisher gives each edition a number of its own and uses that in its addresses, write `{edition}`, as in `https://laws.example/act/{edition}/xml`. A pattern has `{edition}`, or both of the others, and can have all three. The core takes the number from the `edition` in the publisher's row, so that has to be the `edition` in `Source.toml` too. It has to be in one row only. A row of another law with the same number counts as well, in any publisher's list of your Source, unless the pattern has `{identifier}`.

The core fills in the pattern and compares it with the `url` you downloaded from, which has to be exactly the same. The observation then has a `derived_address` instead, with the address, the pattern, the identifier, the date and the path of the list, and with `{edition}` the edition too. A derived address doesn't show that the publisher confirms the bytes, or that a missing article isn't there. Write in `inputs/PROVENANCE.md` where the pattern comes from.

| Refused as | Meaning |
| --- | --- |
| `no_catalogue_item` | The list gives no full address and there's no `address_pattern`, or the ZIP isn't there |
| `catalogue_item_not_in_list` | The reader returns an address that isn't in the list's own bytes |
| `catalogue_item_of_another_download` | The list states another address than the one you downloaded from |
| `derived_address_differs` | The pattern gives another address than the one you downloaded from |
| `derived_edition_ambiguous` | The pattern has `{edition}`, and more than one row has that edition |
| `derived_edition_not_in_list` | The reader returns an edition that isn't in the list's own bytes |
| `address_listed_and_derived` | There's an `address_pattern`, but the list states the address |
| `observation_with_another_address` | An observation you wrote yourself names another address than the core finds |
| `observation_of_another_file` | An observation you wrote yourself isn't of the file that the edition holds |

You can write an observation yourself, below the edition it's about. Do that when you want to state `member`, the name of the file inside its ZIP, because the core leaves it out:

```toml
[[works.editions.observations]]
observed_at = "2026-12-02T10:00:00Z"
origin = "publisher"
url = "https://laws.example/files/DOC_1"
member = "act.xml"
catalogue_item = "https://laws.example/files/DOC_1"
verified = false
file = { path = "inputs/DOC_1/act.xml", sha256 = "<its SHA-256>" }
```

It can only be of the file that the edition holds. Exactly one observation can have `publisher` as its `origin`. It has to be the download of these bytes, with the same `catalogue_item` or `derived_address` that the core would write. The core adds the file's size and `reading`, `index` or `unreadable` itself. The last three aren't keys in `Source.toml`.

`generated_at` can be the time of the answer itself, from its `Date` header, when the publisher states no time for its list. Say so with `generated_at_basis = "http_date"` in `[works.publisher_manifest]`. No edition can then have a `shown`, because the time of an answer doesn't say what the publisher showed before.

`check-inputs` refuses two editions that were in force and shown on the same days within your coverage, unless the publisher withdrew one and you mark it in `Source.toml`. A withdrawn edition has `held = false` and `withdrawn`:

```toml
held = false
withdrawn = { how = "item_deleted", last_seen_generated_at = "2026-11-01T09:00:00+00:00" }
```

The publisher's list has to mark that edition as withdrawn, and your reader of the list has to return the mark: [`withdrawn`](rust/README.md#describe-a-format-in-sourcetoml) in `[reader.list]`, or `withdrawn` from your own reader. Without the mark, `check-inputs` refuses the claim as `withdrawal_not_in_publisher_list`. The other way round, it refuses a marked edition without `withdrawn` as `withdrawn_in_publisher_list`. An edition that is missing from the list doesn't prove a withdrawal, because the list doesn't say whether it was ever there, when it left or why. The shared core therefore doesn't accept the Engine's third value for `how`, `removed_from_manifest`.

`last_seen_generated_at` is the `generated_at` of the last publisher's list that showed the edition as live. Leave it out when you never saw such a list. `how` is `item_deleted` with such a time, and `deleted_unseen` without one. Nothing checks that time, so write one only when you kept that earlier list. `last_seen_generated_at` has to be before `generated_at`. If it isn't, `check-inputs` refuses the edition as `withdrawn_edition_still_shown`, and you need a later list.

`shown` of a withdrawn edition has to run as long as an older edition was shown: until the older one's last day, or at least until the day in `generated_at` when the publisher still shows it. An edition is older when it was in force earlier or shown earlier. Otherwise the Engine gives the older text without naming the withdrawn edition, and `check-inputs` refuses it as `edition_passed_over`. Give the older edition its `found` case on a day when it was the only one: start `coverage` earlier, or add an `as_known_on`. On the days when a withdrawn edition and another one were both shown, `lookup` stops and names them, because only the Engine can weigh a withdrawn edition. The Engine can answer with the other edition, also when that is the older one, and names the withdrawn one. `check-inputs` prints each such pair as `withdrawn edition`. Only write `withdrawn` when the publisher shows that it took the edition back. A publisher that moves the start of an edition replaces it: leave `withdrawn` out, and end `shown` of the old one the day before the change. When you miss the file or doubt it, write only `held = false`. A lookup that reaches that edition then gives no text.

Give an edition `held = false` while no question can reach it, for instance because it began after your coverage. It can't have a `found` case, and `build-package` refuses a readable edition without one. When `shown` begins after `generated_at` and an edition you hold was in force on the same days, `check-inputs` refuses it as `edition_passed_over`, because a lookup would give the older text. End `coverage` before the new edition began.

### Editions without an end date

Some publishers state when an edition starts, but not when it ends. Then only its first day is proven. `check-inputs` refuses a longer `coverage` as `end_not_stated`, unless the publisher explains what a missing end date means. Don't fill in an end date yourself: that another edition exists doesn't say when this one stopped.

What you can do depends on that explanation:

- Without one, only the first day counts. CELLAR, the EU's repository, gives each consolidation a date and no end. Give each consolidation a Source of its own, with the publisher's full list, only that edition in `Source.toml`, and `coverage` from and until its date. A question about that day gets the edition's text, and any other day gets `outside_coverage`. Leave the files of the other editions out of `inputs/`: a file that belongs to no edition leaves every absence unproven until you mention it. For each earlier edition without an end, `check-inputs` prints `end not known`, because it may still have been in force.
- When the publisher says that an edition without an end is still in force, quote that for the law in `Source.toml`, with its source and the day you checked it:

  ```toml
  [works.open_end]
  statement = "<what the publisher says>"
  source = "<where it says so>"
  checked_on = "2026-12-22"
  ```

  `coverage` can then run until the day in `generated_at`, because a list says nothing about the days after it was made. `check-inputs` prints the statement as `days rest on your statement`, because it can't see who said it. It refuses the statement as `open_end_contradicted` when the list has a later edition that had already begun, unless the publisher showed the two on different days and `shown` says so. When the statement is refused, remove `[works.open_end]` and give each edition a Source of its own with one day, as above.

The core can't see that a list is incomplete, so freeze the publisher's whole list. A day in `coverage` on which no edition was in force is refused as `day_without_edition`.

### Days after the list was made

Some publishers write a far day, such as `9999-12-31`, when they know no end. A next edition can still come before that day, and a list made earlier doesn't show it. Copy the date as the publisher states it, and end `coverage` on the day in `generated_at`.

`check-inputs` refuses a later end of `coverage` as `end_not_proven`, or as `end_not_stated` for an edition without an end date. It accepts later days in three cases:

- The list has an edition that begins the day after the end date, and the publisher already showed it when it made the list. Add that edition to `Source.toml` with its own `shown`, also when you don't hold it. When the publisher doesn't say since when it shows the edition, it counts without a `shown` too, because the list itself has it. A withdrawn edition proves nothing. `coverage` can then run until the end date.
- An edition begins after the list was made. Its first day counts, and later days need one of the other two cases.
- You state that the end date is real, because the publisher says so, for instance in an act that expires. Quote that for the law in `Source.toml`:

  ```toml
  [works.stated_end]
  day = "2027-06-30"
  statement = "<what the publisher says>"
  source = "<where it says so>"
  checked_on = "2026-12-22"
  ```

  It only counts for an edition that ends on `day`. The core can't check your statement: it only prints it as `days rest on your statement`, and a reviewer has to compare it with the source. Never use it for a day that means "no end known".

Write `generated_at` with the publisher's own time zone, such as `-05:00`. The core takes the day as written there, because elsewhere it can already be the next day. A time in UTC doesn't say which day it was for the publisher. When `coverage` reaches the day of such a list, `check-inputs` prints `list time in UTC` if that day hadn't begun everywhere. Then check the publisher's day, and end `coverage` a day earlier if it was still the day before.

The list can be made on one day for the publisher and on another in Amsterdam, where a lookup chooses the edition. `check-inputs` refuses an edition that was shown on only one of those two days as `shown_depends_on_the_clock`, because a lookup could then give the text that was replaced. Write `generated_at` with the publisher's own offset if it was in UTC. Otherwise, use a list made later, at a time when both places have the same date.

### Two digests

Your SHA-256 in `inputs/retrieval.toml` shows that a file hasn't changed since you retrieved it. `publisher_sha512` in `Source.toml` is the digest the publisher states in its own list, and shows that you hold the file the publisher describes. Neither shows that the text is correct law.

`check-inputs` compares each edition in `Source.toml` with one row of the publisher's list: the law, the edition, the days it was in force, the file's name and the digest. The check doesn't compare `shown` and `registered_at`, so check those yourself: a wrong `shown` can pick the wrong edition. The reader of that list must return what each row states and nothing you worked out yourself. The core can't see who made the list, or whether it's complete. With a list you wrote yourself, a wrong day or digest passes when `Source.toml` has the same mistake, and a missing edition makes a lookup give the older text.

The days in force aren't compared with the law's own file, unless a reader of your own returns [`effective_from`](rust/README.md#days-references-and-other-texts). `check-inputs` then refuses an edition as `edition_begins_before_its_text` when all of its text starts later. When only some of it does, a person has to look: the line `text starts after its edition began` names each one. The line `first day not compared with the file` names an edition as soon as one article, paragraph or other text has no day or a change of unknown reach. [The core's page](rust/README.md#days-references-and-other-texts) says which statuses count.

If the publisher states no SHA-512, leave `publisher_sha512` out. Never fill in your own. `check-inputs` then reports `own digest only` with the file's SHA-256, and the package says that the publisher states none. Someone who changes the file can change its entry in `inputs/retrieval.toml` too, so compare that SHA-256 with one you noted somewhere else. Without a digest, only the name ties a file to its edition. `check-inputs` therefore refuses a file when its name fits more than one edition in the list or more than one file in `inputs/`. A list that also gives the folders can tell them apart. The Engine never says that an article is absent from an edition without a digest: it answers `not_indexed`, also where `lookup` here says `absent_in_edition`.

A catalogue can list one edition more than once, for instance once for each of its files. That's fine when the days are the same in every row and exactly one row names your file. Otherwise it's `edition_twice_in_publisher_list`.

### When the publisher's digest covers a rebuilt ZIP

Some older BWB entries give the size and SHA-512 of a ZIP containing the XML and its illustrations. If you already have that ZIP, add these paths beside `sha512` in `[reader.list]`:

```toml
size = "manifestation/metadata/size"
zip_members = "manifestation/item/subitem/@label"
```

Keep `path` on the XML. In the same edition's `file` table, set `rebuilt_zip` to the ZIP's path under `inputs/` and omit `publisher_sha512`. Record both files in `retrieval.toml` with their sizes and SHA-256. Leave the ZIP's URL and retrieval time out. Say how you rebuilt it in `PROVENANCE.md`. The core can't fetch or rebuild it.

`check-inputs` compares the ZIP with the listed size and SHA-512. It checks each illustration in order, including repeats, then compares the last member with the XML byte for byte. This reader accepts only flat, deflated archives with ZIP64 entry sizes, a classic end record and at most 64 MiB unpacked. The package keeps the ZIP as evidence. The Engine reads the XML without claiming a publisher digest for it.

### Digests in a list of their own

Some publishers state the days of their editions in one list and the digests of their files in another. CVDR, the Dutch register of local law, does. Freeze both, and name the second one next to `[works.publisher_manifest]`:

```toml
[works.digest_list]
path = "inputs/<law>/digests.xml"
url = "<its address>"
```

The core looks up the file's name from the first list in the second, and then treats the digest as if both came from one list. It refuses a name with two digests as `file_ambiguous_in_digest_list`, and two lists that disagree as `digests_differ_between_lists`. A digest in a list of its own shows which bytes have that name, and not which edition they are, so a file name that two editions share is still refused. No table under `[reader]` can describe this list. It needs a [reader in Rust or a program](rust/README.md#write-a-reader-in-python-or-another-language).

### A file from an archive

When the list only names a ZIP, such as `DOC_1`, keep the file you took out of it in a folder with that name: `inputs/DOC_1/act.xml`. Keep the ZIP in `inputs/` too, and record it with the address it came from as its `url`, or under the name in the list. `check-inputs` then unpacks the ZIP and compares the bytes: `same bytes in its archive`, or a refusal. Without the ZIP it says `archive not found`, because nothing shows where the file came from. When the list states a digest, that's the ZIP's: leave `publisher_sha512` out, and the core compares the digest with the ZIP.

### Official status

Some publishers say which form of a text is the official one, such as a PDF that a register authorised. You can record that for each file with two more keys in `inputs/retrieval.toml`, and leave them out when you don't:

| `official_status` | Meaning |
| --- | --- |
| `authorised`, `not_authorised` | What the publisher says about this very file |
| `derived` | Taken or made from another file, such as the HTML inside an EPUB. The publisher didn't judge this form itself |
| `unknown` or left out | Nobody showed it |

Except for `unknown`, `official_status_in` has the path of the recorded file that shows it: the register's own answer, or for `derived` the file it came from. The core checks that this file is there, and doesn't read the status in it. The status is what the publisher says about the text. It gives nobody permission to use it: that's what `[rights]` in `Source.toml` is about.

### XML, PDF and other formats

A reader takes a file's bytes and returns every article and paragraph with its place in those bytes and its status. When it can't read the whole file, it says so, and half a file never passes for a whole one. If you write one, keep the publisher's text out of labels, paths, case titles and error messages: the checks print those, and a CI log can be public. The example reads one invented XML format. It keeps the 2023 edition as a PDF and answers `unsupported_format`.

A law has to be XML: one outermost element, with only blanks, comments and XML instructions around it. HTML, plain text, JSON and tables aren't supported. That holds for a reader of your own too, because the core checks each edition before your reader does. When a file fails, the edition gets `unsupported_format` with one of these reasons:

| `reason` | The file |
| --- | --- |
| `law_is_html` | is a page: it has `<!DOCTYPE html>`, or its first element is `html`, `head` or `body` |
| `html_svg_or_mathml_in_law` | has an element in the namespace of XHTML, SVG or MathML, with a prefix or without |
| `stylesheet_in_law` | names an `xml-stylesheet` |
| `doctype_in_law` | has any other DOCTYPE, which can add elements and namespaces that the tags don't show |
| `law_is_not_utf8` | isn't in UTF-8, or declares an encoding other than UTF-8 or US-ASCII. The core says this about most PDFs too |
| `law_is_not_xml_1_0` | declares another version of XML, such as 1.1, where more characters can end the name of a tag |
| `law_is_not_well_formed` | isn't exactly one well-formed XML element. Examples are words outside the element, a loose `<` or `&`, tags that don't pair up, the same attribute twice, and an entity that XML doesn't define. When another reason in this table applies too, the file usually gets that one, but the core looks no further than a tag it can't read. When your own reader refuses the file too, your reason stays |

A browser can hide or change words in HTML, and the bytes don't show that. A namespace that's declared and never used is fine, and so is an element inside the law that's only called `body` or `li`. The other editions in the package still answer. This holds for laws only: a [document](PROFILES.md) can be a page in HTML.

The core finds HTML by these signs only. It doesn't see:

- elements that look like HTML and have no namespace, such as `<p class="indent">`
- HTML written as text, such as `&lt;br&gt;`. Text like `&lt;span style="display:none"&gt;` can hide words

So you have to [show which words are the law](#show-which-words-are-the-law) yourself. Inside the law, the core refuses no element for its name alone, because publishers use names such as `p` and `b` in XML of their own.

A PDF rarely stores an article as one run of readable bytes. You can still hold PDFs and check their digests. A file called `.pdf` without the mark of a PDF near its start, such as an error page, is refused as `not_a_pdf`. A damaged PDF with that mark still passes as `not read`.

A text that was never in force on a day, such as a decision or a code of conduct, isn't a law here. Describe it with [`profile = "document"`](PROFILES.md).

The Engine is Checkable Law's program that installs Sources and answers lookups. It isn't public. It comes with a separate digest check, which expects each unit to start with `<` and end with `>`.

## Build the package

```sh
core build-package <empty-folder>
```

This writes the files, an index for each edition the reader can read, and `source.json`. The format is `checkablelaw.source-manifest/0.1`, with the index `checkablelaw.source-index/0.3-trial`. With `unit = "sibling_elements"` in `[reader]`, the index also says `"unit_shape": "sibling_elements"`. When your own reader states [more about each article](rust/README.md#days-references-and-other-texts), the index is `checkablelaw.source-index/0.4-trial.2`. An Engine that doesn't know this index refuses the package. Next to `status`, the index has a field `repealed`, which the core works out from it: `true` for `repealed`, `null` for `unknown` and `false` for the other two.

The core reads every file once, checks it and packs those same bytes. A file that changes or appears while it runs doesn't get into the package. It only reads regular files. A link, a named pipe or anything else in `inputs/`, or in the place of `inputs/`, `Source.toml`, `tests/cases.toml` or `outline.json`, is refused as `not_a_regular_file`. What the pin of `source.json` covers:

| From | In the package |
| --- | --- |
| Every file recorded in `inputs/retrieval.toml` | Byte for byte, with its size and SHA-256 in `source.json` |
| `inputs/retrieval.toml` and `inputs/PROVENANCE.md` | The same. The core checks the entries of the first. In the second it only looks for the text that [names the publisher](#name-the-publisher) |
| `Source.toml`, except `[reader]` | Every value stands in `source.json`, but the file itself isn't in the package. The core adds `files`, and per edition its size and how it was read. It writes `null` for `shown`, `registered_at` and `publisher_sha512` when you leave them out |
| `outline.json` | What was proven absent stands in the index of the edition |
| `tests/cases.toml` and `[reader]` | Not in the package |

The pin says nothing about whether the publisher really gave you these files.

The Engine isn't public, so you can't install the package yourself. `lookup` only tries your reader. It refuses when the reader differs from `outline.json`, but doesn't compare the answer with `tests/cases.toml`. `build-package` does.

## Several packages in one repository

One repository can hold several packages, for instance to share a reader. The `Source.toml` in the root then only names their folders:

```toml
[workspace]
members = ["packages/en", "packages/pt"]
```

Each member is a whole package, with its own `Source.toml`, `tests/` and `inputs/`. It's a folder below the root and can't be a workspace itself. Two members can't have the same jurisdiction and name. There's one `Source.lock`, in the root, and Checkable Law's CLI writes it.

One member can't lie inside another. Keep the template's `.gitattributes` in the root: it stops Git on Windows from changing the line endings in every `inputs/` and TOML file.

Run `check-inputs`, `lookup` and `build-package` in the member's folder:

```sh
cd packages/en
../../rust/target/release/checkable-source check-inputs
```

A program in `[reader.programs]` starts in that folder too, so a shared reader is `../../reader/target/release/reader`. In the root, [`manifest`](rust/README.md#check-sourcetoml-by-itself) checks the `Source.toml` of every member at once.

## Known limitations

- `check-inputs` works in stages: damaged files first, then differences with the publisher's list, then problems in the text. Run it again after each repair.
- When the second reading stops with an error, repair that first. Other findings about the text appear only afterwards.
- A second reading that copies the reader's rules repeats its mistakes. `check-inputs` then says `read twice`. A cut-off article is still refused, because a unit has to be one whole element. With `unit = "sibling_elements"`, an article that misses a whole paragraph isn't. There, only a case, an outline made by another route or a reviewer can catch it.
- No command notices an annex in a separate file that isn't in `inputs/`, even when the law refers to it. Check whether the publisher keeps annexes apart before you state an absence.
- `not read` can also mean a mistake in your reader. Check that you only see it for files you know your reader can't read.
- `publisher_digest_mismatch` can also mean that `Source.toml` gives the wrong path for an edition.
- The core reads XML in UTF-8 only. A file in another encoding is `not read`.
- The only condition that `[rights]` can state is [naming the publisher](#name-the-publisher). Quote any other condition in `[[rights.evidence]]` and in `inputs/PROVENANCE.md`, and write `unknown` for the right it limits.

[The core's page](rust/README.md#limits) lists the limits of a description in `[reader]`.

## What doesn't update by itself

- The law. Nothing fetches new editions or notices a correction by the publisher. You retrieve the files and update `inputs/retrieval.toml`, `Source.toml`, `tests/cases.toml` and `outline.json`.
- The rights statement. Check it again when you add files.
- This template. Your repository is a copy and doesn't receive later changes. That includes the core in `rust/` and the actions in `.github/workflows/ci.yml`.

## Move from an older core

An older core read other files:

| Old file | New file |
| --- | --- |
| `facts.json` | `Source.toml`. `jurisdiction`, `register`, `language` and `profile` move into `[package]`. Leave out what was `null` |
| `reader.conf` | `[reader]` in `Source.toml`. [The core's page](rust/README.md#describe-a-format-in-sourcetoml) has the keys |
| `cases.json` | `tests/cases.toml`, with a `[[cases]]` for each case. Write `false` for `null` |
| `inputs/RETRIEVAL.tsv` | `inputs/retrieval.toml`, with a `[[files]]` for each row. Leave out what was `unknown` |
| `outline.json` | The same file. Remove it when it's `{}` |
| `source.lock` | `Source.lock`. Checkable Law's CLI writes it |

Remove the first four once you've moved what they say: the core refuses each of them as `former_file`. Also put the new names in `inputs/PROVENANCE.md`.

A core older than that had `repealed`, with `true`, `false` or `null`, where this one has `status`. If your Source still has it:

1. Describe `status` in `[reader.edition]` and `[reader.second]`, with every word your publisher uses, as [the example for the BWB](#when-a-bwb-text-has-no-status) does. `repealed = @status vervallen` named only the word for repealed. With a word missing, `check-inputs` prints `edition not read` with `unsupported_status` and the place, or only `outline_for_unreadable_file` when that edition has an outline.
2. Read the `status` lines of `check-inputs` and compare them with the files.
3. In every `found` case, replace `repealed` with `status`. `true` becomes `"repealed"`. Look up the word for the others in the file: `false` also covered text that isn't in force yet, and text without a mark.
4. Do the same for the third value in each row of `outline.json`.
5. Let a reader of your own return `status` in place of `repealed`, in both readings. When you made your Source from the earlier Python template, put its two files in `python/`, and move the pattern `ARTICLE` to `article_looks_like`.
6. For the BWB, name each edition [as the BWB does](#the-name-of-an-edition-in-the-bwb), and leave `until` out of `shown` where it says `9999-12-31`. This core refuses both.

Copy the lines about `inputs/` and TOML files from this template's `.gitattributes`. Then run `build-package`, and give the package a new `version`, because its pin changes. Commit everything in one commit, with `Source.lock` if you have one. To go back, use `git revert` on that commit, so that the core and the files it reads return together.

## Ask for a review

There is no command or form to submit a Source. Open an issue in [checkablelaw/.github](https://github.com/checkablelaw/.github/issues) with the address of your repository, the commit to review and the output of `check-inputs` and `build-package`.

A package that builds doesn't make a Source Verified. It shows that your files are unchanged and that your reader gives the answers you wrote down. A mistake that both readings make can still pass. Nothing ever checks `path` and `parents`. Someone else has to check your answers against the publisher, and also:

- whether `inputs/PROVENANCE.md` [shows which words are the law](#show-which-words-are-the-law) in every edition the reader reads
- whether the publisher means by each mark what `[reader]` says, and marks nothing in another place
- whether the second reading takes another route than the reader
- whether each part with `no_law` holds nothing anyone could ask about
- whether `article_looks_like` fits only the number of one article
- whether the reason in each mention is true for the bytes or the file it points at
- whether the publisher says what `open_end` quotes, and whether its list is complete
- whether the mark that the reader of the list returns as `withdrawn` means that the publisher took the edition back, and whether the time in `last_seen_generated_at` comes from an earlier list
- whether the end date in `stated_end` is real: the maker states it, and no check confirms it
- whether each `shown` was worked out for Amsterdam when `shown_in` says so
- whether a list with the same offset as Amsterdam comes from another country, whose clock can differ in another season
- whether an edition without an end date in `Source.toml` has none in the publisher's list either
- whether `generated_at` is when the publisher made its list, in its own time zone, and not later than you retrieved it

### Name the publisher

A licence such as CC BY lets others use the files if they name the publisher. State that in `Source.toml`, with the text they have to repeat:

```toml
[rights]
retain = "permitted"
redistribute = "permitted"
attribution = "required"

[[rights.evidence]]
statement = "Reuse is allowed under CC BY 4.0, provided the source is acknowledged."
source = "https://law.example.invalid/terms"
checked_on = "2026-12-22"
attribution = "Source: Examplia Gazette, https://law.example.invalid, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/), unchanged."
```

`statement` quotes the publisher's condition, and `attribution` is the text to repeat. The core refuses the Source unless:

- exactly one `[[rights.evidence]]` has an `attribution`. That item also has a `statement` and a `source` that aren't only spaces, and a real day in `checked_on`
- the text is one line with a letter or digit in it, without tabs or other control characters and without spaces around it, and has at most 1000 bytes in UTF-8. The Engine sends it in an HTTP header, and programs refuse one that is too long
- `inputs/PROVENANCE.md` has the same text, letter by letter, without a line break in it. It may be part of a longer line

`rights.evidence` is a list, so it has double brackets, also with one item. An `attribution` in it is refused too while the one in `[rights]` isn't `required`. With two publishers, put both names in the one text. The core doesn't know whether the text says everything the licence asks for, or whether a reader of `PROVENANCE.md` sees it. Compare the text with the licence, and look at the page the way a reader does.

`required` gives nobody a right to the files. Whether someone may pass them on depends only on `redistribute`, and whether someone may keep them only on `retain`.

[`attribution_cases.json`](rust/src/tests/attribution_cases.json) has this example, others that are valid and the ones that are refused. `pass_on` says for each whether the files may be passed on. It's `false` for rights that the core refuses.

### Show which words are the law

A new Source needs this evidence in `inputs/PROVENANCE.md` before a review can accept it:

1. Which of the publisher's formats is the legal text. Quote or link where the publisher says so.
2. Which elements hold the words of the law, with one place in a file for each.
3. That the articles and paragraphs you index hold no HTML written as text, no elements that look like HTML without a namespace, no notes by an editor and nothing else that isn't law. Say how you searched every file, and what you found.

When you can't show this for an edition, refuse it in your reader with [`unreadable`](rust/README.md#write-a-reader-in-python-or-another-language) and a reason. It then answers `unsupported_format`, and the other editions still answer. `[reader]` has no setting for this, so it takes a reader in code.

This evidence doesn't excuse a wrong answer. When a Source gives a definite answer about something it covers, such as `found` or `absent_in_edition`, and the files don't support it, the review still stops there.

## Licence

The code is under the [Apache License 2.0](LICENSE). The documentation and the invented files are under [CC BY 4.0](LICENSE-docs.txt). [The notice](NOTICE) says which is which. A publisher's files keep their own terms.

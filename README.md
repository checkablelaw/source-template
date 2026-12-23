# Checkable Law source template

A starter for a new Checkable Law Source: a publisher's files, frozen byte for byte, with a reader that finds an article in the edition that was in force on a given day. It comes with an invented law from an invented country, Examplia, so you can run it before you have any data.

You need Python 3.9 or later. To read, check and build without Python, use [the compiled core](rust/README.md), a candidate that reads this same example. The commands need no account, service, package or network. Making your own repository from this template and asking for a review take a GitHub account.

## Try it

Choose 'Use this template' on GitHub and clone your new repository, then run these commands in its folder.

1. Check the frozen files.

   ```sh
   python3 source.py check-inputs
   ```

   ```text
   ok	inputs/EX-LANTERN/EX-LANTERN_2023-01-01.pdf	own and publisher digest	not read
   ok	inputs/EX-LANTERN/EX-LANTERN_2024-01-01.xml	own and publisher digest	names its edition	read twice
   ok	inputs/EX-LANTERN/EX-LANTERN_2025-01-01.xml	own and publisher digest	names its edition	read twice
   ```

2. Look up article 2(1) on a day in 2024.

   ```sh
   python3 source.py lookup EX-LANTERN 2 2024-05-01 --paragraph 1
   ```

   ```json
   {
     "outcome": "found",
     "edition": "2024-01-01",
     "path": "/Article2/Para1",
     "start": 420,
     "end": 486,
     "repealed": false,
     "text": "<para number=\"1\">A paper lantern holds at most two candles.</para>"
   }
   ```

   `start` and `end` are byte offsets into the file. Ask for 2025-05-01 and the answer is three candles, from the next edition.

3. Run the tests. They cover the lookups in `cases.json`, damaged files and the package.

   ```sh
   python3 -m unittest discover tests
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

A damaged file gets no outcome. Every command stops with exit code 1 and names the file. [One exception](#known-limitations) is a file that `reader.py` loads on import.

## Replace the example

1. Replace the folder `inputs/EX-LANTERN/` with the publisher's files, unchanged, and the publisher's own list of editions.
2. Write a row for each file in `inputs/RETRIEVAL.tsv`: its address, when you retrieved it, its size (`wc -c <file>`) and your SHA-256 (`shasum -a 256 <file>`).
3. Describe the Source in `facts.json`: its name, jurisdiction, language and rights, and each edition with the days it was in force. Give each law one entry with all its editions. List every edition the publisher lists for the days you cover, and give one you don't hold `"held": false`.
4. Rewrite `inputs/PROVENANCE.md` for your files and `CONTRIBUTORS.md` for your repository. In `NOTICE`, keep the lines about the code and replace the ones about the example. Check that the publisher lets you redistribute the files before you make the repository public.
5. Replace `reader.py` and `tests/test_reader.py` with a reader for your publisher's formats: `read` for an edition and `read_publisher_list` for the list. Remove `witness.py` and `tests/test_witness.py` for now: every command except `build-package` works without them. Empty `outline.json` to `{}`, because the checks refuse outlines for editions you don't hold.
6. Replace the lookups in `cases.json`, as [the next section](#write-down-the-right-answers) says. A case that expects `absent_in_edition` fails the tests until step 8, because one reading can't prove an absence.
7. Add an outline to `outline.json` for each edition where you want to state that an article is absent. `check-inputs` refuses an outline for a file your reader can't read.
8. Write your own `witness.py` and its test, as [Read each file twice](#read-each-file-twice) says.
9. Run the check, the tests and `build-package` again, then replace this README.

`source.py` and `tests/test_source.py` stay as they are.

### Write down the right answers

`build-package` refuses when your reader's answer differs from `cases.json` or `outline.json`. That only proves something when you write the cases from the publisher's file, and check every line of the outline against it.

A `found` case in `cases.json` states the exact `text`, its first byte as `start`, the byte after its last one as `end`, and whether it's `repealed`. This command finds the place of a text without the reader:

```sh
python3 -c 'import sys; d = open(sys.argv[1], "rb").read(); t = sys.argv[2].encode(); print(d.count(t), d.find(t), d.find(t) + len(t))' inputs/EX-LANTERN/EX-LANTERN_2024-01-01.xml '<para number="1">A paper lantern holds at most two candles.</para>'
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

- text your reader left out, such as an annex: each annex that `witness.py` returns as its own part is a place of its own
- for an article, any part inside another article that `witness.py` returns without a number, such as a list
- for a paragraph, the text of its article outside the paragraphs, so all of an article without paragraphs
- markup, titles and other parts without law where the number occurs, for an article also inside other articles
- an article whose number doesn't fit `ARTICLE` in `witness.py`, such as `7 and 8`, `5-9` or `Final article`, or has an open end, such as `5-` or `5 ff.`: it may stand for the one you ask about
- for a paragraph, any paragraph of the same article whose label can cover several numbers, such as `2-4`, `2 and 3` or `2 ff.`; `1.2`, `1(a)` and `(2)(3)` count as one number, but `1 (a)` and `1. a` count as several
- a file in `RETRIEVAL.tsv` that belongs to no edition in `facts.json`, such as an annex the publisher keeps apart: it counts for every law and edition

The search for a number in markup and titles ignores capitals, leading zeros and a space between a digit and a letter. It misses any other spelling there: `7-a` and `7&#160;a` don't count for 7a, and `L. 121-1` doesn't count for L121-1. It doesn't work out a range either: a title such as `Articles 5-9 (lapsed)` counts for 5 and 9, but not for 7. In a label, `5 f.` counts as 5f, and a paragraph labelled `iii` or `three` doesn't count for paragraph 3. State an absence in the spelling the file uses.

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

A reader that skips an article, or ends it one byte early, gives no error: the package lacks the article or holds a cut-off text. A second reading that finds other places or numbers shows the mistake. So `build-package` refuses an edition your reader can read until `witness.py` reads it too. `check-inputs` and `lookup` work without it, and `check-inputs` then reports `read once, so no package`. An outline doesn't replace the second reading, because one copied from your reader has the same mistakes.

`witness.py` needs three things: the class `Part`, the pattern `ARTICLE` and the function `parts(data)`. For the file with the annex above, a list made by hand is enough:

```python
import hashlib
import re
from typing import NamedTuple, Optional


class Part(NamedTuple):
    start: int
    end: int
    article: Optional[str] = None
    paragraph: Optional[str] = None
    no_law: bool = False


ARTICLE = re.compile("[0-9]+")
BY_HAND = {
    # SHA-256 of the file: article 1, then the annex
    "20ec454c81b89111ab083d51043b997c73106e0a41d17f0951cc24b3d8279921": [Part(0, 21, "1"), Part(22, 47)],
}


def parts(data):
    return BY_HAND.get(hashlib.sha256(data).hexdigest())
```

For more or longer files, write a second parser. The template's original `witness.py` is one.

`parts(data)` in `witness.py` returns every article and paragraph with its place, and everything else in the file. `check-inputs` refuses an article or paragraph whose number, start or end differs between the two, one that the second reading finds more often, and any text it passes over. An article or paragraph your reader doesn't have at all is only counted, as `1 only in the second reading`, and answers `not_indexed`. Set `no_law` only on a part nobody could ask about, such as markup or a title. An annex, a preamble or a recital is a part without `no_law`. `ARTICLE` says what the number of one article looks like. When `5-9` is a range in your register, the pattern must not fit it. A pattern such as `.+` takes `5-9` for one article, and then article 7 can wrongly count as absent. Return `None` for a file without a second route.

A second script doesn't prove by itself that the second reading is independent. That reading only proves something when it takes another route than the reader: another parser, numbers from another place in the file, the publisher's table of contents or a list made by hand. The tests notice a `witness.py` that calls `read`. They don't notice one that uses another function from `reader.py` or copies its rules.

### The edition a file names

When a file states its own law and edition, `read` returns them, and `check-inputs` refuses the file if they differ from `facts.json`. This catches a publisher who puts the wrong text under the right name, with digests that agree. When the file states no edition, return `None`. `check-inputs` then reports `names no edition`, and only the publisher's list ties the text to its edition.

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

### Two digests

Your SHA-256 in `RETRIEVAL.tsv` shows that a file hasn't changed since you retrieved it. `publisher_sha512` in `facts.json` is the digest the publisher states in its own list, and shows that you hold the file the publisher describes. Neither shows that the text is correct law.

`check-inputs` compares each edition in `facts.json` with one row of the publisher's list: the law, the edition, the days it was in force, the file's name and the digest. An edition with `removed_from_manifest` has no row to compare. The check doesn't compare `shown` and `registered_at`, so check those yourself: a wrong `shown` can pick the wrong edition. `read_publisher_list(data)` in `reader.py` returns the rows. It must return what each row states and nothing you worked out yourself.

If the publisher states no SHA-512, write `null`. Never fill in your own. `check-inputs` then reports `own digest only`, and `build-package` refuses, because the package format has no way to say that a publisher states none. Without a digest, only the name ties a file to its edition. `check-inputs` therefore refuses a file when its name fits more than one edition in the list or more than one file in `inputs/`. A list that also gives the folders can tell them apart.

### XML, PDF and other formats

`read(data)` in `reader.py` takes a file's bytes and returns every article and paragraph with its place in those bytes, and whether it's repealed. When it can't read the whole file, it raises `Unreadable`, so half a file never passes for a whole one. Keep the publisher's text out of labels, paths, case titles and error messages: the checks print those, and a CI log can be public. The example reads one invented XML format. It keeps the 2023 edition as a PDF and answers `unsupported_format`.

A PDF rarely stores an article as one run of readable bytes. You can still hold PDFs and check their digests.

The Engine is Checkable Law's program that installs Sources and answers lookups. It isn't public. It comes with a separate digest check, which expects each unit to start with `<` and end with `>`. Units in any other format, such as plain text or a table with separators, fail that check even when the Engine installs the package and answers from it.

## Build the package

```sh
python3 source.py build-package <empty-folder>
```

This writes the files, an index for each edition the reader can read, and `source.json`, in the format the Engine installs.

The Engine isn't public, so you can't install the package yourself. `lookup` only tries your reader. It refuses when the reader differs from `outline.json`, but doesn't compare the answer with `cases.json`. `build-package` and the tests do.

## Known limitations

- `check-inputs` works in stages: damaged files first, then differences with the publisher's list, then problems in the text. Run it again after each repair.
- When `witness.py` stops with an error, repair that first. Other findings about the text appear only afterwards.
- A `witness.py` that copies the reader's rules repeats its mistakes. `check-inputs` then says `read twice`, the tests pass, and `build-package` can write a package with a cut-off article. A case for that article, an outline made by another route or a reviewer can still catch it.
- Without `witness.py` and an outline, `check-inputs` and the tests can pass while an article ends one byte early, and `lookup` answers with the cut-off text. Look for `read once, so no package`: only `build-package` refuses, and the CI in this template doesn't run it as a separate step.
- No command notices an annex in a separate file that isn't in `inputs/`, even when the law refers to it. Check whether the publisher keeps annexes apart before you state an absence.
- `not read` can also mean a mistake in your reader. Check that you only see it for files you know your reader can't read.
- `publisher_digest_mismatch` can also mean that `facts.json` gives the wrong path for an edition.
- If `reader.py` loads another file from `inputs/`, do that inside `read` or `read_publisher_list`. When loading a damaged file fails on import, every command stops without naming that file as damaged.
- The example reader stops with an error on XML in most multi-byte encodings, such as Shift_JIS or Big5. It can't read an edition in UTF-16 or UTF-32 either.

## What doesn't update by itself

- The law. Nothing fetches new editions or notices a correction by the publisher. You retrieve the files and update `RETRIEVAL.tsv`, `facts.json`, `cases.json` and `outline.json`.
- The rights statement. Check it again when you add files.
- This template. Your repository is a copy and doesn't receive later changes, including new versions of the actions in `.github/workflows/ci.yml`.

## Ask for a review

There is no command or form to submit a Source. Open an issue in [checkablelaw/.github](https://github.com/checkablelaw/.github/issues) with the address of your repository, the commit to review and the output of `check-inputs` and the tests.

Passing tests don't make a Source Verified. They show that your files are unchanged and that your reader gives the answers you wrote down. A mistake that both readings make can still pass. Without a case or an outline, nothing checks `repealed`, and nothing ever checks `path` and `parents`. Someone else has to check your answers against the publisher, and also:

- whether `witness.py` takes another route than `reader.py`
- whether each part with `no_law` holds nothing anyone could ask about
- whether `ARTICLE` fits only the number of one article
- whether the reason in each mention is true for the bytes or the file it points at

## Licence

The code is under the [Apache License 2.0](LICENSE). The documentation and the invented files are under [CC BY 4.0](LICENSE-docs.txt). [The notice](NOTICE) says which is which. A publisher's files keep their own terms.

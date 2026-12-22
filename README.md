# Checkable Law source template

A starter for a new Checkable Law Source: a publisher's files, frozen byte for byte, with a reader that finds an article in the edition that was in force on a given day. It comes with an invented law from an invented country, Examplia, so you can run it before you have any data.

You need Python 3.9 or later. Nothing here needs an account, a service, a package or the network.

## Try it

Choose 'Use this template' on GitHub and clone your new repository, then run these commands in its folder.

1. Check the frozen files.

   ```sh
   python3 source.py check-inputs
   ```

   ```text
   ok	inputs/EX-LANTERN/EX-LANTERN_2023-01-01.pdf	own and publisher digest
   ok	inputs/EX-LANTERN/EX-LANTERN_2024-01-01.xml	own and publisher digest
   ok	inputs/EX-LANTERN/EX-LANTERN_2025-01-01.xml	own and publisher digest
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
| `absent_in_edition` | The reader read the whole edition, and the article isn't in it | `3 2024-05-01` |
| `edition_not_held` | The edition is known, but its file isn't here | `3 2022-05-01` |
| `unsupported_format` | The file is here, and the reader can't read it | `1 2023-05-01` |
| `ambiguous_in_edition` | More than one article fits | None in the example |
| `outside_coverage` | The Source makes no claim about that day | `1 2026-01-01` |
| `work_not_in_package` | The Source doesn't have that law | Any other work |

A damaged file gets no outcome. Every command stops with exit code 1 and names the file.

## Replace the example

1. Replace the folder `inputs/EX-LANTERN/` with the publisher's files, unchanged, and the publisher's own list of editions.
2. Write a row for each file in `inputs/RETRIEVAL.tsv`: its address, when you retrieved it, its size (`wc -c <file>`) and your SHA-256 (`shasum -a 256 <file>`).
3. Describe the Source in `facts.json`: its name, jurisdiction, language and rights, and each edition with the days it was in force. Give each law one entry with all its editions. List every edition the publisher lists for the days you cover, and give one you don't hold `"held": false`.
4. Rewrite `inputs/PROVENANCE.md` for your files. In `NOTICE`, keep the lines about the code and replace the ones about the example. Check that the publisher lets you redistribute the files before you make the repository public.
5. Replace `reader.py` and `tests/test_reader.py` with a reader for your publisher's formats: `read` for an edition and `read_publisher_list` for the list.
6. Replace the lookups in `cases.json`. Take the expected answers from the publisher's own text, never from your reader's output. Keep at least one article that is there and one that isn't.
7. Run the check and the tests again, then replace this README.

`source.py` and `tests/test_source.py` stay as they are.

### Two digests

Your SHA-256 in `RETRIEVAL.tsv` shows that a file hasn't changed since you retrieved it. `publisher_sha512` in `facts.json` is the digest the publisher states in its own list, and shows that you hold the file the publisher describes. Neither shows that the text is correct law.

`check-inputs` compares each edition in `facts.json` with one row of the publisher's list: the law, the edition, the days it was in force, the file's name and the digest. It doesn't compare `shown` and `registered_at`, so check those yourself. `read_publisher_list(data)` in `reader.py` returns the rows. It must return what each row states and nothing you worked out yourself.

If the publisher states no SHA-512, write `null`. Never fill in your own. `check-inputs` then reports `own digest only`, and `build-package` refuses, because the package format has no way to say that a publisher states none. Without a digest, only the name ties a file to its edition. `check-inputs` therefore refuses a file when its name fits more than one edition in the list or more than one file in `inputs/`. A list that also gives the folders can tell them apart.

### XML, PDF and other formats

`read(data)` in `reader.py` takes a file's bytes and returns every article and paragraph with its place in those bytes. When it can't read the whole file, it raises `Unreadable`, so half a file never passes for a whole one. The example reads one invented XML format. It keeps the 2023 edition as a PDF and answers `unsupported_format`.

A PDF rarely stores an article as one run of readable bytes. You can still hold PDFs and check their digests.

The Engine is Checkable Law's program that installs Sources and answers lookups. It comes with a separate digest check, `verify-digests.sh`, which expects each unit to start with `<` and end with `>`. Units in any other format, such as plain text or a table with separators, fail that check even when the Engine installs the package and answers from it.

## Build the package

```sh
python3 source.py build-package <empty-folder>
```

This writes the files, an index for each edition the reader can read, and `source.json`, in the format the Engine installs.

The Engine isn't public, so you can't install the package yourself. `lookup` here tries your reader and is no substitute for the Engine, which also weighs when an edition was shown and registered.

## What doesn't update by itself

- The law. Nothing fetches new editions or notices a correction by the publisher. You retrieve the files and update `RETRIEVAL.tsv`, `facts.json` and `cases.json`.
- The rights statement. Check it again when you add files.
- This template. Your repository is a copy and doesn't receive later changes, including new versions of the actions in `.github/workflows/ci.yml`.

## Ask for a review

There is no command or form to submit a Source. Open an issue in [checkablelaw/.github](https://github.com/checkablelaw/.github/issues) with the address of your repository, the commit to review and the output of `check-inputs` and the tests.

Passing tests don't make a Source Verified. They show that your files are unchanged and that your reader gives the answers you wrote down. Someone else has to check those answers against the publisher.

## Licence

The code is under the [Apache License 2.0](LICENSE). The documentation and the invented files are under [CC BY 4.0](LICENSE-docs.txt). [The notice](NOTICE) says which is which. A publisher's files keep their own terms.

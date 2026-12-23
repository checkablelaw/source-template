"""Checks any Source built from this template. Keep this file; the lookups it expects are in cases.json."""

import hashlib
import itertools
import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from reader import Unreadable, read

ROOT = Path(__file__).resolve().parents[1]


def held(facts):
    return [edition for work in facts["works"] for edition in work["editions"] if edition["held"]]


def stated(case):
    outlines = json.loads((ROOT / "outline.json").read_text(encoding="utf-8"))
    return case["edition"] in outlines.get(case["work"], {})


class SourceTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.folder = Path(temporary.name)
        self.copy = self.folder / "source"
        shutil.copytree(ROOT, self.copy, ignore=shutil.ignore_patterns(".git", "__pycache__", ".DS_Store"))
        self.facts = json.loads((self.copy / "facts.json").read_text(encoding="utf-8"))

    def run_source(self, *arguments):
        return subprocess.run(
            [sys.executable, "-B", str(self.copy / "source.py"), *map(str, arguments)],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            encoding="utf-8",
        )

    def assert_refused(self, finding, *arguments):
        result = self.run_source(*(arguments or ["check-inputs"]))
        self.assertEqual((result.returncode, result.stdout), (1, ""), result.stderr)
        self.assertIn(finding, result.stderr)

    def save_facts(self):
        (self.copy / "facts.json").write_text(json.dumps(self.facts), encoding="utf-8")

    def test_every_case_gets_its_answer(self):
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        outcomes = {case["outcome"] for case in cases}
        self.assertIn("found", outcomes)
        self.assertTrue(outcomes & {"absent_in_edition", "not_indexed"}, "no case asks for an article that isn't there")
        for case in cases:
            with self.subTest(case["title"]):
                paragraph = ["--paragraph", case["paragraph"]] if "paragraph" in case else []
                result = self.run_source("lookup", case["work"], case["article"], case["as_of"], *paragraph)
                self.assertEqual(result.returncode, 0, result.stderr)
                answer = json.loads(result.stdout)
                self.assertEqual(answer["outcome"], case["outcome"])
                self.assertEqual(answer.get("edition"), case.get("edition"))
                if case["outcome"] == "found":
                    proof = ("text", "start", "end", "repealed")
                    self.assertEqual([answer[field] for field in proof], [case[field] for field in proof])

    def test_the_package_holds_the_exact_units_of_every_case(self):
        if any(edition["file"]["publisher_sha512"] is None for edition in held(self.facts)):
            self.skipTest("the publisher states no SHA-512 for an edition, so no package can be built")
        out = self.folder / "package"
        result = self.run_source("build-package", out)
        self.assertEqual(result.returncode, 0, result.stderr)
        manifest = json.loads((out / "source.json").read_text(encoding="utf-8"))
        editions = {(w["work"], e["edition"]): e for w in manifest["works"] for e in w["editions"]}
        for case in json.loads((ROOT / "cases.json").read_text(encoding="utf-8")):
            if case["outcome"] not in ("found", "absent_in_edition", "not_indexed"):
                continue
            with self.subTest(case["title"]):
                edition = editions[case["work"], case["edition"]]
                index = json.loads((out / edition["index"]).read_text(encoding="utf-8"))
                wanted = (case["article"], case.get("paragraph"))
                units = [unit for unit in index["units"] if (unit["article"], unit["paragraph"]) == wanted]
                if case["outcome"] != "found":
                    listed = {"article": wanted[0], "paragraph": wanted[1]} in index.get("absent", [])
                    self.assertEqual((units, listed), ([], case["outcome"] == "absent_in_edition"))
                    continue
                self.assertEqual(
                    [(unit["start"], unit["end"], unit["repealed"]) for unit in units],
                    [(case["start"], case["end"], case["repealed"])],
                )
                frozen = (out / edition["file"]["path"]).read_bytes()
                self.assertEqual(frozen[case["start"] : case["end"]], case["text"].encode("utf-8"))

    def reader_makes_mistake(self, change):
        """Makes read() return something else. The change is an expression over reading, for instance its units."""
        with open(self.copy / "reader.py", "a", encoding="utf-8") as reader:
            reader.write(f"\n\nright = read\n\n\ndef read(data):\n    reading = right(data)\n    return {change}\n")

    def forget_outlines(self):
        (self.copy / "outline.json").write_text("{}", encoding="utf-8")

    def test_no_package_comes_from_a_reader_with_a_wrong_place_or_status(self):
        if any(edition["file"]["publisher_sha512"] is None for edition in held(self.facts)):
            self.skipTest("the publisher states no SHA-512 for an edition, so no package can be built")
        untouched = (self.copy / "reader.py").read_bytes()
        self.forget_outlines()
        for field, change in (
            # Even a unit of one byte, at either end of the file, keeps a usable place.
            ("start", "start=u.start - 1 if u.start else 1, end=max(u.end, 2)"),
            ("end", "end=u.end + 1 if u.end < len(data) else u.end - 1, start=min(u.start, len(data) - 2)"),
            ("repealed", "repealed=not u.repealed"),
        ):
            with self.subTest(field):
                (self.copy / "reader.py").write_bytes(untouched)
                self.reader_makes_mistake(f"reading._replace(units=[u._replace({change}) for u in reading.units])")
                self.assert_refused("", "build-package", self.folder / "package")
                self.assertFalse((self.folder / "package").exists())
                # The check on bounds can refuse the build first, so ask the cases directly.
                code = "import source as s; print(s.check_cases(s.ROOT, s.load_facts(s.ROOT)))"
                command = [sys.executable, "-B", "-c", code]
                cases = subprocess.run(command, cwd=self.copy, stdout=subprocess.PIPE, encoding="utf-8")
                self.assertIn(f"\\t{field}: ", cases.stdout)

    def test_the_package_holds_the_reading_that_was_checked(self):
        if any(edition["file"]["publisher_sha512"] is None for edition in held(self.facts)):
            self.skipTest("the publisher states no SHA-512 for an edition, so no package can be built")
        with open(self.copy / "reader.py", "a", encoding="utf-8") as reader:
            reader.write(
                "\n\nfirst_time, seen = read, set()\n\n\n"
                "def read(data):\n"
                "    if data in seen:\n"
                "        return first_time(data)._replace(units=[])\n"
                "    seen.add(data)\n"
                "    return first_time(data)\n"
            )
        out = self.folder / "package"
        result = self.run_source("build-package", out)
        self.assertEqual(result.returncode, 0, result.stderr)
        manifest = json.loads((out / "source.json").read_text(encoding="utf-8"))
        for edition in held(manifest):
            if "index" in edition:
                index = json.loads((out / edition["index"]).read_text(encoding="utf-8"))
                units = read((ROOT / edition["file"]["path"]).read_bytes()).units
                self.assertEqual(index["units"], [unit._asdict() for unit in units])

    def test_a_unit_with_a_value_the_engine_cannot_use_stops_every_command(self):
        untouched = (self.copy / "reader.py").read_bytes()
        self.forget_outlines()
        for change in (
            "repealed=int(u.repealed)",
            "start=float(u.start)",
            "start=-1",
            "end=u.start",
            "end=10**9",
            "article=''",
            "paragraph=1",
            "path=None",
        ):
            with self.subTest(change):
                (self.copy / "reader.py").write_bytes(untouched)
                self.reader_makes_mistake(f"reading._replace(units=[u._replace({change}) for u in reading.units])")
                self.assert_refused("reader.py returned a unit that can't be used")
                self.assert_refused("reader.py returned", "build-package", self.folder / "package")
        (self.copy / "reader.py").write_bytes(untouched)
        self.reader_makes_mistake("reading._replace(edition='')")
        self.assert_refused("reader.py returned an empty name")

    def test_a_paragraph_passed_off_as_an_article_is_never_proven_absent(self):
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        cases = [case for case in cases if case["outcome"] == "found" and "paragraph" in case and stated(case)]
        if not cases:
            self.skipTest("no edition with an outline has a found case for a paragraph")
        untouched = (self.copy / "reader.py").read_bytes()
        for case in cases:
            with self.subTest(case["title"]):
                article, paragraph = case["article"], case["paragraph"]
                (self.copy / "reader.py").write_bytes(untouched)
                self.reader_makes_mistake(
                    f"reading._replace(units=[u._replace(article={f'{article}({paragraph})'!r}, paragraph=None) "
                    f"if (u.article, u.paragraph) == {(article, paragraph)!r} else u for u in reading.units])"
                )
                question = ["lookup", case["work"], article, case["as_of"], "--paragraph", paragraph]
                self.assert_refused("outline_differs", *question)

    def test_a_unit_the_reader_skips_is_never_proven_absent(self):
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        found = [case for case in cases if case["outcome"] == "found"]
        case = next((case for case in found if stated(case)), found[0])
        question = ["lookup", case["work"], case["article"], case["as_of"]]
        question += ["--paragraph", case["paragraph"]] if "paragraph" in case else []
        self.reader_makes_mistake(
            f"reading._replace(units=[u for u in reading.units if u.article != {case['article']!r}])"
        )
        if stated(case):
            self.assert_refused("outline_differs", *question)
            self.assert_refused("outline_differs", "build-package", self.folder / "package")
        self.forget_outlines()
        result = self.run_source(*question)
        self.assertEqual(result.returncode, 0, result.stderr)
        answer = json.loads(result.stdout)
        self.assertEqual(answer["outcome"], "not_indexed")
        # An outline copied from the reader has the same gap, and still proves nothing.
        copied = {case["work"]: {case["edition"]: answer["outline"]}}
        (self.copy / "outline.json").write_text(json.dumps(copied), encoding="utf-8")
        result = self.run_source(*question)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["outcome"], "not_indexed")

    def outlined(self):
        """Every held edition with an outline, as (work, edition, its file's bytes, the units in it)."""
        outlines = json.loads((ROOT / "outline.json").read_text(encoding="utf-8"))
        for work in self.facts["works"]:
            for edition in held({"works": [work]}):
                if edition["edition"] in outlines.get(work["work"], {}):
                    data = (ROOT / edition["file"]["path"]).read_bytes()
                    yield work["work"], edition["edition"], data, read(data).units

    def test_a_moved_start_or_end_differs_from_the_outline_without_any_case(self):
        (self.copy / "cases.json").write_text("[]", encoding="utf-8")
        untouched = (self.copy / "reader.py").read_bytes()
        for work, edition, data, units in self.outlined():
            divided = {unit.article for unit in units if unit.paragraph is not None}
            shapes = {(unit.paragraph is None, unit.article in divided): unit for unit in units}
            for unit in shapes.values():
                for field, step in (("start", -1), ("start", 1), ("end", -1), ("end", 1)):
                    moved = unit._replace(**{field: getattr(unit, field) + step})
                    if not 0 <= moved.start < moved.end <= len(data):
                        continue
                    with self.subTest(f"{edition} {unit.path} {field} {step:+d}"):
                        (self.copy / "reader.py").write_bytes(untouched)
                        self.reader_makes_mistake(
                            f"reading._replace(units=[u._replace({field}=u.{field} + {step}) "
                            f"if (u.path, u.start, u.end) == {(unit.path, unit.start, unit.end)!r} else u "
                            "for u in reading.units])"
                        )
                        self.assert_refused("outline_differs")
                        self.assert_refused("outline_differs", "build-package", self.folder / "package")

    def test_bounds_no_unit_can_have_are_refused_without_an_outline(self):
        self.forget_outlines()
        untouched = (self.copy / "reader.py").read_bytes()
        changes = {}
        for edition in held(self.facts):
            data = (ROOT / edition["file"]["path"]).read_bytes()
            try:
                units = sorted(read(data).units, key=lambda unit: unit.start)
            except Unreadable:
                continue
            for unit in units:
                if data[unit.end : unit.end + 1] in (b" ", b"\r", b"\n"):
                    changes["a space or line break at the end"] = (unit, unit.end + 1)
                if data[unit.start - 1 : unit.start] in (b" ", b"\r", b"\n"):
                    changes["a space or line break at the start"] = (unit, unit.start - 1)
                after = [other for other in units if other.start >= unit.end and other.end - other.start > 1]
                if after:
                    changes["part of the next unit"] = (unit, after[0].start + 1)
        for name, (unit, place) in changes.items():
            field = "start" if place < unit.start else "end"
            with self.subTest(name):
                (self.copy / "reader.py").write_bytes(untouched)
                self.reader_makes_mistake(
                    f"reading._replace(units=[u._replace({field}={place}) "
                    f"if (u.path, u.start, u.end) == {(unit.path, unit.start, unit.end)!r} else u "
                    "for u in reading.units])"
                )
                self.assert_refused("unit_bounds_impossible")

    def test_only_an_absence_the_outline_states_is_proven(self):
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        case = next((c for c in cases if c["outcome"] in ("found", "absent_in_edition") and stated(c)), None)
        if case is None:
            self.skipTest("no edition with an outline has a case")
        outlines = json.loads((self.copy / "outline.json").read_text(encoding="utf-8"))
        missing = outlines[case["work"]][case["edition"]]["absent"]
        missing.append({"article": "no such article", "paragraph": None})
        (self.copy / "outline.json").write_text(json.dumps(outlines), encoding="utf-8")
        for article, outcome in (("no such article", "absent_in_edition"), ("The annex", "not_indexed")):
            with self.subTest(article):
                result = self.run_source("lookup", case["work"], article, case["as_of"])
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(json.loads(result.stdout)["outcome"], outcome)
        if any(edition["file"]["publisher_sha512"] is None for edition in held(self.facts)):
            self.skipTest("the publisher states no SHA-512 for an edition, so no package can be built")
        result = self.run_source("build-package", self.folder / "package")
        self.assertEqual(result.returncode, 0, result.stderr)
        path = self.folder / "package/editions" / case["work"] / f"{case['edition']}.index.json"
        index = json.loads(path.read_text(encoding="utf-8"))
        self.assertEqual((index["complete"], index["absent"]), (False, missing))

    def test_an_outline_the_engine_could_not_use_stops_every_command(self):
        work = self.facts["works"][0]["work"]
        edition = held(self.facts)[0]["edition"]
        for outline in (
            None,
            {"lines": []},
            {"absent": []},
            {"absent": [], "lines": [], "skipped": []},
            {"absent": [], "lines": None},
            {"absent": None, "lines": []},
            {"absent": ["3"], "lines": []},
            {"absent": [{"article": "3"}], "lines": []},
            {"absent": [{"article": 3, "paragraph": None}], "lines": []},
            {"absent": [{"article": "3", "paragraph": ""}], "lines": []},
            {"absent": [{"article": "3", "paragraph": None, "part": "Annex"}], "lines": []},
        ):
            with self.subTest(outline):
                (self.copy / "outline.json").write_text(json.dumps({work: {edition: outline}}), encoding="utf-8")
                self.assert_refused(f"outline.json, {work} {edition}: ")
                self.assert_refused("outline.json, ", "build-package", self.folder / "package")

    def test_an_outline_for_an_edition_that_is_not_held_is_named(self):
        outlines = json.loads((self.copy / "outline.json").read_text(encoding="utf-8"))
        outlines["NO-SUCH-WORK"] = {"2024-01-01": {"absent": [], "lines": []}}
        (self.copy / "outline.json").write_text(json.dumps(outlines), encoding="utf-8")
        self.assert_refused("outline_without_held_edition\tNO-SUCH-WORK 2024-01-01")

    def test_a_unit_in_the_file_cannot_be_stated_absent(self):
        for work, edition, _, units in self.outlined():
            for unit in {unit.paragraph is None: unit for unit in units}.values():
                outlines = json.loads((ROOT / "outline.json").read_text(encoding="utf-8"))
                outlines[work][edition]["absent"].append({"article": unit.article, "paragraph": unit.paragraph})
                (self.copy / "outline.json").write_text(json.dumps(outlines), encoding="utf-8")
                with self.subTest(f"{edition} {unit.path}"):
                    self.assert_refused("absent_unit_is_in_file")

    def test_an_edition_without_an_outline_is_packed_as_incomplete(self):
        if any(edition["file"]["publisher_sha512"] is None for edition in held(self.facts)):
            self.skipTest("the publisher states no SHA-512 for an edition, so no package can be built")
        self.forget_outlines()
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        if any(case["outcome"] == "absent_in_edition" for case in cases):
            finding = "outcome: 'not_indexed', not 'absent_in_edition'"
            self.assert_refused(finding, "build-package", self.folder / "refused")
        cases = [case for case in cases if case["outcome"] != "absent_in_edition"]
        (self.copy / "cases.json").write_text(json.dumps(cases), encoding="utf-8")
        result = self.run_source("build-package", self.folder / "package")
        self.assertEqual(result.returncode, 0, result.stderr)
        for index in (self.folder / "package/editions").rglob("*.index.json"):
            self.assertIs(json.loads(index.read_text(encoding="utf-8"))["complete"], False)

    def test_a_file_that_names_another_edition_is_refused_even_when_every_digest_agrees(self):
        def edition_named(file):
            try:
                return read((ROOT / file["path"]).read_bytes()).edition
            except Unreadable:
                return None

        first, second = self.two_editions(lambda a, b: edition_named(a) and edition_named(b))
        self.forget_outlines()
        data = (self.copy / second["file"]["path"]).read_bytes()
        path = first["file"]["path"]
        old = (self.copy / path).read_bytes()
        (self.copy / path).write_bytes(data)
        record = self.copy / "inputs/RETRIEVAL.tsv"
        rows = [row.split("\t") for row in record.read_text(encoding="utf-8").splitlines()]
        header = rows[0]
        for row in rows[1:]:
            if row[header.index("path")] == path:
                row[header.index("bytes")] = str(len(data))
                row[header.index("sha256")] = hashlib.sha256(data).hexdigest()
        record.write_text("\n".join("\t".join(row) for row in rows) + "\n", encoding="utf-8")
        if first["file"]["publisher_sha512"]:
            first["file"]["publisher_sha512"] = hashlib.sha512(data).hexdigest()
            before, after = hashlib.sha512(old).hexdigest(), hashlib.sha512(data).hexdigest()
            self.publisher_states(sha512=f"{after!r} if row.sha512 == {before!r} else row.sha512")
        self.save_facts()
        result = self.run_source("check-inputs")
        self.assertEqual(result.returncode, 1)
        findings = [line.split("\t")[:2] for line in result.stderr.splitlines()]
        self.assertEqual(findings, [["file_names_another_edition", path]])
        self.assert_refused("file_names_another_edition", "build-package", self.folder / "package")

    def test_the_frozen_files_are_as_recorded(self):
        result = self.run_source("check-inputs")
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_one_changed_byte_stops_every_command(self):
        path = held(self.facts)[0]["file"]["path"]
        data = bytearray((self.copy / path).read_bytes())
        data[len(data) // 2] ^= 1
        (self.copy / path).write_bytes(data)
        case = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))[0]
        self.assert_refused(f"own_digest_mismatch\t{path}")
        if held(self.facts)[0]["file"]["publisher_sha512"]:
            self.assert_refused(f"publisher_digest_mismatch\t{path}")
        self.assert_refused(f"own_digest_mismatch\t{path}", "lookup", case["work"], case["article"], case["as_of"])
        self.assert_refused(f"own_digest_mismatch\t{path}", "build-package", self.folder / "package")
        self.assertFalse((self.folder / "package").exists())

    def test_a_file_that_differs_from_the_publishers_digest_is_named(self):
        file = held(self.facts)[0]["file"]
        file["publisher_sha512"] = hashlib.sha512(b"other bytes").hexdigest()
        self.save_facts()
        self.assert_refused(f"publisher_digest_mismatch\t{file['path']}")

    def publisher_states(self, **changes):
        """Makes every row of the publisher's list state something else. Each change is an expression over row."""
        changed = ", ".join(f"{field}={expression}" for field, expression in changes.items())
        with open(self.copy / "reader.py", "a", encoding="utf-8") as reader:
            reader.write(
                "\n\nas_published = read_publisher_list\n\n\n"
                "def read_publisher_list(data):\n"
                f"    return [row._replace({changed}) for row in as_published(data)]\n"
            )

    def two_editions(self, fits=lambda first, second: True):
        for work in self.facts["works"]:
            for pair in itertools.combinations([e for e in work["editions"] if e["held"]], 2):
                if fits(*(edition["file"] for edition in pair)):
                    return pair
        self.skipTest("no work holds two editions that fit this test")

    def give_files_one_name(self):
        """Moves every held file to inputs/<number>/act.file, and returns that folder's number per edition."""
        paths = [edition["file"]["path"] for edition in held(self.facts)]
        if len(set(paths)) < len(paths):
            self.skipTest("two editions share one file")
        record = self.copy / "inputs/RETRIEVAL.tsv"
        rows = record.read_text(encoding="utf-8")
        folders = {}
        for number, work in enumerate(self.facts["works"]):
            for index, edition in enumerate(work["editions"]):
                if edition["held"]:
                    old, new = edition["file"]["path"], f"inputs/{number}-{index}/act.file"
                    (self.copy / new).parent.mkdir()
                    (self.copy / old).rename(self.copy / new)
                    rows = rows.replace(f"{old}\t", f"{new}\t", 1)
                    edition["file"]["path"] = new
                    folders[work["work"], edition["edition"]] = f"{number}-{index}"
        record.write_text(rows, encoding="utf-8")
        return folders

    def swap_files(self, first, second):
        first["file"], second["file"] = second["file"], first["file"]
        self.save_facts()

    def test_files_with_one_name_and_no_publisher_digest_are_refused(self):
        self.two_editions()
        self.give_files_one_name()
        for edition in held(self.facts):
            edition["file"]["publisher_sha512"] = None
        self.save_facts()
        self.publisher_states(file="'act.file'", sha512="None")
        self.assert_refused("file_ambiguous_in_publisher_list")

    def test_a_file_two_editions_could_claim_is_refused_without_a_publisher_digest(self):
        first, second = self.two_editions(lambda a, b: Path(a["path"]).name != Path(b["path"]).name)
        path = second["file"]["path"]
        first["file"] = second.pop("file")
        second["held"] = False
        for edition in held(self.facts):
            edition["file"]["publisher_sha512"] = None
        self.save_facts()
        self.publisher_states(
            file=f"{Path(path).name!r} if row.edition == {first['edition']!r} else row.file", sha512="None"
        )
        self.assert_refused(f"file_ambiguous_in_publisher_list\t{path}")

    def test_a_file_two_works_could_claim_needs_a_publisher_digest(self):
        if any(edition["file"]["publisher_sha512"] is None for edition in held(self.facts)):
            self.skipTest("the publisher states no SHA-512 for an edition")
        work = next(work for work in self.facts["works"] if any(edition["held"] for edition in work["editions"]))
        self.facts["works"].append({**work, "work": "ANOTHER-WORK"})
        self.save_facts()
        self.reader_makes_mistake("reading._replace(work=None)")
        with open(self.copy / "reader.py", "a", encoding="utf-8") as reader:
            reader.write(
                "\n\none_work = read_publisher_list\n\n\n"
                "def read_publisher_list(data):\n"
                "    rows = one_work(data)\n"
                f"    return rows + [r._replace(work='ANOTHER-WORK') for r in rows if r.work == {work['work']!r}]\n"
            )
        result = self.run_source("check-inputs")
        self.assertEqual(result.returncode, 0, result.stderr)
        for edition in held(self.facts):
            edition["file"]["publisher_sha512"] = None
        self.save_facts()
        self.publisher_states(sha512="None")
        self.assert_refused("file_ambiguous_in_publisher_list")

    def test_an_edition_only_the_publisher_lists_is_named(self):
        for work in self.facts["works"]:
            covered = [
                edition
                for edition in work["editions"]
                if edition["in_force"]["from"] <= work["coverage"].get("until", "9999-12-31")
                and edition["in_force"].get("until", "9999-12-31") >= work["coverage"]["from"]
            ]
            if covered:
                break
        work["editions"].remove(covered[-1])
        self.save_facts()
        self.assert_refused(f"publisher_edition_left_out\t{work['work']} {covered[-1]['edition']}")

    def test_a_period_that_ends_before_it_starts_is_refused(self):
        work = self.facts["works"][0]
        for window in (work["coverage"], work["editions"][0]["in_force"]):
            good = dict(window)
            window.update({"from": "2026-01-01", "until": "2025-12-31"})
            self.save_facts()
            self.assert_refused("2026-01-01 to 2025-12-31 ends before it starts")
            window.clear()
            window.update(good)

    def test_a_period_the_publishers_list_gets_wrong_is_named(self):
        work = self.facts["works"][0]
        name = f"{work['work']} {work['editions'][0]['edition']}"
        untouched = (self.copy / "reader.py").read_bytes()
        for period in ({"from": "2025-2-01"}, {"from": "2025-01-01", "until": "2024-12-31"}, {}):
            with self.subTest(period):
                (self.copy / "reader.py").write_bytes(untouched)
                self.publisher_states(
                    in_force=f"{period!r} if row.edition == {work['editions'][0]['edition']!r} else row.in_force"
                )
                self.assert_refused(f"publisher_period_invalid\t{name}")

    def test_an_edition_listed_twice_stops_every_command(self):
        work = self.facts["works"][0]
        work["editions"].append(work["editions"][0])
        self.save_facts()
        finding = f"facts.json lists {work['work']} {work['editions'][0]['edition']} more than once"
        self.assert_refused(finding)
        self.assert_refused(finding, "build-package", self.folder / "package")

    def test_a_misspelled_end_is_refused(self):
        coverage = self.facts["works"][0]["coverage"]
        coverage["untill"] = coverage.pop("until", "2025-12-31")
        self.save_facts()
        self.assert_refused("a period has 'from' and may have 'until'")

    def test_a_path_in_the_publishers_list_tells_files_with_one_name_apart(self):
        first, second = self.two_editions()
        folders = self.give_files_one_name()
        for edition in held(self.facts):
            edition["file"]["publisher_sha512"] = None
        self.save_facts()
        self.publisher_states(file=f"{folders!r}.get((row.work, row.edition), '') + '/act.file'", sha512="None")
        result = self.run_source("check-inputs")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.swap_files(first, second)
        self.assert_refused(f"file_differs_from_publisher_list\t{first['file']['path']}")

    def test_the_publishers_digest_tells_files_with_one_name_apart(self):
        first, second = self.two_editions(
            lambda a, b: None not in (a["publisher_sha512"], b["publisher_sha512"])
            and a["publisher_sha512"] != b["publisher_sha512"]
        )
        if any(edition["file"]["publisher_sha512"] is None for edition in held(self.facts)):
            self.skipTest("the publisher states no SHA-512 for an edition")
        self.give_files_one_name()
        self.save_facts()
        self.publisher_states(file="'act.file'")
        result = self.run_source("check-inputs")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.swap_files(first, second)
        self.assert_refused(f"publisher_digest_not_in_list\t{first['file']['path']}")

    def test_only_a_whole_digest_counts_as_the_publishers(self):
        file = held(self.facts)[0]["file"]
        for digest in ("", "ab", "g" * 128, "a" * 127, 7):
            with self.subTest(digest):
                file["publisher_sha512"] = digest
                self.save_facts()
                self.assert_refused(f"{file['path']}: publisher_sha512 must be null or 128 lowercase hex digits")
                self.assert_refused("publisher_sha512 must be", "build-package", self.folder / "package")

    def test_a_date_that_is_no_calendar_day_is_refused(self):
        work = self.facts["works"][0]
        for window in (work["coverage"], work["editions"][0]["in_force"]):
            good = window["from"]
            for bad in ("", "1-1-2024", "2024-02-30", "20240101", None):
                with self.subTest(bad):
                    window["from"] = bad
                    self.save_facts()
                    self.assert_refused("isn't a day written as YYYY-MM-DD")
            window["from"] = good

    def test_our_digest_never_stands_in_for_the_publishers(self):
        file = held(self.facts)[0]["file"]
        file["publisher_sha512"] = hashlib.sha512((self.copy / file["path"]).read_bytes()).hexdigest()
        self.save_facts()
        self.publisher_states(sha512="None")
        self.assert_refused(f"publisher_digest_not_in_list\t{file['path']}")

    def test_a_digest_the_publisher_states_cannot_be_left_out(self):
        file = held(self.facts)[0]["file"]
        if file["publisher_sha512"] is None:
            self.skipTest("the publisher states no SHA-512 for the first edition")
        file["publisher_sha512"] = None
        self.save_facts()
        self.assert_refused(f"publisher_digest_left_out\t{file['path']}")

    def test_a_file_under_another_edition_is_named(self):
        first, second = self.two_editions(lambda a, b: Path(a["path"]).name != Path(b["path"]).name)
        self.swap_files(first, second)
        self.assert_refused(f"file_differs_from_publisher_list\t{first['file']['path']}")
        self.assert_refused("file_differs_from_publisher_list", "build-package", self.folder / "package")

    def test_an_edition_the_publisher_does_not_list_is_named(self):
        work = self.facts["works"][0]
        work["editions"][0]["edition"] = "unlisted"
        self.save_facts()
        self.assert_refused(f"edition_not_in_publisher_list\t{work['work']} unlisted")

    def test_other_dates_than_the_publishers_are_named(self):
        work = self.facts["works"][0]
        edition = work["editions"][0]
        edition["in_force"]["from"] = "1000-01-01"
        self.save_facts()
        self.assert_refused(f"in_force_differs_from_publisher_list\t{work['work']} {edition['edition']}")

    def test_a_work_listed_twice_stops_every_command(self):
        work = self.facts["works"][0]
        self.facts["works"].insert(0, {**work, "editions": [{**e, "held": False} for e in work["editions"]]})
        self.save_facts()
        case = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))[0]
        finding = f"facts.json lists {work['work']} more than once"
        self.assert_refused(finding)
        self.assert_refused(finding, "lookup", case["work"], case["article"], case["as_of"])
        self.assert_refused(finding, "build-package", self.folder / "package")

    def test_a_publisher_without_digests_passes_the_check_but_gets_no_package(self):
        paths = {}
        for work in self.facts["works"]:
            for edition in held({"works": [work]}):
                edition["file"]["publisher_sha512"] = None
                paths[work["work"], edition["edition"]] = edition["file"]["path"]
        if len(set(paths.values())) < len(paths):
            self.skipTest("two editions share one file")
        file = held(self.facts)[0]["file"]
        self.save_facts()
        self.publisher_states(file=f"{paths!r}.get((row.work, row.edition))", sha512="None")
        result = self.run_source("check-inputs")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"ok\t{file['path']}\town digest only\t", result.stdout)
        self.assert_refused("the publisher states no SHA-512", "build-package", self.folder / "package")

    def test_unlisted_and_missing_files_are_named(self):
        path = held(self.facts)[0]["file"]["path"]
        (self.copy / path).rename(self.copy / "inputs/stray.txt")
        self.assert_refused(f"missing_file\t{path}")
        self.assert_refused("unlisted_file\tinputs/stray.txt")

    def test_a_package_holds_the_frozen_bytes_and_builds_the_same_twice(self):
        if any(edition["file"]["publisher_sha512"] is None for edition in held(self.facts)):
            self.skipTest("the publisher states no SHA-512 for an edition, so no package can be built")
        built = []
        for name in ("first", "second"):
            out = self.folder / name
            result = self.run_source("build-package", out)
            self.assertEqual(result.returncode, 0, result.stderr)
            built.append({p.relative_to(out).as_posix(): p.read_bytes() for p in out.rglob("*") if p.is_file()})
        self.assertEqual(built[0], built[1])
        manifest = json.loads(built[0].pop("source.json").decode("utf-8"))
        self.assertEqual(
            {file["path"]: (file["size"], file["sha256"]) for file in manifest["files"]},
            {path: (len(data), hashlib.sha256(data).hexdigest()) for path, data in built[0].items()},
        )
        for edition in held(self.facts):
            path = edition["file"]["path"]
            self.assertEqual(built[0][path], (ROOT / path).read_bytes())


if __name__ == "__main__":
    unittest.main()

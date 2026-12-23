"""Checks any Source built from this template. Keep this file; the lookups it expects are in cases.json."""

import hashlib
import itertools
import json
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from typing import NamedTuple, Optional
from unittest import mock

import source
from reader import Unreadable, read
from source import Stop, choose_edition

ROOT = Path(__file__).resolve().parents[1]


def held(facts):
    return [edition for work in facts["works"] for edition in work["editions"] if edition["held"]]


def stated(case):
    outlines = json.loads((ROOT / "outline.json").read_text(encoding="utf-8"))
    return case["edition"] in outlines.get(case["work"], {})


def known(case):
    return ["--as-known-on", case["as_known_on"]] if "as_known_on" in case else []


def mention(data, place, reason):
    return {"at": list(place), "sha256": hashlib.sha256(data[slice(*place)]).hexdigest(), "reason": reason}


class LanternPart(NamedTuple):
    start: int
    end: int
    article: Optional[str] = None
    paragraph: Optional[str] = None
    no_law: bool = False
    path: str = "/any"


def place(data, text):
    return data.index(text), data.index(text) + len(text)


def lantern():
    """An invented file with its units and the parts of a second reading. Text in brackets is a list nobody divided."""
    data = b"Title 07\nArt 1 of 9 (1) Tea. loose text\nArt 2 cakes [list seven]\nAnnex I.Annex II."
    first, second = place(data, b"Art 1 of 9 (1) Tea. loose text"), place(data, b"Art 2 cakes [list seven]")
    units = [LanternPart(*first, "1"), LanternPart(*place(data, b"(1) Tea."), "1", "1"), LanternPart(*second, "2")]
    beside = [LanternPart(*place(data, text)) for text in (b"loose text", b"[list seven]", b"Annex I.", b"Annex II.")]
    markup = [LanternPart(*place(data, text), no_law=True) for text in (b"Title 07", b"Art 1 of 9")]
    return data, units, (*units, *beside, LanternPart(*place(data, b"Art 2 cakes")), *markup)


# A second reading of a register whose articles are numbered 7 or 7a.
NUMBERED = SimpleNamespace(ARTICLE=re.compile("[0-9]+[a-z]*"))


class SourceTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.folder = Path(temporary.name)
        self.copy = self.folder / "source"
        shutil.copytree(ROOT, self.copy, ignore=shutil.ignore_patterns(".git", "__pycache__", ".DS_Store"))
        self.facts = json.loads((self.copy / "facts.json").read_text(encoding="utf-8"))

    def run_source(self, *arguments):
        # Python gives these two for the way a pattern is written, which says nothing about the Source.
        quiet = ["-W", "ignore::SyntaxWarning", "-W", "ignore::FutureWarning"]
        return subprocess.run(
            [sys.executable, "-B", *quiet, str(self.copy / "source.py"), *map(str, arguments)],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            encoding="utf-8",
        )

    def assert_refused(self, finding, *arguments):
        result = self.run_source(*(arguments or ["check-inputs"]))
        self.assertEqual((result.returncode, bool(result.stdout)), (1, False), result.stderr)
        self.assertIn(finding, result.stderr)

    def why_no_package(self):
        """Why build-package refuses this Source, for a reason the README names. None when it can be built."""
        for edition in held(self.facts):
            if edition["file"]["publisher_sha512"] is None:
                return "the publisher states no SHA-512 for an edition, so no package can be built"
            data = (ROOT / edition["file"]["path"]).read_bytes()
            try:
                read(data)
            except Unreadable:
                continue
            if source.second_reading(data) is None:
                return "an edition has no second reading, so no package can be built"
        return None

    def skip_without_package(self):
        reason = self.why_no_package()
        if reason:
            self.skipTest(reason)

    def save_facts(self):
        (self.copy / "facts.json").write_text(json.dumps(self.facts), encoding="utf-8")

    def listed_editions(self, fits=lambda work, edition: True):
        """The first law with editions that fit and are in the publisher's list, so not removed from it."""
        for work in self.facts["works"]:
            removed = [e for e in work["editions"] if e.get("withdrawn", {}).get("how") == "removed_from_manifest"]
            editions = [edition for edition in work["editions"] if edition not in removed and fits(work, edition)]
            if editions:
                return work, editions
        self.skipTest("the publisher lists no edition that fits this test")

    def test_every_case_gets_its_answer(self):
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        outcomes = {case["outcome"] for case in cases}
        self.assertIn("found", outcomes)
        self.assertTrue(outcomes & {"absent_in_edition", "not_indexed"}, "no case asks for an article that isn't there")
        for case in cases:
            with self.subTest(case["title"]):
                options = ["--paragraph", case["paragraph"]] if case.get("paragraph") else []
                result = self.run_source("lookup", case["work"], case["article"], case["as_of"], *options, *known(case))
                self.assertEqual(result.returncode, 0, result.stderr)
                answer = json.loads(result.stdout)
                self.assertEqual(answer["outcome"], case["outcome"])
                self.assertEqual(answer.get("edition"), case.get("edition"))
                if case["outcome"] == "found":
                    self.assertTrue(answer["text"] == case["text"], "the text differs")
                    proof = ("start", "end", "repealed")
                    self.assertEqual([answer[field] for field in proof], [case[field] for field in proof])

    def test_the_package_holds_the_exact_units_of_every_case(self):
        self.skip_without_package()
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
                same = frozen[case["start"] : case["end"]] == case["text"].encode("utf-8")
                self.assertTrue(same, "the text differs")

    def function_returns(self, file, function, result, change):
        """Makes a function in the copy return something else: an expression over data and its result, by this name."""
        with open(self.copy / file, "a", encoding="utf-8") as code:
            # A function that calls itself gets its own answer, so the change is made once.
            code.write(
                f"\n\ndef {function}_changed_by_a_test(data, unchanged={function}):\n"
                f"    globals()[{function!r}] = unchanged\n"
                "    try:\n"
                f"        {result} = unchanged(data)\n"
                "    finally:\n"
                f"        globals()[{function!r}] = {function}_changed_by_a_test\n"
                f"    return {change}\n\n\n"
                f"{function} = {function}_changed_by_a_test\n"
            )

    def reader_makes_mistake(self, change, only_in=None):
        """Makes read() return something else, for every file or only for one with these bytes."""
        if only_in is not None:
            digest = hashlib.sha256(only_in).hexdigest()
            change = f"{change} if __import__('hashlib').sha256(data).hexdigest() == {digest!r} else reading"
        self.function_returns("reader.py", "read", "reading", change)

    def forget_outlines(self):
        (self.copy / "outline.json").write_text("{}", encoding="utf-8")

    def test_no_package_comes_from_a_reader_with_a_wrong_place_or_status(self):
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
        self.skip_without_package()
        seen = "globals().setdefault('seen_by_a_test', [])"
        self.reader_makes_mistake(f"reading._replace(units=[]) if data in {seen} or {seen}.append(data) else reading")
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
        cases = [case for case in cases if case["outcome"] == "found" and case.get("paragraph") and stated(case)]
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
                question = ["lookup", case["work"], article, case["as_of"], "--paragraph", paragraph, *known(case)]
                self.assert_refused("outline_differs", *question)

    def test_a_unit_the_reader_skips_is_never_proven_absent(self):
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        found = [case for case in cases if case["outcome"] == "found"]
        case = next((case for case in found if stated(case)), found[0])
        question = ["lookup", case["work"], case["article"], case["as_of"], *known(case)]
        question += ["--paragraph", case["paragraph"]] if case.get("paragraph") else []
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

    def test_findings_name_places_and_never_print_the_law(self):
        outlines = json.loads((self.copy / "outline.json").read_text(encoding="utf-8"))
        texts = ["a line of law from the outline"]
        for work, edition, _, _ in self.outlined():
            rows = outlines[work][edition]["lines"]
            texts += [row for row in rows if isinstance(row, str) and len(row) > 20]
            outlines[work][edition]["lines"] = [texts[0], [texts[0]], *(row for row in rows if isinstance(row, list))]
        (self.copy / "outline.json").write_text(json.dumps(outlines), encoding="utf-8")
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        # A finding names its case, and an author may use the law's own title there.
        untitled = [{**case, "title": f"case {number}"} for number, case in enumerate(cases, 1)]
        (self.copy / "cases.json").write_text(json.dumps(untitled), encoding="utf-8")
        self.reader_makes_mistake(
            "reading._replace(units=[u._replace(end=max(u.end - 1, u.start + 1), repealed=not u.repealed) "
            "for u in reading.units])"
        )
        code = (
            "import source as s; facts = s.load_facts(s.ROOT)\n"
            "for finding in s.check_inputs(s.ROOT, facts) + s.check_cases(s.ROOT, facts): print(*finding)"
        )
        command = [sys.executable, "-B", "-c", code]
        result = subprocess.run(command, cwd=self.copy, stdout=subprocess.PIPE, encoding="utf-8")
        self.assertIn("answer_differs_from_case", result.stdout)
        self.assertEqual("outline_differs" in result.stdout, bool(list(self.outlined())))
        for text in texts:
            shown = text in result.stdout or json.dumps(text, ensure_ascii=False)[1:-1] in result.stdout
            self.assertFalse(shown, "a finding prints a line of the file or the outline")
        for text in [case["text"] for case in cases if case["outcome"] == "found" and len(case["text"]) > 20]:
            self.assertFalse(repr(text[:-1])[1:-1] in result.stdout, "a finding prints the text of a case")

    def test_a_record_in_another_encoding_is_named(self):
        for name in ("facts.json", "outline.json", "inputs/RETRIEVAL.tsv", "cases.json"):
            good = (self.copy / name).read_bytes()
            # Without a byte order mark, UTF-16 can pass for UTF-8 with a NUL after each letter.
            for encoding in ("utf-16", "utf-16-le"):
                with self.subTest(f"{name} {encoding}"):
                    command = ["check-inputs"]
                    if name == "cases.json":
                        self.skip_without_package()
                        command = ["build-package", self.folder / "package"]
                    (self.copy / name).write_bytes(good.decode("utf-8").encode(encoding))
                    self.assert_refused(f"{name}: ", *command)
            (self.copy / name).write_bytes(good)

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
                            "for u in reading.units])",
                            only_in=data,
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
                    changes["a space or line break at the end"] = (data, unit, unit.end + 1)
                if data[unit.start - 1 : unit.start] in (b" ", b"\r", b"\n"):
                    changes["a space or line break at the start"] = (data, unit, unit.start - 1)
                after = [other for other in units if other.start >= unit.end and other.end - other.start > 1]
                if after:
                    changes["part of the next unit"] = (data, unit, after[0].start + 1)
        for name, (data, unit, place) in changes.items():
            field = "start" if place < unit.start else "end"
            with self.subTest(name):
                (self.copy / "reader.py").write_bytes(untouched)
                self.reader_makes_mistake(
                    f"reading._replace(units=[u._replace({field}={place}) "
                    f"if (u.path, u.start, u.end) == {(unit.path, unit.start, unit.end)!r} else u "
                    "for u in reading.units])",
                    only_in=data,
                )
                self.assert_refused("unit_bounds_impossible")

    def test_only_an_absence_the_outline_states_is_proven(self):
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        case = next((c for c in cases if c["outcome"] in ("found", "absent_in_edition") and stated(c)), None)
        if case is None:
            self.skipTest("no edition with an outline has a case")
        outlines = json.loads((self.copy / "outline.json").read_text(encoding="utf-8"))
        missing = outlines[case["work"]][case["edition"]]["absent"]
        _, _, data, units = next(row for row in self.outlined() if row[:2] == (case["work"], case["edition"]))
        article_99, article_98 = self.numbers_nobody_uses(data, units)
        proven = [{"article": article_99, "paragraph": None}, {"article": article_98, "paragraph": "1"}]
        loose = source.loose_files(ROOT, self.facts)
        proven_before = [a for a in missing if source.unproven(data, units, missing, a, loose) is None]
        missing += [self.accounted_for(data, units, absent) for absent in proven]
        no_number = "The annex that no register numbers"
        if not (source.witness and source.witness.ARTICLE.fullmatch(no_number)):
            missing.append({"article": no_number, "paragraph": None})
        (self.copy / "outline.json").write_text(json.dumps(outlines), encoding="utf-8")
        yes = "absent_in_edition" if source.second_reading(data) else "not_indexed"
        for article, paragraph, outcome in (
            (article_99, [], yes),
            (article_99, ["--paragraph", "1"], "not_indexed"),
            (article_98, [], "not_indexed"),
            (article_98, ["--paragraph", "1"], yes),
            (no_number, [], "not_indexed"),
        ):
            with self.subTest((article, paragraph)):
                result = self.run_source("lookup", case["work"], article, case["as_of"], *paragraph, *known(case))
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(json.loads(result.stdout)["outcome"], outcome)
        self.skip_without_package()
        result = self.run_source("build-package", self.folder / "package")
        self.assertEqual(result.returncode, 0, result.stderr)
        path = self.folder / "package/editions" / case["work"] / f"{case['edition']}.index.json"
        index = json.loads(path.read_text(encoding="utf-8"))
        expected = [{"article": a["article"], "paragraph": a["paragraph"]} for a in proven_before] + proven
        self.assertEqual((index["complete"], index["absent"]), (False, expected))

    def numbers_nobody_uses(self, data, units):
        """Two article numbers that look like this register's own and that this Source names nowhere."""
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        outlines = json.loads((ROOT / "outline.json").read_text(encoding="utf-8"))
        named = {case["article"] for case in cases} | {unit.article for unit in units}
        named |= {a["article"] for law in outlines.values() for stated in law.values() for a in stated["absent"]}
        named |= {part.article for part in source.second_reading(data) or [] if part.article}
        used = {source.spelled(article) for article in named}
        numbered = {unit.article for unit in units if re.search("[0-9]", unit.article)}
        shapes = sorted({re.sub("[0-9]+", "\0", article, count=1) for article in numbered})
        tries = itertools.chain(range(9001, 9999), range(1, 9001))
        pattern = source.witness.ARTICLE if source.witness else re.compile(".+")
        found = {}
        for number in (shape.replace("\0", str(n)) for n in tries for shape in shapes):
            if source.spelled(number) not in used and pattern.fullmatch(number):
                found.setdefault(source.spelled(number), number)
            if len(found) == 2:
                return list(found.values())
        self.skipTest("this test can't make up two article numbers in this register's form")

    def accounted_for(self, data, units, absent):
        """The absence with a mention for each place to check, as an author would add after reading them."""
        parts = source.second_reading(data)
        places = source.places_to_check(data, units, parts, absent) if parts else []
        mentions = [mention(data, place, f"{absent['article']} test reason {n}") for n, place in enumerate(places)]
        mentions += self.loose_files_read(f"{absent['article']} test reason") if parts else []
        return {**absent, "mentions": mentions} if mentions else absent

    def loose_files_read(self, reason):
        """A mention for each recorded file that this Source ties to no edition."""
        loose = source.loose_files(ROOT, self.facts).items()
        return [{"file": path, "sha256": digest, "reason": f"{reason} for {path}"} for path, digest in loose]

    def second_reading_becomes(self, change):
        """Makes parts() return something else. The change is an expression over found, the parts, and data."""
        self.function_returns("witness.py", "parts", "found", f"None if found is None else {change}")

    def needs_second_reading(self):
        for work in self.facts["works"]:
            for edition in held({"works": [work]}):
                data = (ROOT / edition["file"]["path"]).read_bytes()
                try:
                    units = read(data).units
                except Unreadable:
                    continue
                if source.second_reading(data):
                    return work, edition, data, units
        self.skipTest("no edition has a second reading yet, so none can be packed")

    def test_only_a_package_needs_a_second_reading(self):
        self.needs_second_reading()
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        untouched = (self.copy / "witness.py").read_bytes()
        for name in ("no witness.py", "None"):
            with self.subTest(name):
                (self.copy / "witness.py").write_bytes(untouched)
                self.second_reading_becomes("None")
                if name == "no witness.py":
                    (self.copy / "witness.py").unlink()
                result = self.run_source("check-inputs")
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn("read once, so no package", result.stdout)
                for case in cases:
                    options = ["--paragraph", case["paragraph"]] if case.get("paragraph") else []
                    question = ["lookup", case["work"], case["article"], case["as_of"], *options, *known(case)]
                    result = self.run_source(*question)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    outcome = case["outcome"]
                    wanted = "not_indexed" if outcome == "absent_in_edition" else outcome
                    self.assertEqual(json.loads(result.stdout)["outcome"], wanted)
                if all(edition["file"]["publisher_sha512"] for edition in held(self.facts)):
                    self.assert_refused("no_second_reading", "build-package", self.folder / "package")
                    self.assertFalse((self.folder / "package").exists())

    def test_an_outline_copied_from_the_reader_is_no_second_reading(self):
        work, edition, data, units = self.needs_second_reading()

        def can_end_earlier(unit):
            last_two = data[unit.end - 2 : unit.end]
            shares_its_end = any(o != unit and o.end == unit.end and o.start >= unit.start for o in units)
            return unit.end - unit.start > 1 and last_two.strip() == last_two and not shares_its_end

        unit = next(filter(can_end_earlier, units), None)
        if unit is None:
            self.skipTest("no unit in this edition can end one byte earlier and still look right")
        self.reader_makes_mistake(
            "reading._replace(units=[u._replace(end=u.end - 1) "
            f"if (u.path, u.start, u.end) == {(unit.path, unit.start, unit.end)!r} else u for u in reading.units])",
            only_in=data,
        )
        code = (
            "import json, source as s; from reader import read\n"
            f"data = open({edition['file']['path']!r}, 'rb').read(); lines = s.outline(data, read(data).units)\n"
            f"stated = {{{work['work']!r}: {{{edition['edition']!r}: {{'absent': [], 'lines': lines}}}}}}\n"
            "open('outline.json', 'w', encoding='utf-8').write(json.dumps(stated))"
        )
        subprocess.run([sys.executable, "-B", "-c", code], cwd=self.copy, check=True)
        self.assert_refused("unit_differs_from_second_reading")
        self.second_reading_becomes("None")
        self.assertEqual(self.run_source("check-inputs").returncode, 0)
        if all(edition["file"]["publisher_sha512"] for edition in held(self.facts)):
            self.assert_refused("no_second_reading", "build-package", self.folder / "package")

    def test_a_moved_start_or_end_differs_from_the_second_reading_without_outline_or_case(self):
        _, _, data, units = self.needs_second_reading()
        (self.copy / "cases.json").write_text("[]", encoding="utf-8")
        self.forget_outlines()
        untouched = (self.copy / "reader.py").read_bytes()
        divided = {unit.article for unit in units if unit.paragraph is not None}
        for unit in {(unit.paragraph is None, unit.article in divided): unit for unit in units}.values():
            half = (unit.start + unit.end + 1) // 2
            for start, end in ((-1, 0), (1, 0), (0, -1), (0, 1), (0, half - unit.end)):
                moved = (unit.start + start, unit.end + end)
                if not 0 <= moved[0] < moved[1] <= len(data) or moved == (unit.start, unit.end):
                    continue
                with self.subTest(f"{unit.path} {start:+d} {end:+d}"):
                    (self.copy / "reader.py").write_bytes(untouched)
                    self.reader_makes_mistake(
                        f"reading._replace(units=[u._replace(start={moved[0]}, end={moved[1]}) "
                        f"if (u.path, u.start, u.end) == {(unit.path, unit.start, unit.end)!r} else u "
                        "for u in reading.units])",
                        only_in=data,
                    )
                    self.assert_refused("unit_differs_from_second_reading")
                    self.assert_refused("", "build-package", self.folder / "package")

    def test_the_second_reading_does_not_use_the_reader(self):
        _, _, data, _ = self.needs_second_reading()
        with open(self.copy / "reader.py", "a", encoding="utf-8") as reader:
            reader.write("\n\ndef read(data):\n    raise AssertionError('witness.py used the reader')\n")
        path = self.folder / "edition"
        path.write_bytes(data)
        code = (
            "import sys, reader, witness\n"
            "print(sorted(repr(tuple(part)) for part in witness.parts(open(sys.argv[1], 'rb').read())))"
        )
        command = [sys.executable, "-B", "-c", code, str(path)]
        pipes = {"stdout": subprocess.PIPE, "stderr": subprocess.PIPE, "encoding": "utf-8"}
        result = subprocess.run(command, cwd=self.copy, **pipes)
        self.assertEqual(result.returncode, 0, "witness.py used the reader")
        self.assertEqual(result.stdout.strip(), str(sorted(repr(tuple(part)) for part in source.witness.parts(data))))

    def test_a_second_reading_that_cannot_be_used_stops_every_command(self):
        self.needs_second_reading()
        untouched = (self.copy / "witness.py").read_bytes()
        for change in (
            "7",
            "iter(found)",
            "[tuple(part) for part in found]",
            "[p._replace(start=float(p.start)) for p in found]",
            "[p._replace(start=True) for p in found]",
            "[p._replace(start=-1) for p in found]",
            "[p._replace(end=p.start) for p in found]",
            "[p._replace(end=10**9) for p in found]",
            "[p._replace(article='') for p in found]",
            "[p._replace(article=1) for p in found]",
            "[p._replace(article=None, paragraph='1') for p in found]",
            "[p._replace(no_law=1) for p in found]",
            "[p._replace(no_law=True) for p in found]",
            "found + [Part(0, len(data), no_law=True)]",
            "[Part(0, 2), Part(1, 3)]",
            "int(data[:0])",
            "__import__('sys').exit(0)",
        ):
            with self.subTest(change):
                (self.copy / "witness.py").write_bytes(untouched)
                self.second_reading_becomes(change)
                self.assert_refused("witness.py")
                self.assertNotIn("Traceback", self.run_source("check-inputs").stderr)
        # parts() may use ARTICLE itself, and would then stop first.
        wrong_pattern = b"\n\nARTICLE = '.*'\n\n\ndef parts(data):\n    return []\n"
        (self.copy / "witness.py").write_bytes(untouched + wrong_pattern)
        self.assert_refused("witness.py: ARTICLE")
        for line, error in (
            ("(", "SyntaxError"),
            ("import no_such_helper", "ModuleNotFoundError"),
            ("raise SystemExit(0)", "SystemExit"),
        ):
            with self.subTest(line):
                (self.copy / "witness.py").write_bytes(untouched + f"\n\n{line}\n".encode("utf-8"))
                self.assert_refused(f"witness.py can't be loaded: {error}")
                self.assertNotIn("Traceback", self.run_source("check-inputs").stderr)
        (self.copy / "witness.py").write_bytes(untouched)
        self.second_reading_becomes("[]")
        self.assert_refused("part_of_file_unaccounted")

    def test_an_error_in_the_second_reading_never_prints_the_law(self):
        self.needs_second_reading()
        untouched = (self.copy / "witness.py").read_bytes()
        for change, error in (
            ("{}[data.decode('utf-8', 'replace')]", "KeyError"),
            ("__import__('json').loads('{' + data.decode('utf-8', 'replace'))", "JSONDecodeError"),
        ):
            with self.subTest(error):
                (self.copy / "witness.py").write_bytes(untouched)
                self.second_reading_becomes(change)
                result = self.run_source("check-inputs")
                self.assertEqual(result.returncode, 1)
                self.assertRegex(result.stderr, rf"\Awitness\.py stopped with {error} at witness\.py:[0-9]+\n\Z")

    def test_a_part_only_the_second_reading_finds_is_counted(self):
        _, _, data, units = self.needs_second_reading()
        self.forget_outlines()
        untouched = (self.copy / "reader.py").read_bytes()
        labels = [(unit.article, unit.paragraph) for unit in units]
        again = [(part.article, part.paragraph) for part in source.second_reading(data) if part.article]
        for name, skipped in (
            ("an article", [label for label in labels if label[0] == labels[0][0]]),
            ("a paragraph", [label for label in labels if label[1] is not None][:1]),
        ):
            if not skipped:
                continue
            with self.subTest(name):
                (self.copy / "reader.py").write_bytes(untouched)
                self.reader_makes_mistake(
                    "reading._replace(units=[u for u in reading.units "
                    f"if (u.article, u.paragraph) not in {skipped!r}])"
                )
                result = self.run_source("check-inputs")
                self.assertEqual(result.returncode, 0, result.stderr)
                left = set(labels) - set(skipped)
                count = sum(label not in left for label in again)
                self.assertIn(f"read twice, {count} only in the second reading", result.stdout)

    # The next tests use an invented file and both readings of it, so they hold for a Source in any format.

    def test_every_place_where_an_article_could_still_be_is_named(self):
        data, units, parts = lantern()
        around = [b"Annex I.", b"Annex II."]
        for absent, wanted in (
            (("8", None), [b"loose text", b"Art 2 cakes", b"[list seven]", *around]),
            (("7", None), [b"Title 07", b"loose text", b"Art 2 cakes", b"[list seven]", *around]),
            (("9", None), [b"Art 1 of 9", b"loose text", b"Art 2 cakes", b"[list seven]", *around]),
            (("007", None), [b"Title 07", b"loose text", b"Art 2 cakes", b"[list seven]", *around]),
            (("1", "7"), [b"loose text", *around]),
            (("1", "9"), [b"Art 1 of 9", b"loose text", *around]),
            (("2", "7"), [b"Art 2 cakes", b"[list seven]", *around]),
        ):
            with self.subTest(absent), mock.patch.object(source, "witness", NUMBERED):
                absent = {"article": absent[0], "paragraph": absent[1]}
                places = source.places_to_check(data, units, parts, absent)
                self.assertEqual([data[slice(*place)] for place in places], wanted)

    def test_a_label_that_can_hold_several_numbers_is_a_place(self):
        data = b"Art A (1) Tea. (P) Cake.\nArt B Milk."
        a, b = place(data, b"Art A (1) Tea. (P) Cake."), place(data, b"Art B Milk.")
        first, second = place(data, b"(1) Tea."), place(data, b"(P) Cake.")
        for label, paragraph, absent, wanted in (
            ("7 and 8", "2", ("7", None), [b]),
            ("7 and 8", "2", ("8", None), [b]),
            ("5-9", "2", ("7", None), [b]),
            ("5–9", "2", ("7", None), [b]),
            ("5-9", "2", ("7", "1"), [b]),
            ("5-9", "2", ("1", "3"), [b]),
            ("Final article", "2", ("7", None), [b]),
            *((label, "2", ("7", None), [b]) for label in ("5-", "5 -", "5–", "-9", "5..", "(5-)")),
            *((label, "2", ("7", None), [b]) for label in ("5 ff.", "5ff", "5 ev", "5 e.v.", "5 onwards")),
            *(("70", label, ("1", "3"), [second]) for label in ("2-", "2 –", "-4", "2+", "2..", "(2-)")),
            *(("70", label, ("1", "3"), [second]) for label in ("2 ff.", "2ff", "2 ev", "2 e.v.", "2 onwards")),
            ("7bis", "2", ("7", None), []),
            ("7 bis", "2", ("7", None), []),
            ("7f", "2", ("7", None), []),
            ("7 A.", "2", ("7", None), []),
            ("70", "2 bis", ("1", "3"), []),
            ("70", "2.", ("1", "3"), []),
            ("70", "2°", ("1", "3"), []),
            ("70", "2-4", ("7", None), []),
            ("70", "2-4", ("1", "3"), [second]),
            ("70", "2 and 3", ("1", "3"), [second]),
            ("70", "2..4", ("1", "3"), [second]),
            ("70", "1.2-1.4", ("1", "1.3"), [second]),
            ("70", "2 a", ("1", "3"), []),
            ("70", "1.2", ("1", "3"), []),
            ("70", "(1)(b)", ("1", "3"), []),
            ("70", "2-4", ("70", "3"), []),
        ):
            with self.subTest(f"{label}, {paragraph}, {absent}"), mock.patch.object(source, "witness", NUMBERED):
                units = [LanternPart(*a, "1"), LanternPart(*first, "1", "1"), LanternPart(*second, "1", paragraph)]
                units.append(LanternPart(*b, label))
                markup = LanternPart(*place(data, b"Art A"), no_law=True)
                absent = {"article": absent[0], "paragraph": absent[1]}
                places = source.places_to_check(data, units, (*units, markup), absent)
                # Article 70 has no paragraphs, so all of it is a place for one of its own.
                self.assertEqual(places, [b] if absent["article"] == "70" else wanted)

    def test_a_recorded_file_of_no_edition_leaves_every_absence_unproven(self):
        work, edition, data, units = self.needs_second_reading()
        article = self.numbers_nobody_uses(data, units)[0]
        annex, path = b"Article seven. Seals sleep here.", "inputs/annex-of-a-test"
        (self.copy / path).write_bytes(annex)
        record = self.copy / "inputs/RETRIEVAL.tsv"
        rows = record.read_text(encoding="utf-8").rstrip("\n") + "\n"
        digest = hashlib.sha256(annex).hexdigest()
        values = {"path": path, "bytes": str(len(annex)), "sha256": digest}
        row = "\t".join(values.get(column, "-") for column in rows.splitlines()[0].split("\t")) + "\n"
        record.write_text(rows + row, encoding="utf-8")
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        cases = [case for case in cases if case["outcome"] != "absent_in_edition"]
        (self.copy / "cases.json").write_text(json.dumps(cases), encoding="utf-8")
        case = next((c for c in cases if (c["work"], c.get("edition")) == (work["work"], edition["edition"])), None)
        if case is None:
            self.skipTest("no case asks for the edition with a second reading")
        whole_file = {"file": path, "sha256": digest, "reason": "the annex only tells where seals sleep"}
        for name, mentions, finding in (
            ("not accounted for", [], f"such as the whole file {path}"),
            ("another digest", [{**whole_file, "sha256": "0" * 64}], "another SHA-256"),
            ("a file that is no place", [whole_file, {**whole_file, "file": "inputs/none"}], "isn't one to check"),
            ("accounted for", [whole_file], None),
        ):
            with self.subTest(name):
                absent = self.accounted_for(data, units, {"article": article, "paragraph": None})
                absent["mentions"] = absent.get("mentions", []) + mentions
                stated = {"absent": [absent], "lines": source.outline(data, units)}
                outlines = {work["work"]: {edition["edition"]: stated}}
                (self.copy / "outline.json").write_text(json.dumps(outlines), encoding="utf-8")
                result = self.run_source("check-inputs")
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(finding or f"the whole file {path}", result.stdout)
                self.assertEqual("absence not proven" in result.stdout, bool(finding))
                result = self.run_source("lookup", work["work"], article, case["as_of"], *known(case))
                self.assertEqual(result.returncode, 0, result.stderr)
                outcome = "not_indexed" if finding else "absent_in_edition"
                self.assertEqual(json.loads(result.stdout)["outcome"], outcome)
                if self.why_no_package() is None:
                    out = self.folder / name
                    result = self.run_source("build-package", out)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    index = out / "editions" / work["work"] / f"{edition['edition']}.index.json"
                    listed = [] if finding else [{"article": article, "paragraph": None}]
                    self.assertEqual(json.loads(index.read_text(encoding="utf-8"))["absent"], listed)

    def test_a_title_with_the_number_is_a_place_however_it_is_written(self):
        for title, article, counts in (
            ("Article 7", "7", True),
            ("Article 107", "7", False),
            ("Article 70", "7", False),
            ("ARTICLE IV", "iv", True),
            ("Article 7Α", "7Α", True),
            ("Article 7Б", "7б", True),
            ("Article 7 a", "7a", True),
            ("Article 7a", "7 A", True),
            ("Articles 3 and 4", "4", True),
            ("Articles 3 and 4", "3a", False),
        ):
            with self.subTest(f"{title}, {article}"):
                data = title.encode("utf-8")
                parts = [LanternPart(0, len(data), no_law=True)]
                places = source.places_to_check(data, [], parts, {"article": article, "paragraph": None})
                self.assertEqual(places, [(0, len(data))] if counts else [])

    def test_text_between_the_parts_inside_a_part_is_unaccounted(self):
        parts = [LanternPart(0, 11), LanternPart(0, 3), LanternPart(8, 11)]
        self.assertEqual(source.unaccounted(b"one two  six", parts), [(4, 7), (11, 12)])

    def test_a_reader_that_disagrees_with_the_second_reading_is_refused(self):
        data, units, parts = lantern()
        again = parts + (LanternPart(*place(data, b"Annex I."), "2"),)
        again_1 = parts + (LanternPart(*place(data, b"Annex I."), "1", "1"),)
        renumbered = [units[0], units[1]._replace(paragraph="2"), units[2]]

        def article_2_becomes(label):
            return [[r._replace(article=label) if r.article == "2" else r for r in rows] for rows in (units, parts)]

        for name, read_once, read_again, absent, finding in (
            ("nothing wrong", units, parts, ("8", None), None),
            ("another article number", [units[0]._replace(article="3"), *units[1:]], parts, None, "unit_differs"),
            ("another paragraph number", renumbered, parts, None, "unit_differs"),
            ("an article read once and found twice", units, again, None, "unit_twice_in_second_reading"),
            ("a paragraph read once and found twice", units, again_1, None, "unit_twice_in_second_reading"),
            ("1.2 beside 1.02", *article_2_becomes("1.02"), ("1.2", None), None),
            ("1 2 beside 12", *article_2_becomes("12"), ("1 2", None), None),
            ("an absent article only the second reading has", units[:2], parts, ("2", None), "absent_unit_in"),
            ("an absent paragraph only the second reading has", units[::2], parts, ("1", "1"), "absent_unit_in"),
            ("another spelling of an article", units, parts, ("02.", None), "absent_unit_in"),
            ("another spelling of a paragraph", units, parts, ("1", "(01)"), "absent_unit_in"),
            ("another paragraph of the same article", units, parts, ("1", "2"), None),
            ("a space before the letter", *article_2_becomes("2a"), ("2 A", None), "absent_unit_in"),
            ("a number with a letter", units, parts, ("2a", None), None),
            ("a number with a star", units, parts, ("2*", None), None),
        ):
            with self.subTest(name), mock.patch.object(source, "second_reading", lambda _: read_again):
                stated = {"absent": [{"article": absent[0], "paragraph": absent[1]}]} if absent else None
                codes = [code for code, _ in source.check_second_reading(data, read_once, stated)]
                self.assertEqual(len(codes), 1 if finding else 0, codes)
                self.assertTrue(not finding or codes[0].startswith(finding), codes)

    def test_a_place_and_reason_repeated_for_another_article_prove_neither(self):
        data, units, parts = lantern()

        def entry(article, reason):
            absent = {"article": article, "paragraph": None}
            places = source.places_to_check(data, units, parts, absent)
            return {**absent, "mentions": [mention(data, at, f"{reason} {n}") for n, at in enumerate(places)]}

        with mock.patch.multiple(source, second_reading=lambda _: parts, witness=NUMBERED):
            own = [entry("8", "holds no article 8"), entry("6", "holds no article 6")]
            copied = [entry("8", "nobody read this"), entry("6", "Nobody  read THIS")]
            self.assertEqual([source.unproven(data, units, own, absent, {}) for absent in own], [None, None])
            for absent in copied:
                self.assertIn("another entry", source.unproven(data, units, copied, absent, {}))
            annex = {"article": "9 annex", "paragraph": None}
            self.assertIn("isn't an article number", source.unproven(data, units, [annex], annex, {}))

    def test_a_repeated_reason_counts_in_no_command_and_no_package(self):
        self.needs_second_reading()
        # Whatever this file holds beside its articles now counts as text the reader left out.
        self.second_reading_becomes("[p._replace(no_law=False) for p in found]")
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        cases = [case for case in cases if case["outcome"] != "absent_in_edition"]
        (self.copy / "cases.json").write_text(json.dumps(cases), encoding="utf-8")
        files = {(work["work"], e["edition"]): e["file"]["path"] for work, e in source.held_editions(self.facts)}
        for case in (case for case in cases if case["outcome"] == "found"):
            data = (ROOT / files[case["work"], case["edition"]]).read_bytes()
            if source.second_reading(data):
                break
        else:
            self.skipTest("no found case in an edition with a second reading")
        units = read(data).units
        parts = [part._replace(no_law=False) for part in source.second_reading(data)]
        articles = self.numbers_nobody_uses(data, units)
        places = source.places_to_check(data, units, parts, {"article": articles[0], "paragraph": None})
        if not places:
            self.skipTest("this edition has nothing beside its articles")
        for name, reason, proven in (
            ("own reasons", lambda article, n: f"{article} test reason {n}", True),
            ("all repeated", lambda article, n: f"one test reason {n}", False),
            ("one repeated", lambda article, n: f"{article if n else 'one'} test reason {n}", False),
        ):
            with self.subTest(name):
                absences = [
                    {
                        "article": article,
                        "paragraph": None,
                        "mentions": [mention(data, at, reason(article, n)) for n, at in enumerate(places)]
                        + self.loose_files_read(article),
                    }
                    for article in articles
                ]
                stated = {case["work"]: {case["edition"]: {"absent": absences, "lines": source.outline(data, units)}}}
                (self.copy / "outline.json").write_text(json.dumps(stated), encoding="utf-8")
                result = self.run_source("check-inputs")
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout.count("absence not proven"), 0 if proven else 2)
                for article in articles:
                    result = self.run_source("lookup", case["work"], article, case["as_of"], *known(case))
                    self.assertEqual(result.returncode, 0, result.stderr)
                    outcome = "absent_in_edition" if proven else "not_indexed"
                    self.assertEqual(json.loads(result.stdout)["outcome"], outcome)
                if self.why_no_package() is None:
                    out = self.folder / name
                    result = self.run_source("build-package", out)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertEqual(result.stdout.count("absence not proven"), 0 if proven else 2)
                    path = out / "editions" / case["work"] / f"{case['edition']}.index.json"
                    listed = [{"article": article, "paragraph": None} for article in articles] if proven else []
                    self.assertEqual(json.loads(path.read_text(encoding="utf-8"))["absent"], listed)

    def test_an_absence_counts_only_when_every_place_has_its_own_reason(self):
        work, edition, data, units = self.needs_second_reading()
        (self.copy / "cases.json").write_text("[]", encoding="utf-8")
        # Whatever this file holds beside its articles now counts as text the reader left out.
        self.second_reading_becomes("[p._replace(no_law=False) for p in found]")
        article = self.numbers_nobody_uses(data, units)[0]
        parts = [part._replace(no_law=False) for part in source.second_reading(data)]
        gaps = source.places_to_check(data, units, parts, {"article": article, "paragraph": None})
        gaps.sort(key=lambda gap: gap[0] - gap[1])
        if len(gaps) < 2 or gaps[0][1] - gaps[0][0] < 2:
            self.skipTest("this edition has too little beside its articles")
        good = [mention(data, gap, f"test reason {n}") for n, gap in enumerate(gaps)]
        good += self.loose_files_read("test reason")
        lines = source.outline(data, units)
        elsewhere = {**good[0], "at": [units[0].start, units[0].end], "reason": "yet another reason"}

        def state(mentions, paragraph=None):
            absent = [{"article": article, "paragraph": paragraph, "mentions": mentions}]
            stated = {work["work"]: {edition["edition"]: {"absent": absent, "lines": lines}}}
            (self.copy / "outline.json").write_text(json.dumps(stated), encoding="utf-8")

        for name, mentions, finding in (
            ("no mentions", [], "nobody accounted for"),
            ("one place left out", good[1:], "nobody accounted for 1 place"),
            ("a part of a place", [{**good[0], "at": [gaps[0][0], gaps[0][1] - 1]}, *good[1:]], "nobody accounted for"),
            ("one place too many", [*good, elsewhere], "isn't one to check"),
            ("a place twice", [*good, {**good[0], "reason": "yet another reason"}], "same place twice"),
            ("another digest", [{**good[0], "sha256": "0" * 64}, *good[1:]], "another SHA-256"),
            ("one reason for all", [{**mention, "reason": "not an article"} for mention in good], "its own reason"),
            ("two words", [{**good[0], "reason": "checked it"}, *good[1:]], "its own reason"),
            ("all good", good, None),
        ):
            for paragraph in (None, "1"):
                with self.subTest(f"{name}, paragraph {paragraph}"):
                    state(mentions, paragraph)
                    result = self.run_source("check-inputs")
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertIn(finding or "absence rests on your reasons", result.stdout)
                    self.assertEqual("absence not proven" in result.stdout, bool(finding))
                    if not finding:
                        read_these = ", ".join(f"{start} to {end}" for start, end in gaps)
                        self.assertIn(f"entry 1 in 'absent', bytes {read_these}", result.stdout)
        for mentions in (
            None,
            {},
            ["checked"],
            [gaps[0][0]],
            [{**good[0], "at": gaps[0][0]}],
            [{**good[0], "at": [gaps[0][1], gaps[0][0]]}],
            [{**good[0], "at": [True, gaps[0][1]]}],
            [{**good[0], "reason": " "}],
            [{**good[0], "reviewed": True}],
            [{"at": good[0]["at"], "reason": "no digest given"}],
            [{**good[0], "file": "inputs/annex"}],
            [{"file": ["inputs/annex"], "sha256": good[0]["sha256"], "reason": "not a path"}],
            [{"sha256": good[0]["sha256"], "reason": "no place given"}],
        ):
            with self.subTest(mentions):
                state(mentions)
                self.assert_refused(f"outline.json, {work['work']} {edition['edition']}: entry 1 in 'absent'")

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
            {"absent": [{"article": None, "paragraph": None}], "lines": []},
            {"absent": [{"article": "3", "paragraph": ""}], "lines": []},
            {"absent": [{"article": "3", "paragraph": None, "part": "Annex"}], "lines": []},
        ):
            with self.subTest(outline):
                (self.copy / "outline.json").write_text(json.dumps({work: {edition: outline}}), encoding="utf-8")
                self.assert_refused(f"outline.json, {work} {edition}: ")
                self.assert_refused("outline.json, ", "build-package", self.folder / "package")
        for outlines in ([], {work: []}):
            with self.subTest(outlines):
                (self.copy / "outline.json").write_text(json.dumps(outlines), encoding="utf-8")
                self.assert_refused("outline.json holds an object per law")

    def test_an_outline_for_an_edition_that_is_not_held_is_named(self):
        known_law = self.facts["works"][0]["work"]
        for work in ("NO-SUCH-WORK", known_law):
            with self.subTest(work):
                outlines = json.loads((ROOT / "outline.json").read_text(encoding="utf-8"))
                outlines.setdefault(work, {})["no such edition"] = {"absent": [], "lines": []}
                (self.copy / "outline.json").write_text(json.dumps(outlines), encoding="utf-8")
                self.assert_refused(f"outline_without_held_edition\t{work} no such edition")

    def test_an_outline_for_a_file_the_reader_cannot_read_is_named(self):
        work, edition = next((work, edition) for work in self.facts["works"] for edition in held({"works": [work]}))
        with open(self.copy / "reader.py", "a", encoding="utf-8") as reader:
            reader.write("\n\ndef read(data):\n    raise Unreadable('any_reason', 0)\n")
        outlines = {work["work"]: {edition["edition"]: {"absent": [], "lines": []}}}
        (self.copy / "outline.json").write_text(json.dumps(outlines), encoding="utf-8")
        self.assert_refused(f"outline_for_unreadable_file\t{edition['file']['path']}")

    def test_a_unit_in_the_file_cannot_be_stated_absent(self):
        for work, edition, _, units in self.outlined():
            for unit in {unit.paragraph is None: unit for unit in units}.values():
                outlines = json.loads((ROOT / "outline.json").read_text(encoding="utf-8"))
                outlines[work][edition]["absent"].append({"article": unit.article, "paragraph": unit.paragraph})
                (self.copy / "outline.json").write_text(json.dumps(outlines), encoding="utf-8")
                with self.subTest(f"{edition} {unit.path}"):
                    self.assert_refused("absent_unit_is_in_file")
        # The Engine also refuses an absent article when only its paragraphs are indexed.
        self.reader_makes_mistake("reading._replace(units=[u for u in reading.units if u.paragraph])")
        for work, edition, _, units in self.outlined():
            for unit in [unit for unit in units if unit.paragraph is not None][:1]:
                outlines = json.loads((ROOT / "outline.json").read_text(encoding="utf-8"))
                outlines[work][edition]["absent"].append({"article": unit.article, "paragraph": None})
                (self.copy / "outline.json").write_text(json.dumps(outlines), encoding="utf-8")
                with self.subTest(f"{edition} {unit.path} without its article"):
                    self.assert_refused("absent_unit_is_in_file")

    def test_an_edition_without_an_outline_is_packed_as_incomplete(self):
        self.skip_without_package()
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

    def test_a_damaged_file_is_named_when_it_stops_the_second_reading(self):
        _, edition, _, _ = self.needs_second_reading()
        # The second reading may use a file of its own, such as the publisher's table of contents.
        self.second_reading_becomes("{}['a damaged file']")
        path = "inputs/contents-of-a-test"
        record = self.copy / "inputs/RETRIEVAL.tsv"
        rows = record.read_text(encoding="utf-8").rstrip("\n") + "\n"
        values = {"path": path, "bytes": "4", "sha256": hashlib.sha256(b"list").hexdigest()}
        row = "\t".join(values.get(column, "-") for column in rows.splitlines()[0].split("\t")) + "\n"
        for finding, recorded, present in (
            ("own_digest_mismatch", rows + row, b"lost"),
            ("missing_file", rows + row, None),
            ("unlisted_file", rows, b"list"),
        ):
            with self.subTest(finding):
                record.write_text(recorded, encoding="utf-8")
                if present is None:
                    (self.copy / path).unlink()
                else:
                    (self.copy / path).write_bytes(present)
                self.assert_refused(f"{finding}\t{path}")
                self.assert_refused(f"{finding}\t{path}", "build-package", self.folder / "package")
        # A file can also be damaged before its size and SHA-256 were written down.
        (self.copy / path).unlink()
        edition["file"]["publisher_sha512"] = hashlib.sha512(b"other bytes").hexdigest()
        self.save_facts()
        self.assert_refused(f"publisher_digest_mismatch\t{edition['file']['path']}")

    def test_a_damaged_file_is_named_when_it_stops_the_reader(self):
        with open(self.copy / "reader.py", "a", encoding="utf-8") as reader:
            reader.write("\n\ndef read(data):\n    raise LookupError\n\n\nread_publisher_list = read\n")
        case = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))[0]
        for path in (self.facts["works"][0]["publisher_manifest"]["path"], held(self.facts)[0]["file"]["path"]):
            with self.subTest(path):
                (self.copy / path).write_bytes(b"lost")
                self.assert_refused(f"own_digest_mismatch\t{path}")
                question = ["lookup", case["work"], case["article"], case["as_of"]]
                self.assert_refused(f"own_digest_mismatch\t{path}", *question)
                self.assert_refused(f"own_digest_mismatch\t{path}", "build-package", self.folder / "package")
                (self.copy / path).write_bytes((ROOT / path).read_bytes())

    def test_a_difference_with_the_publishers_list_is_named_when_a_reading_stops(self):
        with open(self.copy / "reader.py", "a", encoding="utf-8") as reader:
            reader.write("\n\ndef read(data):\n    raise LookupError\n")
        work, (edition, *_) = self.listed_editions()
        edition["in_force"]["from"] = "1000-01-01"
        self.save_facts()
        self.assert_refused(f"in_force_differs_from_publisher_list\t{work['work']} {edition['edition']}")

    def test_a_file_that_differs_from_the_publishers_digest_is_named(self):
        file = held(self.facts)[0]["file"]
        file["publisher_sha512"] = hashlib.sha512(b"other bytes").hexdigest()
        self.save_facts()
        self.assert_refused(f"publisher_digest_mismatch\t{file['path']}")

    def publisher_states(self, **changes):
        """Makes every row of the publisher's list state something else. Each change is an expression over row."""
        changed = ", ".join(f"{field}={expression}" for field, expression in changes.items())
        change = f"[row._replace({changed}) for row in rows]"
        self.function_returns("reader.py", "read_publisher_list", "rows", change)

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
        added = f"[row._replace(work='ANOTHER-WORK') for row in rows if row.work == {work['work']!r}]"
        self.function_returns("reader.py", "read_publisher_list", "rows", f"rows + {added}")
        result = self.run_source("check-inputs")
        self.assertEqual(result.returncode, 0, result.stderr)
        for edition in held(self.facts):
            edition["file"]["publisher_sha512"] = None
        self.save_facts()
        self.publisher_states(sha512="None")
        self.assert_refused("file_ambiguous_in_publisher_list")

    def two_editions_on_the_same_days(self):
        """Two readable editions in force on the same days. The first is shown until 31 March 2031, then the second."""
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        cases = {(case["work"], case["edition"]): case for case in cases if case["outcome"] == "found"}
        for work in self.facts["works"]:
            editions = [e for e in work["editions"] if (work["work"], e["edition"]) in cases]
            if len(editions) > 1:
                break
        else:
            self.skipTest("no work has two editions with a found case")
        first, second = editions[:2]
        labels = (first["edition"], second["edition"])
        for holder, field in itertools.product((work, first, second), ("register_live_from", "withdrawn")):
            holder.pop(field, None)
        work.pop("register_live_from_basis", None)
        work["coverage"] = {"from": "2030-01-01", "until": "2030-12-31"}
        for edition in work["editions"]:
            edition["in_force"] = {"from": "2030-01-01"} if edition["edition"] in labels else {"from": "2031-01-01"}
        first.update(shown={"from": "2030-01-01", "until": "2031-03-31"}, registered_at="2030-01-01T09:00:00+01:00")
        second.update(shown={"from": "2031-04-01"}, registered_at="2031-04-03T09:00:00+02:00")
        work["publisher_manifest"]["generated_at"] = "2031-06-15T12:00:00.0286889+02:00"
        self.save_facts()
        self.publisher_states(
            in_force=f"{{'from': '2030-01-01' if row.edition in {labels!r} else '2031-01-01'}} "
            f"if row.work == {work['work']!r} else row.in_force"
        )
        case = cases[work["work"], first["edition"]]
        paragraph = ["--paragraph", case["paragraph"]] if case.get("paragraph") else []
        return work, first, second, ["lookup", work["work"], case["article"], "2030-06-01", *paragraph]

    def test_the_day_an_edition_was_shown_picks_between_two_in_force(self):
        work, first, second, question = self.two_editions_on_the_same_days()

        def answer(*known):
            result = self.run_source(*question, *known)
            self.assertEqual(result.returncode, 0, result.stderr)
            answer = json.loads(result.stdout)
            return answer.get("edition") or answer["outcome"]

        for turn in ("as listed", "in reverse"):
            with self.subTest(turn):
                self.assertEqual(answer("--as-known-on", "2031-03-31"), first["edition"])
                self.assertEqual(answer("--as-known-on", "2031-04-01"), second["edition"])
                self.assertEqual(answer(), second["edition"])
            work["editions"].reverse()
            self.save_facts()
        self.assertEqual(answer("--as-known-on", "2029-12-31"), "not_shown")
        self.assertEqual(answer("--as-known-on", "2031-06-14"), second["edition"])
        self.assertEqual(answer("--as-known-on", "2031-06-15"), "outside_knowledge")
        work["publisher_manifest"]["generated_at"] = "2031-03-31T21:59:59+00:00"
        self.save_facts()
        self.assertEqual(answer(), first["edition"])
        work["publisher_manifest"]["generated_at"] = "2031-03-31T22:00:00+00:00"
        self.save_facts()
        self.assertEqual(answer(), second["edition"])

    def test_an_edition_registered_after_the_day_asked_about_is_not_confirmed(self):
        work, _, second, question = self.two_editions_on_the_same_days()
        work["register_live_from"] = "2031-01-01T00:00:00+01:00"
        work["register_live_from_basis"] = "inferred_from_register"
        self.save_facts()
        for known, outcome, edition in (("2031-04-02", "not_confirmed", None), ("2031-04-03", None, second["edition"])):
            with self.subTest(known):
                result = self.run_source(*question, "--as-known-on", known)
                self.assertEqual(result.returncode, 0, result.stderr)
                answer = json.loads(result.stdout)
                self.assertEqual(answer.get("edition"), edition)
                if outcome:
                    self.assertEqual(answer["outcome"], outcome)

    def test_two_editions_shown_on_the_same_day_are_never_chosen_between(self):
        work, first, second, question = self.two_editions_on_the_same_days()
        second["shown"] = {"from": "2031-03-31"}
        others = [edition for edition in work["editions"] if edition not in (first, second)]
        for editions in ([first, *others, second], [second, *others, first]):
            work["editions"] = editions
            self.save_facts()
            self.assert_refused("editions_shown_on_the_same_days")
            self.assert_refused("editions_shown_on_the_same_days", "build-package", self.folder / "package")
        self.forget_outlines()
        for is_held, withdrawn in (
            (True, {"last_seen_generated_at": None}),
            (False, None),
            (False, {}),
            (False, {"last_seen_generated_at": "2031-04-01"}),
        ):
            with self.subTest((is_held, withdrawn)):
                first.update(held=is_held, withdrawn=withdrawn)
                self.save_facts()
                self.assert_refused(f"facts.json, {work['work']}: ")
        first["withdrawn"] = {"how": "item_deleted", "last_seen_generated_at": "2031-04-01T09:00:00+02:00"}
        self.save_facts()
        self.assert_refused("2 editions", *question, "--as-known-on", "2031-03-31")
        for known, edition in (("2031-03-30", first), ("2031-04-03", second)):
            result = self.run_source(*question, "--as-known-on", known)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout).get("edition"), edition["edition"])

    def test_only_an_edition_removed_from_the_publishers_list_may_be_missing_there(self):
        work = self.facts["works"][0]
        gone = {**work["editions"][0], "edition": "gone", "held": False}
        gone.pop("file", None)
        work["editions"].append(gone)
        for how, refused in (("removed_from_manifest", False), ("item_deleted", True), (None, True)):
            with self.subTest(how):
                gone["withdrawn"] = {"how": how, "last_seen_generated_at": None}
                self.save_facts()
                result = self.run_source("check-inputs")
                self.assertEqual(result.returncode, int(refused), result.stderr)
                self.assertEqual("edition_not_in_publisher_list" in result.stderr, refused)
        work["editions"].remove(gone)
        work, (edition, *_) = self.listed_editions()
        edition.update(held=False, withdrawn={"how": "removed_from_manifest", "last_seen_generated_at": None})
        self.forget_outlines()
        self.save_facts()
        self.assert_refused(f"removed_edition_in_publisher_list\t{work['work']} {edition['edition']}")

    def test_editions_only_shown_together_on_days_nobody_can_ask_about_are_accepted(self):
        work, first, second, _ = self.two_editions_on_the_same_days()
        for ours, theirs, refused in (
            ({"from": "2030-01-01"}, {"from": "2031-06-16"}, False),
            ({"from": "2030-01-01"}, {"from": "2031-06-15"}, True),
            ({"from": "1990-01-01", "until": "1995-12-31"}, {"from": "1990-01-01"}, False),
            ({"from": "1990-01-01", "until": "1996-01-01"}, {"from": "1990-01-01"}, True),
        ):
            with self.subTest((ours, theirs)):
                first["shown"], second["shown"] = ours, theirs
                self.save_facts()
                result = self.run_source("check-inputs")
                self.assertEqual("editions_shown_on_the_same_days" in result.stderr, refused)
                self.assertEqual(result.returncode, int(refused), result.stderr)
        # Half past midnight on 16 June in Amsterdam.
        work["publisher_manifest"]["generated_at"] = "2031-06-15T22:30:00+00:00"
        first["shown"], second["shown"] = {"from": "2030-01-01"}, {"from": "2031-06-16"}
        self.save_facts()
        self.assert_refused("editions_shown_on_the_same_days")

    def test_a_case_is_asked_as_known_on_its_own_day(self):
        work, first, second, _ = self.two_editions_on_the_same_days()
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        cases = [case for case in cases if case["outcome"] == "found" and case["work"] == work["work"]]
        first_case = next(case for case in cases if case["edition"] == first["edition"])
        second_case = next(case for case in cases if case["edition"] == second["edition"])
        second_case.pop("as_known_on", None)
        first_case["as_known_on"] = "2031-03-31"
        for case in (first_case, second_case):
            case["as_of"] = "2030-06-01"
        (self.copy / "cases.json").write_text(json.dumps([first_case, second_case]), encoding="utf-8")
        code = "import source as s\nfor finding in s.check_cases(s.ROOT, s.load_facts(s.ROOT)): print(finding[0])"
        command = [sys.executable, "-B", "-c", code]
        result = subprocess.run(command, cwd=self.copy, stdout=subprocess.PIPE, encoding="utf-8")
        self.assertEqual(result.returncode, 0)
        self.assertNotIn("answer_differs_from_case", result.stdout)

    def choose(self, generated_at, as_known_on=None, shown=None, registered_at="2020-01-01T00:00:00+00:00", **work):
        """What choose_edition makes of one invented edition: its name, or the outcome that takes its place."""
        edition = {"edition": "the edition", "in_force": {"from": "2030-01-01"}, "registered_at": registered_at}
        edition["shown"] = shown or {"from": "2020-01-01"}
        work.update(work="ANY", coverage={"from": "2030-01-01"}, editions=[edition])
        work["publisher_manifest"] = {"generated_at": generated_at}
        chosen, refusal = choose_edition(work, "2030-06-01", as_known_on)
        return refusal or chosen["edition"]

    def test_days_run_on_amsterdam_time(self):
        for time, day in (
            ("2031-01-14T22:59:59.999999999+00:00", "2031-01-14"),
            ("2031-01-14T23:00:00+00:00", "2031-01-15"),
            ("2031-01-15T00:30:00+05:00", "2031-01-14"),
            ("2031-03-29T22:30:00+00:00", "2031-03-29"),
            ("2031-03-30T22:30:00+00:00", "2031-03-31"),
            ("2031-10-25T22:30:00+00:00", "2031-10-26"),
            ("2031-10-26T22:30:00+00:00", "2031-10-26"),
        ):
            with self.subTest(time):
                self.assertEqual(self.choose(time, shown={"from": day, "until": day}), "the edition")
        for day, end in (
            ("2031-01-15", "2031-01-15T22:59:59.99999999"),
            ("2031-03-30", "2031-03-30T21:59:59.99999999"),
            ("2031-07-15", "2031-07-15T21:59:59.99999999"),
            ("2031-10-26", "2031-10-26T22:59:59.99999999"),
        ):
            with self.subTest(day):
                self.assertEqual(self.choose(end + "9+00:00", day), "the edition")
                self.assertEqual(self.choose(end + "8+00:00", day), "outside_knowledge")
        with self.assertRaises(Stop):
            self.choose("2031-01-01T00:00:00+01:00", "1995-12-31")

    def test_registration_counts_from_the_moment_the_register_was_live(self):
        before, cut_off, after = (f"2031-06-15T10:00:00.{digits}+00:00" for digits in ("1", "10000001", "1000001"))
        for live_from, registered_at, answer in (
            (before, before, "the edition"),
            (before, cut_off, "the edition"),
            (before, after, "not_confirmed"),
            (cut_off, after, "not_confirmed"),
            (after, after, "the edition"),
        ):
            with self.subTest((live_from, registered_at)):
                chosen = self.choose(cut_off, registered_at=registered_at, register_live_from=live_from)
                self.assertEqual(chosen, answer)

    def test_a_register_needs_its_start_and_how_you_know_it(self):
        work = self.facts["works"][0]
        start, basis = "register_live_from", "register_live_from_basis"
        for stated in (
            {start: "2020-01-01T00:00:00+01:00"},
            {start: "2020-01-01T00:00:00+01:00", basis: "guess"},
            {basis: "publisher_stated"},
        ):
            with self.subTest(stated):
                work.pop(start, None)
                work.pop(basis, None)
                work.update(stated)
                self.save_facts()
                self.assert_refused("register_live_from_basis")
        for known in ("publisher_stated", "inferred_from_register"):
            with self.subTest(known):
                work.update({start: "2020-01-01", basis: known})
                self.save_facts()
                self.assert_refused("isn't a time written as")
                work[start] = "2020-01-01T00:00:00+01:00"
                self.save_facts()
                result = self.run_source("check-inputs")
                self.assertEqual(result.returncode, 0, result.stderr)

    def test_a_case_with_a_day_the_engine_cannot_read_stops_the_build(self):
        self.skip_without_package()
        cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        for field in ("as_of", "as_known_on"):
            for bad in ("", None, 0, [], "2024-6-1", "20240601", "2024-W23-6", "nonsense", " 2024-06-01"):
                with self.subTest(f"{field} {bad!r}"):
                    (self.copy / "cases.json").write_text(json.dumps([{**cases[0], field: bad}]), encoding="utf-8")
                    finding = f"cases.json, {cases[0]['title']}: {field}"
                    self.assert_refused(finding, "build-package", self.folder / "package")

    def test_a_time_the_engine_cannot_read_is_refused(self):
        work = self.facts["works"][0]
        edition, manifest = work["editions"][0], work["publisher_manifest"]
        for holder, field in ((manifest, "generated_at"), (edition, "registered_at")):
            good = holder[field]
            for bad in (
                "2031-01-01T00:00:00Z",
                "2031-01-01",
                "2031-02-30T00:00:00+01:00",
                "2031-01-01T24:00:00+01:00",
                "2031-01-01T00:00:00+01:75",
                None,
            ):
                with self.subTest(f"{field} {bad}"):
                    holder[field] = bad
                    self.save_facts()
                    self.assert_refused("isn't a time written as")
            holder[field] = good
        for bad, finding in (
            ({"from": "2031-01-01", "until": "2030-01-01"}, "ends before it starts"),
            (None, "a period has 'from'"),
        ):
            edition["shown"] = bad
            self.save_facts()
            self.assert_refused(finding)

    def test_an_edition_only_the_publisher_lists_is_named(self):
        work, covered = self.listed_editions(
            lambda work, edition: edition["in_force"]["from"] <= work["coverage"].get("until", "9999-12-31")
            and edition["in_force"].get("until", "9999-12-31") >= work["coverage"]["from"]
        )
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
        work, editions = self.listed_editions()
        name = f"{work['work']} {editions[0]['edition']}"
        untouched = (self.copy / "reader.py").read_bytes()
        for period in ({"from": "2025-2-01"}, {"from": "2025-01-01", "until": "2024-12-31"}, {}):
            with self.subTest(period):
                (self.copy / "reader.py").write_bytes(untouched)
                self.publisher_states(
                    in_force=f"{period!r} if row.edition == {editions[0]['edition']!r} else row.in_force"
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
        work, editions = self.listed_editions()
        editions[0]["edition"] = "unlisted"
        self.save_facts()
        self.assert_refused(f"edition_not_in_publisher_list\t{work['work']} unlisted")

    def test_other_dates_than_the_publishers_are_named(self):
        work, (edition, *_) = self.listed_editions()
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

    def test_a_file_that_is_neither_there_nor_recorded_is_named(self):
        held(self.facts)[0]["file"]["path"] = "inputs/no-such-file"
        self.save_facts()
        self.assert_refused("not_in_retrieval_record\tinputs/no-such-file")

    def test_a_package_holds_the_frozen_bytes_and_builds_the_same_twice(self):
        self.skip_without_package()
        built = []
        for name in ("first", "second"):
            out = self.folder / name
            result = self.run_source("build-package", out)
            self.assertEqual(result.returncode, 0, result.stderr)
            built.append({p.relative_to(out).as_posix(): p.read_bytes() for p in out.rglob("*") if p.is_file()})
        self.assertTrue(built[0] == built[1], "two builds differ")
        manifest = json.loads(built[0].pop("source.json").decode("utf-8"))
        self.assertEqual(
            {file["path"]: (file["size"], file["sha256"]) for file in manifest["files"]},
            {path: (len(data), hashlib.sha256(data).hexdigest()) for path, data in built[0].items()},
        )
        for edition in held(self.facts):
            path = edition["file"]["path"]
            self.assertTrue(built[0][path] == (ROOT / path).read_bytes(), f"{path} differs in the package")


if __name__ == "__main__":
    unittest.main()

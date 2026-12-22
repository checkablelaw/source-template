"""Checks any Source built from this template. Keep this file; the lookups it expects are in cases.json."""

import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def held(facts):
    return [edition for work in facts["works"] for edition in work["editions"] if edition["held"]]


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
        self.assertLessEqual({"found", "absent_in_edition"}, {case["outcome"] for case in cases})
        for case in cases:
            with self.subTest(case["title"]):
                paragraph = ["--paragraph", case["paragraph"]] if "paragraph" in case else []
                result = self.run_source("lookup", case["work"], case["article"], case["as_of"], *paragraph)
                self.assertEqual(result.returncode, 0, result.stderr)
                answer = json.loads(result.stdout)
                self.assertEqual(answer["outcome"], case["outcome"])
                self.assertEqual(answer.get("edition"), case.get("edition"))
                if case["outcome"] == "found":
                    self.assertIn(case["text"], answer["text"])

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
        self.assert_refused(f"own_digest_mismatch\t{path}", "lookup", case["work"], case["article"], case["as_of"])
        self.assert_refused(f"own_digest_mismatch\t{path}", "build-package", self.folder / "package")
        self.assertFalse((self.folder / "package").exists())

    def test_a_file_that_differs_from_the_publishers_digest_is_named(self):
        file = held(self.facts)[0]["file"]
        file["publisher_sha512"] = hashlib.sha512(b"other bytes").hexdigest()
        self.save_facts()
        self.assert_refused(f"publisher_digest_mismatch\t{file['path']}")

    def publisher_states_no_digests(self):
        with open(self.copy / "reader.py", "a", encoding="utf-8") as reader:
            reader.write(
                "\n\nwith_digests = read_publisher_list\n\n\n"
                "def read_publisher_list(data):\n"
                "    return [row._replace(sha512=None) for row in with_digests(data)]\n"
            )

    def test_our_digest_never_stands_in_for_the_publishers(self):
        file = held(self.facts)[0]["file"]
        file["publisher_sha512"] = hashlib.sha512((self.copy / file["path"]).read_bytes()).hexdigest()
        self.save_facts()
        self.publisher_states_no_digests()
        self.assert_refused(f"publisher_digest_not_in_list\t{file['path']}")

    def test_a_digest_the_publisher_states_cannot_be_left_out(self):
        file = held(self.facts)[0]["file"]
        if file["publisher_sha512"] is None:
            self.skipTest("the publisher states no SHA-512 for the first edition")
        file["publisher_sha512"] = None
        self.save_facts()
        self.assert_refused(f"publisher_digest_left_out\t{file['path']}")

    def test_a_file_under_another_edition_is_named(self):
        for work in self.facts["works"]:
            editions = [edition for edition in work["editions"] if edition["held"]]
            if len(editions) > 1:
                break
        else:
            self.skipTest("no work holds two editions")
        first, second = editions[:2]
        first["file"], second["file"] = second["file"], first["file"]
        self.save_facts()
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
        for edition in held(self.facts):
            edition["file"]["publisher_sha512"] = None
        file = held(self.facts)[0]["file"]
        self.save_facts()
        self.publisher_states_no_digests()
        result = self.run_source("check-inputs")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"ok\t{file['path']}\town digest only\n", result.stdout)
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

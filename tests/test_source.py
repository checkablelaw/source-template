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

    def test_our_digest_never_stands_in_for_the_publishers(self):
        file = held(self.facts)[0]["file"]
        file["publisher_sha512"] = hashlib.sha512((self.copy / file["path"]).read_bytes()).hexdigest()
        for work in self.facts["works"]:
            manifest = self.copy / work["publisher_manifest"]["path"]
            manifest.write_bytes(b"a list without digests")
        self.save_facts()
        self.assert_refused(f"publisher_digest_not_in_manifest\t{file['path']}")

    def test_a_publisher_without_digests_passes_the_check_but_gets_no_package(self):
        file = held(self.facts)[0]["file"]
        file["publisher_sha512"] = None
        self.save_facts()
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

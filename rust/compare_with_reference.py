"""Compares the core with the Python starter it replaced. For this template's own repository: a Source doesn't need it.

Usage: python3 rust/compare_with_reference.py [<commit>]
The starter comes from Git, so nothing in this folder can change it. Three comparisons:

1. The starter's own tests damage a Source in every way they know. Here the commands they run go to the core, with the
   starter's reader.py and witness.py behind python_reader.py.
2. Damaged copies of the example's files go to reader.py, witness.py, reader.conf and the reader written in Rust.
3. The packages. The core writes the neutral index, so the starter's index is rewritten to that format first.
"""

import hashlib
import io
import json
import os
import random
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

REFERENCE = sys.argv[1] if len(sys.argv) > 1 else "cf9f8a0"
ROOT = Path(__file__).resolve().parents[1]
CORE = ROOT / "rust/target/release/checkable-source"
OWN = ROOT / "rust/target/release/examples/own_reader"
CONF = "".join(f"{kind}.program = {sys.executable} python_reader.py\n" for kind in ("edition", "list", "parts"))
CONF += "article.looks_like = 9a\n"
PIPES = {"stdout": subprocess.PIPE, "stderr": subprocess.PIPE}

# The core says 'the reader' where the starter names its file, because a reader can be anything.
WORDS = (("the reader returned", "reader.py returned"), ("the second reading", "witness.py"))
WORDS += ((f"'{sys.executable} python_reader.py parts'", "witness.py"),)
# The core also names who made the second reading.
NAMED = f", again by '{sys.executable} python_reader.py'"
# The core names every place left to check, and the starter the first five.
PLACES = ("place(s) where it could be: ", "place(s) where it could be, such as ")
# The starter's tests that have to fail, and why.
DIFFERENT = {
    ("test_an_outline_copied_from_the_reader_is_no_second_reading", ""): "a cut-off unit is refused without one too",
    ("test_a_publisher_without_digests_passes_the_check_but_gets_no_package", ""): "contract 0.1 now takes null",
    ("test_a_second_reading_that_cannot_be_used_stops_every_command", "iter(found)"): "JSON has only lists",
    ("test_a_second_reading_that_cannot_be_used_stops_every_command", ""): "ARTICLE is a line in reader.conf",
    ("test_an_error_in_the_second_reading_never_prints_the_law", "KeyError"): "no error is named, only the program",
    ("test_an_error_in_the_second_reading_never_prints_the_law", "JSONDecodeError"): "the same",
}


def run_starter_tests(starter):
    import test_source

    asked = []

    def run_core(test, *arguments):
        asked.append(arguments)
        result = subprocess.run([CORE, *map(str, arguments)], cwd=test.copy, encoding="utf-8", **PIPES)
        for ours, theirs in WORDS:
            result.stderr = result.stderr.replace(ours, theirs)
        result.stdout = result.stdout.replace(NAMED, "").replace(*PLACES)
        return result

    test_source.SourceTest.run_source = run_core
    tests = unittest.defaultTestLoader.loadTestsFromModule(test_source)
    unasked = []

    def note(test, setup=test_source.SourceTest.setUp):
        before = len(asked)
        setup(test)
        test.addCleanup(lambda: len(asked) == before and unasked.append(test._testMethodName))

    test_source.SourceTest.setUp = note
    result = unittest.TextTestRunner(stream=io.StringIO()).run(tests)
    failed = set()
    for test, _ in result.failures + result.errors:
        whole = getattr(test, "test_case", test)
        name = getattr(test, "_message", "") if whole is not test else ""
        failed.add((whole._testMethodName, str(name)))
    print(f"starter's tests: {result.testsRun} ran, {len(asked)} commands went to the core")
    for name in sorted(unasked):
        print(f"  says nothing about the core, because it calls source.py's functions: {name}")
    for name in sorted(failed & set(DIFFERENT)):
        print(f"  differs on purpose: {' '.join(name).strip()}: {DIFFERENT[name]}")
    wrong = [f"fails: {name}" for name in sorted(failed - set(DIFFERENT))]
    return wrong + [f"no longer differs: {name}" for name in sorted(set(DIFFERENT) - failed)]


def damaged(data, chance):
    pieces = [b"<", b">", b"/", b"'", b'"', b"&", b";", b"=", b" ", b"\n", b"\r\n", b"\t", b"&amp;", b"&#x41;", b"&#0;"]
    pieces += [b"&no;", b"<!-- a -->", b"<!-- -- -->", b"<?p q?>", b"<?xml?>", b"<![CDATA[<x>]]>", b"]]>", b"<!DOCTYPE act>"]
    pieces += [b"<para number='9'>x</para>", b"<para/>", b"<article number='8'/>", b"<annex/>", b"</act>", b"\xff", b"\0"]
    pieces += [b" number='1'", b" repealed='yes'", b"<title>7</title>", b"<edition label='x' in-force='y'/>", "\u00e9".encode()]
    pieces += [b" until=''", b" file=''", b" sha512='ab'", b"number", b"article", b"para", b"1", b"</para>", b"</article>"]
    for _ in range(chance.choice((1, 1, 1, 2, 3))):
        at = chance.randrange(len(data) + 1)
        end = min(len(data), at + chance.choice((0, 0, 1, 1, 2, 5, 30)))
        move = chance.randrange(len(data))
        piece = chance.choice((b"", chance.choice(pieces), chance.choice(pieces), data[move : move + chance.randrange(80)]))
        data = data[:at] + piece + data[end:]
    return data


def compare_readings(starter, count):
    import python_reader

    wrong, tally = [], {}
    chance = random.Random(167)
    files = sorted((starter / "inputs/EX-LANTERN").glob("*.xml"))
    for number in range(count):
        file = chance.choice(files)
        kind = "list" if file.name == "manifest.xml" else "edition"
        data = damaged(file.read_bytes(), chance) if number >= len(files) else files[number].read_bytes()
        kind = kind if number >= len(files) else "list" if files[number].name == "manifest.xml" else "edition"
        wanted = python_reader.answer(kind, data)
        programs = [("reader.conf", [CORE, "read", kind]), ("own reader", [OWN, "read", kind])]
        for name, command in programs:
            result = subprocess.run(command, input=data, cwd=ROOT, **PIPES)
            found = json.loads(result.stdout.decode("utf-8")) if result.returncode == 0 else result.stderr
            if found == wanted:
                verdict = "refused alike" if "unreadable" in wanted else "read alike"
            elif "unreadable" in wanted and "unreadable" in found:
                verdict = "refused for another reason or place"
            elif "unreadable" in found:
                verdict = f"only the core refuses: {found['unreadable']['reason']}"
            else:
                verdict = "ANOTHER READING"
                wrong.append(f"{name} reads damaged file {number} in another way: {data!r}")
            tally[name, kind, verdict] = tally.get((name, kind, verdict), 0) + 1
        if kind == "edition" and "units" in wanted:
            wanted = {tuple(part.values()) for part in python_reader.answer("parts", data)["parts"]}
            result = subprocess.run([CORE, "read", "parts"], input=data, cwd=ROOT, **PIPES)
            alike = result.returncode == 0
            alike = alike and {tuple(part.values()) for part in json.loads(result.stdout)["parts"]} == wanted
            verdict = "read alike" if alike else "another second reading"
            tally["second reading", kind, verdict] = tally.get(("second reading", kind, verdict), 0) + 1
    for name, times in sorted(tally.items()):
        print(f"  {times:5}  {', '.join(name)}")
    return wrong


def packed(folder):
    return {path.relative_to(folder).as_posix(): path.read_bytes() for path in folder.rglob("*") if path.is_file()}


def compare_packages(starter, folder):
    packages = {}
    for name, command, where in (
        ("starter", [sys.executable, "source.py"], starter),
        ("reader.conf", [CORE], ROOT),
        ("own reader", [OWN], ROOT),
        ("python_reader.py", [CORE], starter),
    ):
        subprocess.run([*command, "build-package", folder / name], cwd=where, check=True, **PIPES)
        packages[name] = packed(folder / name)
    rewritten = packages["starter"]
    manifest = json.loads(rewritten["source.json"])
    for file in manifest["files"]:
        if file["path"].startswith("editions/"):
            index = json.loads(rewritten[file["path"]])
            index.update(format="checkablelaw.source-index/0.1", texts=[], texts_complete=False)
            data = (json.dumps(index, indent=2, ensure_ascii=False) + "\n").encode("utf-8")
            file.update(size=len(data), sha256=hashlib.sha256(data).hexdigest())
            rewritten[file["path"]] = data
    rewritten["source.json"] = (json.dumps(manifest, indent=2, ensure_ascii=False) + "\n").encode("utf-8")
    wrong = [f"the package from {name} differs" for name, package in packages.items() if package != rewritten]
    print(f"packages: {len(packages)} compared, {len(rewritten)} files each, {len(wrong)} differ")
    return wrong


def main():
    with tempfile.TemporaryDirectory() as folder:
        starter = Path(folder) / "starter"
        archive = subprocess.run(["git", "-C", ROOT, "archive", REFERENCE], stdout=subprocess.PIPE, check=True).stdout
        with tarfile.open(fileobj=io.BytesIO(archive)) as files:
            files.extractall(starter, filter="data")
        (starter / "python_reader.py").write_bytes((ROOT / "python/python_reader.py").read_bytes())
        # Every package holds this page and these facts. Since then the page got other words, and the facts say why the
        # 2025 edition counts after its first day.
        for name in ("inputs/PROVENANCE.md", "facts.json"):
            (starter / name).write_bytes((ROOT / name).read_bytes())
        # The starter's tests let a third edition begin before the list was made, while the two before it state no end.
        # The core refuses such a list, so here the third is only announced.
        tests = starter / "tests/test_source.py"
        text = tests.read_text(encoding="utf-8")
        for quoted in ('{"from": "2031-01-01"}', "'2031-01-01'}}"):
            assert quoted in text
            text = text.replace(quoted, quoted.replace("2031-01-01", "2031-07-01"))
        tests.write_text(text, encoding="utf-8")
        (starter / "reader.conf").write_text(CONF, encoding="utf-8")
        sys.path[:0] = [str(starter), str(starter / "tests")]
        os.environ["PYTHONDONTWRITEBYTECODE"] = "1"
        sys.dont_write_bytecode = True
        wrong = compare_packages(starter, Path(folder) / "packages")
        print("damaged files:")
        wrong += compare_readings(starter, 6000)
        wrong += run_starter_tests(starter)
    print("\n".join(wrong) or "no difference that isn't listed above")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())

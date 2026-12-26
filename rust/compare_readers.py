"""Sends damaged copies of the example's files to every reader of this template. For its own repository: a Source doesn't
need it.

Usage: python3 rust/compare_readers.py [<count>]
It compares the description in Source.toml, the reader written in Rust and the one in python/. A damaged file that one
refuses and another reads is only counted. Two that read the same file differently are a mistake, also when only a
status differs.
"""

import json
import random
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CORE = ROOT / "rust/target/release/checkable-source"
OWN = ROOT / "rust/target/release/examples/own_reader"
PIPES = {"stdout": subprocess.PIPE, "stderr": subprocess.PIPE}

sys.path.insert(0, str(ROOT / "python"))
sys.dont_write_bytecode = True
import python_reader  # noqa: E402

PIECES = [b"<", b">", b"/", b"'", b'"', b"&", b";", b"=", b" ", b"\n", b"\r\n", b"\t", b"&amp;", b"&#x41;", b"&#0;"]
PIECES += [b"&no;", b"<!-- a -->", b"<!-- -- -->", b"<?p q?>", b"<?xml?>", b"<![CDATA[<x>]]>", b"]]>", b"<!DOCTYPE act>"]
PIECES += [b"<para number='9'>x</para>", b"<para/>", b"<article number='8'/>", b"<annex/>", b"</act>", b"\xff", b"\0"]
PIECES += [b" number='1'", b"<title>7</title>", b"<edition label='x' in-force='y'/>", "é".encode()]
PIECES += [b" status='gone'", b" status='planned'", b" status='valid'", b" status=''", b" status='asleep'", b"status"]
PIECES += [b" withdrawn='yes'", b" withdrawn='no'", b" withdrawn=''"]
PIECES += [b" until=''", b" file=''", b" sha512='ab'", b"number", b"article", b"para", b"1", b"</para>", b"</article>"]


def damaged(data, chance):
    for _ in range(chance.choice((1, 1, 1, 2, 3))):
        at = chance.randrange(len(data) + 1)
        end = min(len(data), at + chance.choice((0, 0, 1, 1, 2, 5, 30)))
        move = chance.randrange(len(data))
        copied = data[move : move + chance.randrange(80)]
        piece = chance.choice((b"", chance.choice(PIECES), chance.choice(PIECES), copied))
        data = data[:at] + piece + data[end:]
    # Most places in a file aren't in a tag, so marks get a turn of their own.
    if chance.random() < 0.3:
        tags = [tag for tag in (b"<act ", b"<article ", b"<para ") if tag in data]
        for tag in tags:
            pieces = data.split(tag)
            marks = (b"", b"", b"status='gone' ", b"status='planned' ", b"status='valid' ", b"status='asleep' ")
            data = pieces[0] + b"".join(tag + chance.choice(marks) + piece for piece in pieces[1:])
    return data


def second_reading(data):
    try:
        return {tuple(part.values()) for part in python_reader.answer("parts", data)["parts"]}
    except ValueError:
        return None


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 6000
    wrong, tally = [], {}
    chance = random.Random(167)
    files = sorted((ROOT / "inputs/EX-LANTERN").glob("*.xml"))
    for number in range(count):
        file = files[number] if number < len(files) else chance.choice(files)
        kind = "list" if file.name == "manifest.xml" else "edition"
        data = file.read_bytes() if number < len(files) else damaged(file.read_bytes(), chance)
        wanted = python_reader.answer(kind, data)
        for row in wanted.get("rows", []):
            # The core leaves this out where Python says null. Both mean that the list doesn't say.
            if row["withdrawn"] is None:
                del row["withdrawn"]
        for name, program in (("Source.toml", CORE), ("own reader", OWN)):
            result = subprocess.run([program, "read", kind], input=data, cwd=ROOT, **PIPES)
            found = json.loads(result.stdout.decode("utf-8")) if result.returncode == 0 else result.stderr
            if found == wanted:
                verdict = "refused alike" if "unreadable" in wanted else "read alike"
            elif "unreadable" in wanted and "unreadable" in found:
                verdict = "refused for another reason or place"
            elif "unreadable" in found:
                verdict = f"only the core refuses: {found['unreadable']['reason']}"
            elif "unreadable" in wanted:
                verdict = f"only Python refuses: {wanted['unreadable']['reason']}"
            else:
                verdict = "ANOTHER READING"
                wrong.append(f"{name} reads damaged file {number} in another way: {data!r}")
            tally[name, kind, verdict] = tally.get((name, kind, verdict), 0) + 1
        if kind == "edition" and "units" in wanted:
            again = second_reading(data)
            result = subprocess.run([CORE, "read", "parts"], input=data, cwd=ROOT, **PIPES)
            parts = json.loads(result.stdout)["parts"] if result.returncode == 0 else None
            alike = again == (None if parts is None else {tuple(part.values()) for part in parts})
            verdict = "alike" if alike else "another second reading"
            tally["second reading", kind, verdict] = tally.get(("second reading", kind, verdict), 0) + 1
    for name, times in sorted(tally.items()):
        print(f"  {times:5}  {', '.join(name)}")
    print("\n".join(wrong) or "no reader reads a file in another way")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())

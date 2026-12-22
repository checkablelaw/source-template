#!/usr/bin/env python3
"""Checks a Source's frozen files, tries its reader and builds its package. Offline, standard library only.

facts.json holds what you and the publisher state. Everything that can be computed is computed here.
"""

import argparse
import csv
import datetime
import hashlib
import json
import shutil
import sys
from pathlib import Path

from reader import Unreadable, read

ROOT = Path(__file__).resolve().parent
OUR_RECORDS = {"inputs/PROVENANCE.md", "inputs/RETRIEVAL.tsv"}
# The Engine accepts only this name for an index, whatever the Source's country or format.
INDEX_FORMAT = "source-nl-bwb/index@1"


class Stop(Exception):
    """The Source's own files are wrong, so there is no answer to give."""


def load_facts(root):
    return json.loads((root / "facts.json").read_text(encoding="utf-8"))


def held_editions(facts):
    for work in facts["works"]:
        for edition in work["editions"]:
            if edition["held"]:
                yield work, edition


def check_inputs(root, facts):
    """Every problem with the files in inputs/, as (code, path)."""
    findings = []
    with open(root / "inputs/RETRIEVAL.tsv", encoding="utf-8", newline="") as rows:
        recorded = {row["path"]: row for row in csv.DictReader(rows, delimiter="\t")}
    present = {p.relative_to(root).as_posix() for p in (root / "inputs").rglob("*") if not p.is_dir()}
    findings += [("unlisted_file", path) for path in sorted(present - OUR_RECORDS - set(recorded))]
    findings += [("missing_file", path) for path in sorted(set(recorded) - present)]
    for path in sorted(present & set(recorded)):
        data = (root / path).read_bytes()
        if str(len(data)) != recorded[path]["bytes"] or hashlib.sha256(data).hexdigest() != recorded[path]["sha256"]:
            findings.append(("own_digest_mismatch", path))

    for work, edition in held_editions(facts):
        path, stated = edition["file"]["path"], edition["file"]["publisher_sha512"]
        manifest = work["publisher_manifest"]["path"]
        if path not in recorded or manifest not in recorded:
            findings.append(("not_in_retrieval_record", path if path not in recorded else manifest))
        elif stated is not None and {path, manifest} <= present:
            if hashlib.sha512((root / path).read_bytes()).hexdigest() != stated:
                findings.append(("publisher_digest_mismatch", path))
            if stated.encode("ascii") not in (root / manifest).read_bytes().lower():
                findings.append(("publisher_digest_not_in_manifest", path))
    return findings


def require_clean_inputs(root, facts):
    findings = check_inputs(root, facts)
    if findings:
        raise Stop("\n".join(f"{code}\t{path}" for code, path in findings))


def is_in(window, day):
    return window["from"] <= day <= window.get("until", "9999-12-31")


def lookup(root, facts, work_id, article, paragraph, as_of):
    """What the reader finds for one day. It ignores when an edition was shown or registered: the Engine decides on those."""
    work = next((w for w in facts["works"] if w["work"] == work_id), None)
    if work is None:
        return {"outcome": "work_not_in_package"}
    if not is_in(work["coverage"], as_of):
        return {"outcome": "outside_coverage"}
    editions = [e for e in work["editions"] if is_in(e["in_force"], as_of)]
    if len(editions) != 1:
        raise Stop(f"facts.json lists {len(editions)} editions of {work_id} in force on {as_of}; this lookup needs one")
    edition = editions[0]
    answer = {"outcome": "edition_not_held", "edition": edition["edition"]}
    if not edition["held"]:
        return answer
    data = (root / edition["file"]["path"]).read_bytes()
    try:
        units = read(data)
    except Unreadable as error:
        return {**answer, "outcome": "unsupported_format", "unreadable": {"reason": error.reason, "at": error.at}}
    found = [u for u in units if (u.article, u.paragraph) == (article, paragraph)]
    same_article = [u for u in units if (u.article, u.paragraph) == (article, None)]
    if not found:
        return {**answer, "outcome": "absent_in_edition"}
    if len(found) > 1 or len(same_article) > 1:
        return {**answer, "outcome": "ambiguous_in_edition", "candidates": [u.path for u in found]}
    unit = found[0]
    text = data[unit.start : unit.end].decode("utf-8", "replace")
    return {**answer, "outcome": "found", "path": unit.path, "start": unit.start, "end": unit.end, "text": text}


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes((json.dumps(value, indent=2, ensure_ascii=False) + "\n").encode("utf-8"))


def build_package(root, facts, out):
    """Writes the package the Engine installs: the inputs, an index per edition it can read, and source.json."""
    require_clean_inputs(root, facts)
    if out.exists() and (not out.is_dir() or any(out.iterdir())):
        raise Stop(f"{out} is not an empty folder")
    for _, edition in held_editions(facts):
        if edition["file"]["publisher_sha512"] is None:
            raise Stop(
                f"{edition['file']['path']}: the publisher states no SHA-512, and contract 0.1 has no field to say so. "
                "Don't put your own digest there: it would claim that the publisher vouched for the file."
            )
    shutil.copytree(root / "inputs", out / "inputs")
    manifest = {"contract": "checkablelaw.source-manifest/0.1", **json.loads(json.dumps(facts))}
    for work, edition in held_editions(manifest):
        file = edition["file"]
        data = (root / file["path"]).read_bytes()
        file["size"] = len(data)
        try:
            units = read(data)
        except Unreadable as error:
            edition["reading"] = "unsupported_format"
            edition["unreadable"] = {"reason": error.reason, "at": error.at}
            continue
        edition["reading"] = "indexed"
        edition["index"] = f"editions/{work['work']}/{edition['edition']}.index.json"
        index = {"format": INDEX_FORMAT, "work": work["work"], "expression": edition["edition"]}
        index.update(file=Path(file["path"]).name, complete=True, units=[unit._asdict() for unit in units])
        write_json(out / edition["index"], index)
    paths = sorted(p.relative_to(out).as_posix() for p in out.rglob("*") if p.is_file())
    manifest["files"] = [
        {"path": p, "size": (out / p).stat().st_size, "sha256": hashlib.sha256((out / p).read_bytes()).hexdigest()}
        for p in paths
    ]
    write_json(out / "source.json", manifest)


def day(text):
    if datetime.date.fromisoformat(text).isoformat() != text:
        raise ValueError(text)
    return text


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check-inputs", help="check every frozen file against your own and the publisher's digest")
    ask = commands.add_parser("lookup", help="try the reader on one article and day")
    ask.add_argument("work")
    ask.add_argument("article")
    ask.add_argument("as_of", type=day, metavar="YYYY-MM-DD")
    ask.add_argument("--paragraph")
    commands.add_parser("build-package", help="write the package into an empty folder").add_argument("out", type=Path)
    args = parser.parse_args()
    try:
        facts = load_facts(ROOT)
        if args.command == "build-package":
            build_package(ROOT, facts, args.out)
            print(f"built {facts['package']['name']} {facts['package']['version']} in {args.out}")
            return 0
        require_clean_inputs(ROOT, facts)
        if args.command == "lookup":
            answer = lookup(ROOT, facts, args.work, args.article, args.paragraph, args.as_of)
            print(json.dumps(answer, indent=2, ensure_ascii=False))
            return 0
        for _, edition in held_editions(facts):
            vouched = "own and publisher digest" if edition["file"]["publisher_sha512"] else "own digest only"
            print(f"ok\t{edition['file']['path']}\t{vouched}")
        return 0
    except KeyError as error:
        print(f"facts.json or inputs/RETRIEVAL.tsv lacks {error}", file=sys.stderr)
    except (Stop, OSError, json.JSONDecodeError) as error:
        print(error, file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())

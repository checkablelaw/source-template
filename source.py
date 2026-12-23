#!/usr/bin/env python3
"""Checks a Source's frozen files, tries its reader and builds its package. Offline, standard library only.

facts.json holds what you and the publisher state. Everything that can be computed is computed here.
"""

import argparse
import csv
import datetime
import functools
import hashlib
import json
import re
import shutil
import sys
from pathlib import Path, PurePosixPath

from reader import Unreadable, read, read_publisher_list

ROOT = Path(__file__).resolve().parent
OUR_RECORDS = {"inputs/PROVENANCE.md", "inputs/RETRIEVAL.tsv"}
# The Engine accepts only this name for an index, whatever the Source's country or format.
INDEX_FORMAT = "source-nl-bwb/index@1"


class Stop(Exception):
    """The Source's own files are wrong, so there is no answer to give."""


def load_facts(root):
    facts = json.loads((root / "facts.json").read_text(encoding="utf-8"))
    seen = set()
    for work in facts["works"]:
        if work["work"] in seen:
            raise Stop(f"facts.json lists {work['work']} more than once; put all its editions in one entry")
        seen.add(work["work"])
        editions = [edition["edition"] for edition in work["editions"]]
        for edition in editions:
            if editions.count(edition) > 1:
                raise Stop(f"facts.json lists {work['work']} {edition} more than once")
        for period in [work["coverage"]] + [edition["in_force"] for edition in work["editions"]]:
            if period_problem(period):
                raise Stop(f"facts.json, {work['work']}: {period_problem(period)}")
    for _, edition in held_editions(facts):
        stated = edition["file"]["publisher_sha512"]
        if stated is not None and not re.fullmatch("[0-9a-f]{128}", str(stated)):
            raise Stop(f"{edition['file']['path']}: publisher_sha512 must be null or 128 lowercase hex digits")
    return facts


def day(text):
    if datetime.date.fromisoformat(text).isoformat() != text:
        raise ValueError(text)
    return text


def period_problem(period):
    """What is wrong with a period, or None. Periods are compared as text, which only works for whole ISO dates."""
    if "from" not in period or not set(period) <= {"from", "until"}:
        return f"a period has 'from' and may have 'until', not {sorted(period)}"
    for date in period.values():
        try:
            day(date)
        except (TypeError, ValueError):
            return f"{date!r} isn't a day written as YYYY-MM-DD"
    if not overlap(period, period):
        return f"{period['from']} to {period['until']} ends before it starts"
    return None


def overlap(a, b):
    return a["from"] <= b.get("until", "9999-12-31") and b["from"] <= a.get("until", "9999-12-31")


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

    manifests = {work["publisher_manifest"]["path"] for work in facts["works"]}
    used = manifests | {edition["file"]["path"] for _, edition in held_editions(facts)}
    findings += [("not_in_retrieval_record", path) for path in sorted(used - set(recorded))]
    lists = {}
    for manifest in sorted(manifests & present):
        try:
            lists[manifest] = read_publisher_list((root / manifest).read_bytes())
        except Unreadable as error:
            findings.append(("publisher_list_unreadable", f"{manifest}\t{error}"))
    ids = {(work["work"], edition["edition"]) for work, edition in held_editions(facts)}
    findings += [("outline_without_held_edition", " ".join(name)) for name in stated_outlines(root) if name not in ids]
    if set(lists) != manifests:
        return findings
    everything = [row for rows in lists.values() for row in rows]
    ours = {work["work"] for work in facts["works"]}
    invalid = [row for row in everything if row.work in ours and period_problem(row.in_force)]
    if invalid:
        return findings + [
            ("publisher_period_invalid", f"{row.work} {row.edition}\t{period_problem(row.in_force)}") for row in invalid
        ]
    for work in facts["works"]:
        listed = lists[work["publisher_manifest"]["path"]]
        for edition in work["editions"]:
            findings += check_edition(root, work["work"], edition, listed, everything, recorded)
        editions = {edition["edition"] for edition in work["editions"]}
        findings += [
            ("publisher_edition_left_out", f"{row.work} {row.edition}")
            for row in listed
            if row.work == work["work"] and row.edition not in editions and overlap(row.in_force, work["coverage"])
        ]
    return findings


def names(listed_file, path):
    """Whether the publisher's list means this path: the file's name, with as many folders as the list gives."""
    parts = PurePosixPath(listed_file or "").parts
    return bool(parts) and PurePosixPath(path).parts[-len(parts) :] == parts


def check_edition(root, work_id, edition, listed, everything, recorded):
    """Compares an edition's days, file and digest with one row of the publisher's list, so rows can't be mixed up."""
    name = f"{work_id} {edition['edition']}"
    rows = [row for row in listed if (row.work, row.edition) == (work_id, edition["edition"])]
    if len(rows) != 1:
        return [("edition_not_in_publisher_list" if not rows else "edition_twice_in_publisher_list", name)]
    row = rows[0]
    findings = []
    if edition["in_force"] != row.in_force:
        findings.append(("in_force_differs_from_publisher_list", name))
    if not edition["held"]:
        return findings
    path, stated = edition["file"]["path"], edition["file"]["publisher_sha512"]
    if not names(row.file, path):
        return findings + [("file_differs_from_publisher_list", path)]
    files = [other for other in recorded if names(row.file, other)]
    claims = {(other.work, other.edition) for other in everything if names(other.file, path)}
    if row.sha512 is None and (len(files) > 1 or len(claims) > 1):
        findings.append(("file_ambiguous_in_publisher_list", path))
    if stated != row.sha512:
        findings.append(("publisher_digest_not_in_list" if stated else "publisher_digest_left_out", path))
    if stated and (root / path).is_file() and hashlib.sha512((root / path).read_bytes()).hexdigest() != stated:
        findings.append(("publisher_digest_mismatch", path))
    if (root / path).is_file():
        findings += check_reading(root, work_id, edition["edition"], path)
    return findings


def check_reading(root, work_id, label, path):
    """Compares the edition a file names with facts.json, and what the reader made of the file with outline.json."""
    data = (root / path).read_bytes()
    try:
        reading = read_edition(data)
    except Unreadable:
        return []
    findings = []
    if (reading.work or work_id, reading.edition or label) != (work_id, label):
        findings.append(("file_names_another_edition", f"{path}\t{reading.work} {reading.edition}"))
    findings += [("unit_bounds_impossible", f"{path}\t{problem}") for problem in impossible_bounds(data, reading.units)]
    stated = stated_outline(root, work_id, label)
    if stated is None:
        return findings
    lines, found = stated["lines"], outline(data, reading.units)
    if lines != found:
        rows = ["+" + json.dumps(row, ensure_ascii=False) for row in found if row not in lines]
        rows += ["-" + json.dumps(row, ensure_ascii=False) for row in lines if row not in found]
        rows = rows or ["the same rows, in another order or number"]
        findings.append(("outline_differs", "\t".join([path] + rows)))
    for absent in stated["absent"]:
        if any(absent["article"] == u.article and absent["paragraph"] in (None, u.paragraph) for u in reading.units):
            findings.append(("absent_unit_is_in_file", f"{path}\t{json.dumps(absent, ensure_ascii=False)}"))
    return findings


def impossible_bounds(data, units):
    """A space or line break at either end, or a unit partly in another. Tabs may mark an empty column of a table."""
    problems, around = [], []
    for unit in sorted(units, key=lambda unit: (unit.start, -unit.end)):
        text = data[unit.start : unit.end]
        if text != text.strip(b" \r\n"):
            problems.append(f"{unit.path} starts or ends with a space or line break")
        while around and around[-1].end <= unit.start:
            around.pop()
        if around and unit.end > around[-1].end:
            problems.append(f"{unit.path} lies partly in {around[-1].path}")
        around.append(unit)
    return problems


@functools.lru_cache(maxsize=None)
def read_once(data):
    """The reader's answer for a file, or its refusal. A second reading could differ from the one that was checked."""
    try:
        reading = read(data)
    except Unreadable as error:
        return None, error
    return reading._replace(units=tuple(reading.units)), None


def read_edition(data):
    """What the reader returns, refused when a value would mean something else to the Engine than it does here."""
    reading, refusal = read_once(data)
    if refusal:
        raise refusal
    if "" in (reading.work, reading.edition):
        raise Stop("reader.py returned an empty name for a law or edition; return None when the file states none")
    for unit in reading.units:
        labels = [unit.article, unit.path] + ([] if unit.paragraph is None else [unit.paragraph])
        named = all(isinstance(label, str) and label for label in labels)
        placed = type(unit.start) is int and type(unit.end) is int and 0 <= unit.start < unit.end <= len(data)
        if not (named and placed and type(unit.repealed) is bool):
            raise Stop(f"reader.py returned a unit that can't be used: {unit}")
    return reading


def outline(data, units):
    """The file's lines, with [article, paragraph, repealed, start, end] for each unit. Skipped parts stay text."""
    paragraphs = [u for u in units if u.paragraph is not None]
    rows, at = [], 0
    for unit in sorted(units, key=lambda unit: (unit.start, unit.paragraph is not None)):
        rows += text_lines(data[at : max(at, unit.start)])
        rows.append([unit.article, unit.paragraph, unit.repealed, unit.start, unit.end])
        divided = unit.paragraph is None and any(unit.start <= p.start and p.end <= unit.end for p in paragraphs)
        at = max(at, unit.start if divided else unit.end)
    return rows + text_lines(data[at:])


def text_lines(data):
    return [line.strip() for line in data.decode("utf-8", "replace").splitlines() if line.strip()]


def stated_outlines(root):
    """outline.json as {(law, edition): outline}, refused when the Engine would trip over what it states."""
    outlines = json.loads((root / "outline.json").read_text(encoding="utf-8"))
    if not isinstance(outlines, dict) or not all(isinstance(editions, dict) for editions in outlines.values()):
        raise Stop("outline.json holds an object per law, with an outline per edition")
    outlines = {(work, label): stated for work, editions in outlines.items() for label, stated in editions.items()}
    for (work, label), stated in outlines.items():
        if not isinstance(stated, dict) or set(stated) != {"absent", "lines"}:
            raise Stop(f"outline.json, {work} {label}: an outline has 'absent' and 'lines', and nothing else")
        if not all(isinstance(stated[field], list) for field in stated):
            raise Stop(f"outline.json, {work} {label}: 'absent' and 'lines' are lists")
        for absent in stated["absent"]:
            whole = isinstance(absent, dict) and set(absent) == {"article", "paragraph"}
            labels = [absent["article"], "-" if absent["paragraph"] is None else absent["paragraph"]] if whole else []
            if not whole or not all(isinstance(text, str) and text for text in labels):
                raise Stop(
                    f"outline.json, {work} {label}: {absent!r} in 'absent' isn't "
                    '{"article": "7", "paragraph": null} or {"article": "7", "paragraph": "1"}'
                )
    return outlines


def stated_outline(root, work_id, label):
    return stated_outlines(root).get((work_id, label))


def check_cases(root, facts):
    """Every answer that differs from cases.json, and every case that differs from the frozen file itself."""
    findings, proven = [], set()
    files = {(work["work"], edition["edition"]): edition["file"]["path"] for work, edition in held_editions(facts)}
    for case in json.loads((root / "cases.json").read_text(encoding="utf-8")):
        fields = ["outcome", "edition"]
        if case["outcome"] == "found":
            fields += ["text", "start", "end", "repealed"]
            data = (root / files[case["work"], case["edition"]]).read_bytes()
            if data[case["start"] : case["end"]] != case["text"].encode("utf-8"):
                findings.append(("case_differs_from_file", case["title"]))
            proven.add((case["work"], case["edition"]))
        answer = lookup(root, facts, case["work"], case["article"], case.get("paragraph"), case["as_of"])
        for field in fields:
            if answer.get(field) != case.get(field):
                detail = f"{case['title']}\t{field}: {answer.get(field)!r}, not {case.get(field)!r}"
                findings.append(("answer_differs_from_case", detail))
    for (work_id, label), path in sorted(files.items()):
        try:
            read_edition((root / path).read_bytes())
        except Unreadable:
            continue
        if (work_id, label) not in proven:
            findings.append(("edition_without_found_case", f"{work_id} {label}"))
    return findings


def require_clean_inputs(root, facts):
    findings = check_inputs(root, facts)
    if findings:
        raise Stop("\n".join(f"{code}\t{path}" for code, path in findings))


def is_in(window, day):
    return window["from"] <= day <= window.get("until", "9999-12-31")


def lookup(root, facts, work_id, article, paragraph, as_of):
    """What the reader finds for one day. Only the Engine weighs when an edition was shown or registered."""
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
        units = read_edition(data).units
    except Unreadable as error:
        return {**answer, "outcome": "unsupported_format", "unreadable": {"reason": error.reason, "at": error.at}}
    found = [u for u in units if (u.article, u.paragraph) == (article, paragraph)]
    same_article = [u for u in units if (u.article, u.paragraph) == (article, None)]
    if not found:
        stated = stated_outline(root, work_id, edition["edition"])
        if stated is None:
            return {**answer, "outcome": "not_indexed", "outline": {"absent": [], "lines": outline(data, units)}}
        proven = {"article": article, "paragraph": paragraph} in stated["absent"]
        return {**answer, "outcome": "absent_in_edition" if proven else "not_indexed"}
    if len(found) > 1 or len(same_article) > 1:
        return {**answer, "outcome": "ambiguous_in_edition", "candidates": [u.path for u in found]}
    unit = found[0]
    text = data[unit.start : unit.end].decode("utf-8", "replace")
    place = {"path": unit.path, "start": unit.start, "end": unit.end}
    return {**answer, "outcome": "found", **place, "repealed": unit.repealed, "text": text}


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
    findings = check_cases(root, facts)
    if findings:
        raise Stop("\n".join(f"{code}\t{detail}" for code, detail in findings))
    shutil.copytree(root / "inputs", out / "inputs")
    manifest = {"contract": "checkablelaw.source-manifest/0.1", **json.loads(json.dumps(facts))}
    for work, edition in held_editions(manifest):
        file = edition["file"]
        data = (root / file["path"]).read_bytes()
        file["size"] = len(data)
        try:
            units = read_edition(data).units
        except Unreadable as error:
            edition["reading"] = "unsupported_format"
            edition["unreadable"] = {"reason": error.reason, "at": error.at}
            continue
        edition["reading"] = "indexed"
        edition["index"] = f"editions/{work['work']}/{edition['edition']}.index.json"
        index = {"format": INDEX_FORMAT, "work": work["work"], "expression": edition["edition"]}
        stated = stated_outline(root, work["work"], edition["edition"])
        # Never complete: nothing here can tell whether the reader missed an annex or a paragraph.
        index.update(file=Path(file["path"]).name, complete=False, units=[unit._asdict() for unit in units])
        index["absent"] = stated["absent"] if stated else []
        write_json(out / edition["index"], index)
    paths = sorted(p.relative_to(out).as_posix() for p in out.rglob("*") if p.is_file())
    manifest["files"] = [
        {"path": p, "size": (out / p).stat().st_size, "sha256": hashlib.sha256((out / p).read_bytes()).hexdigest()}
        for p in paths
    ]
    write_json(out / "source.json", manifest)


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
            for work, edition in held_editions(facts):
                if stated_outline(ROOT, work["work"], edition["edition"]) is None:
                    print(f"no outline\t{work['work']} {edition['edition']}\tonly the bounds in cases are checked")
            return 0
        require_clean_inputs(ROOT, facts)
        if args.command == "lookup":
            answer = lookup(ROOT, facts, args.work, args.article, args.paragraph, args.as_of)
            print(json.dumps(answer, indent=2, ensure_ascii=False))
            return 0
        for work, edition in held_editions(facts):
            path = edition["file"]["path"]
            stated = stated_outline(ROOT, work["work"], edition["edition"])
            vouched = "own and publisher digest" if edition["file"]["publisher_sha512"] else "own digest only"
            try:
                named = "names its edition" if read_edition((ROOT / path).read_bytes()).edition else "names no edition"
                named += "\tstates every bound" if stated else "\tstates bounds only in cases"
            except Unreadable:
                named = "not read"
            print(f"ok\t{path}\t{vouched}\t{named}")
        return 0
    except KeyError as error:
        print(f"facts.json, cases.json or inputs/RETRIEVAL.tsv lacks {error}", file=sys.stderr)
    except (Stop, OSError, json.JSONDecodeError) as error:
        print(error, file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())

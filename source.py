#!/usr/bin/env python3
"""Checks a Source's frozen files, tries its reader and builds its package. Offline, standard library only.

facts.json holds what you and the publisher state. Everything that can be computed is computed here.
"""

import argparse
import csv
import datetime
import functools
import hashlib
import itertools
import json
import re
import shutil
import sys
from bisect import bisect_left, bisect_right
from collections import Counter
from pathlib import Path, PurePosixPath

from reader import Unreadable, read, read_publisher_list

WITNESS_FAILED = None
try:
    import witness
except (Exception, SystemExit) as error:
    witness = None
    if not isinstance(error, ModuleNotFoundError) or error.name != "witness":
        WITNESS_FAILED = type(error).__name__

ROOT = Path(__file__).resolve().parent
OUR_RECORDS = {"inputs/PROVENANCE.md", "inputs/RETRIEVAL.tsv"}
# The Engine accepts only this name for an index, whatever the Source's country or format.
INDEX_FORMAT = "source-nl-bwb/index@1"


class Stop(Exception):
    """The Source's own files are wrong, so there is no answer to give."""


def read_json(root, name):
    try:
        return json.loads((root / name).read_text(encoding="utf-8"))
    except (json.JSONDecodeError, UnicodeError) as error:
        raise Stop(f"{name}: {error}") from None


def load_facts(root):
    facts = read_json(root, "facts.json")
    seen = set()
    for work in facts["works"]:
        if work["work"] in seen:
            raise Stop(f"facts.json lists {work['work']} more than once; put all its editions in one entry")
        seen.add(work["work"])
        editions = [edition["edition"] for edition in work["editions"]]
        for edition in editions:
            if editions.count(edition) > 1:
                raise Stop(f"facts.json lists {work['work']} {edition} more than once")
        periods, times = [work["coverage"]], [work["publisher_manifest"]["generated_at"]]
        if "register_live_from" in work or "register_live_from_basis" in work:
            basis = work.get("register_live_from_basis")
            if "register_live_from" not in work or basis not in ("publisher_stated", "inferred_from_register"):
                raise Stop(
                    f"facts.json, {work['work']}: register_live_from and register_live_from_basis go together, and "
                    "the basis is 'publisher_stated' or 'inferred_from_register'"
                )
            times.append(work["register_live_from"])
        for edition in work["editions"]:
            periods += [edition["in_force"], edition["shown"]]
            times.append(edition["registered_at"])
            if "withdrawn" in edition:
                withdrawn = edition["withdrawn"]
                usable = isinstance(withdrawn, dict) and "last_seen_generated_at" in withdrawn
                if edition["held"] is not False or not usable:
                    raise Stop(
                        f"facts.json, {work['work']}: {edition['edition']} is withdrawn, so it needs \"held\": false "
                        "and a last_seen_generated_at in 'withdrawn', which may be null"
                    )
                if withdrawn["last_seen_generated_at"] is not None:
                    times.append(withdrawn["last_seen_generated_at"])
        for period in periods:
            if period_problem(period):
                raise Stop(f"facts.json, {work['work']}: {period_problem(period)}")
        for time in times:
            try:
                instant(time)
            except (TypeError, ValueError, OverflowError):
                raise Stop(
                    f"facts.json, {work['work']}: {time!r} isn't a time written as YYYY-MM-DDTHH:MM:SS+HH:MM"
                ) from None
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
    if not isinstance(period, dict) or "from" not in period or not set(period) <= {"from", "until"}:
        return f"a period has 'from' and may have 'until', not {period!r}"
    for date in period.values():
        try:
            day(date)
        except (TypeError, ValueError):
            return f"{date!r} isn't a day written as YYYY-MM-DD"
    if not overlap(period, period):
        return f"{period['from']} to {period['until']} ends before it starts"
    return None


def instant(text):
    """A time as (UTC, nanoseconds). Publishers write more decimals than datetime keeps, and the Engine reads nine."""
    pattern = r"(dddd-dd-ddT(?!24)dd:dd:dd)(?:\.(d{1,9}))?([+-]dd:[0-5]d)".replace("d", "[0-9]")
    match = re.fullmatch(pattern, text)
    if match is None:
        raise ValueError(text)
    moment = datetime.datetime.fromisoformat(match[1] + match[3]).astimezone(datetime.timezone.utc)
    return moment, int((match[2] or "").ljust(9, "0"))


def amsterdam_offset(moment):
    """The clock the Engine's days run on. Computed, because Python doesn't always find a time zone database."""

    def last_sunday(month):
        day = datetime.datetime(moment.year, month, 31, 1, tzinfo=datetime.timezone.utc)
        return day - datetime.timedelta(days=day.isoweekday() % 7)

    return datetime.timedelta(hours=2 if last_sunday(3) <= moment < last_sunday(10) else 1)


def amsterdam_day(moment):
    return (moment + amsterdam_offset(moment)).date().isoformat()


def end_of_day(date):
    if date < "1996-01-01":
        raise Stop(f"{date} is before 1996-01-01, the first day the Engine can ask about")
    noon = datetime.datetime.fromisoformat(date + "T12:00:00+00:00")
    return noon + datetime.timedelta(hours=11, minutes=59, seconds=59) - amsterdam_offset(noon), 999_999_999


def overlap(*periods):
    return max(p["from"] for p in periods) <= min(p.get("until", "9999-12-31") for p in periods)


def held_editions(facts):
    for work in facts["works"]:
        for edition in work["editions"]:
            if edition["held"]:
                yield work, edition


def recorded_files(root):
    try:
        with open(root / "inputs/RETRIEVAL.tsv", encoding="utf-8", newline="") as rows:
            return {row["path"]: row for row in csv.DictReader(rows, delimiter="\t")}
    except (UnicodeError, csv.Error) as error:
        raise Stop(f"inputs/RETRIEVAL.tsv: {error}") from None
    except KeyError as error:
        raise Stop(f"inputs/RETRIEVAL.tsv: the first line has no column {error}") from None


def files_in_use(facts):
    manifests = {work["publisher_manifest"]["path"] for work in facts["works"]}
    return manifests | {edition["file"]["path"] for _, edition in held_editions(facts)}


def loose_files(root, facts):
    """The recorded files that facts.json ties to no edition, with their SHA-256. Any of them can be an annex."""
    used = files_in_use(facts)
    return {path: row["sha256"] for path, row in sorted(recorded_files(root).items()) if path not in used}


def check_inputs(root, facts):
    """Every problem with the files in inputs/, as (code, path)."""
    findings, recorded = [], recorded_files(root)
    present = {p.relative_to(root).as_posix() for p in (root / "inputs").rglob("*") if not p.is_dir()}
    findings += [("unlisted_file", path) for path in sorted(present - OUR_RECORDS - set(recorded))]
    findings += [("missing_file", path) for path in sorted(set(recorded) - present)]
    for path in sorted(present & set(recorded)):
        data = (root / path).read_bytes()
        if str(len(data)) != recorded[path]["bytes"] or hashlib.sha256(data).hexdigest() != recorded[path]["sha256"]:
            findings.append(("own_digest_mismatch", path))

    manifests = {work["publisher_manifest"]["path"] for work in facts["works"]}
    findings += [("not_in_retrieval_record", path) for path in sorted(files_in_use(facts) - set(recorded))]
    for _, edition in held_editions(facts):
        path, stated = edition["file"]["path"], edition["file"]["publisher_sha512"]
        if stated and (root / path).is_file() and hashlib.sha512((root / path).read_bytes()).hexdigest() != stated:
            findings.append(("publisher_digest_mismatch", path))
    # A reader can stop on a damaged file, and then nothing would name that file. So read nothing until all are intact.
    if findings:
        return findings
    lists = {}
    for manifest in sorted(manifests):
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
            findings += check_edition(work["work"], edition, listed, everything, recorded)
        editions = {edition["edition"] for edition in work["editions"]}
        findings += [
            ("publisher_edition_left_out", f"{row.work} {row.edition}")
            for row in listed
            if row.work == work["work"] and row.edition not in editions and overlap(row.in_force, work["coverage"])
        ]
        made_on = amsterdam_day(instant(work["publisher_manifest"]["generated_at"])[0])
        askable = {"from": min("1996-01-01", made_on), "until": made_on}
        findings += [
            ("editions_shown_on_the_same_days", f"{work['work']} {a['edition']} {b['edition']}")
            for a, b in itertools.combinations([e for e in work["editions"] if "withdrawn" not in e], 2)
            if overlap(a["in_force"], b["in_force"], work["coverage"]) and overlap(a["shown"], b["shown"], askable)
        ]
    # The same goes for a difference with the publisher's list, which can be why a reading stops.
    if findings:
        return findings
    for work, edition in held_editions(facts):
        findings += check_reading(root, work["work"], edition["edition"], edition["file"]["path"])
    return findings


def names(listed_file, path):
    """Whether the publisher's list means this path: the file's name, with as many folders as the list gives."""
    parts = PurePosixPath(listed_file or "").parts
    return bool(parts) and PurePosixPath(path).parts[-len(parts) :] == parts


def check_edition(work_id, edition, listed, everything, recorded):
    """Compares an edition's days, file name and digest with one row of the publisher's list, so rows can't mix."""
    name = f"{work_id} {edition['edition']}"
    rows = [row for row in listed if (row.work, row.edition) == (work_id, edition["edition"])]
    if edition.get("withdrawn", {}).get("how") == "removed_from_manifest":
        return [("removed_edition_in_publisher_list", name)] if rows else []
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
    return findings


def check_reading(root, work_id, label, path):
    """Compares the edition a file names with facts.json, and what the reader made of the file with outline.json."""
    data, stated = (root / path).read_bytes(), stated_outline(root, work_id, label)
    try:
        reading = read_edition(data)
    except Unreadable:
        return [("outline_for_unreadable_file", path)] if stated else []
    findings = []
    if (reading.work or work_id, reading.edition or label) != (work_id, label):
        findings.append(("file_names_another_edition", f"{path}\t{reading.work} {reading.edition}"))
    findings += [("unit_bounds_impossible", f"{path}\t{problem}") for problem in impossible_bounds(data, reading.units)]
    findings += [(code, f"{path}\t{detail}") for code, detail in check_second_reading(data, reading.units, stated)]
    if stated is None:
        return findings
    lines, found = stated["lines"], outline(data, reading.units)
    if lines != found:
        rows = []
        for whose, these, others in (("reader", found, lines), ("outline", lines, found)):
            for number, row in enumerate(these, 1):
                if row not in others:
                    # A CI log can be public, so anything but a unit's labels and place is only counted.
                    is_unit = isinstance(row, list) and [type(value) for value in row[2:]] == [bool, int, int]
                    place = json.dumps(row, ensure_ascii=False) if is_unit else "text"
                    rows.append(f"only in {whose}, row {number}: {place}")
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


@functools.lru_cache(maxsize=None)
def second_reading(data):
    """The parts witness.py finds, or None when there is no second reading. Refused when they can't be used."""
    if WITNESS_FAILED:
        raise Stop(f"witness.py can't be loaded: {WITNESS_FAILED}")
    if witness is None:
        return None
    try:
        parts, pattern = witness.parts(data), witness.ARTICLE
    except (Exception, SystemExit) as error:
        # The error's own text can quote the law.
        at, where = error.__traceback__, ""
        while at:
            file = Path(at.tb_frame.f_code.co_filename).resolve()
            where = f"{file.name}:{at.tb_lineno}" if file.parent == ROOT else where
            at = at.tb_next
        raise Stop(f"witness.py stopped with {type(error).__name__} at {where}") from None
    if parts is None:
        return None
    if not isinstance(pattern, re.Pattern) or not isinstance(pattern.pattern, str):
        raise Stop("witness.py: ARTICLE is a compiled pattern for text")
    if not isinstance(parts, (list, tuple)):
        raise Stop("witness.py: parts() returns a list of Part, or None")
    around = []
    for number, part in enumerate(parts, 1):
        whole = isinstance(part, tuple) and getattr(part, "_fields", None) == PART
        placed = whole and type(part.start) is int and type(part.end) is int and 0 <= part.start < part.end <= len(data)
        labels = [part.article, part.paragraph] if placed else []
        named = placed and all(label is None or isinstance(label, str) and label.strip() for label in labels)
        if not named or type(part.no_law) is not bool or (part.article is None or part.no_law) and part.paragraph:
            raise Stop(f"witness.py returned a part that can't be used: number {number}")
        if part.no_law and part.article:
            raise Stop(f"witness.py: part {number} is an article and holds no law, which can't both be true")
    parts = tuple(sorted(parts, key=lambda part: (part.start, -part.end, part.no_law)))
    for part in parts:
        while around and around[-1].end <= part.start:
            around.pop()
        if around and part.end > around[-1].end:
            raise Stop(f"witness.py: bytes {part.start} to {part.end} lie partly in another part")
        if around and around[-1].no_law and not part.no_law:
            raise Stop(f"witness.py: bytes {part.start} to {part.end} are law inside a part without law")
        around.append(part)
    return parts


PART = ("start", "end", "article", "paragraph", "no_law")


def check_second_reading(data, units, stated):
    """Every unit has to stand in both readings, and the second has to account for the whole file."""
    parts = second_reading(data)
    if parts is None:
        return []
    findings = [("part_of_file_unaccounted", f"bytes {start} to {end}") for start, end in unaccounted(data, parts)]
    places = {(part.article, part.paragraph, part.start, part.end) for part in parts if part.article}
    findings += [
        ("unit_differs_from_second_reading", f"{unit.path} {unit.start} {unit.end}")
        for unit in units
        if (unit.article, unit.paragraph, unit.start, unit.end) not in places
    ]
    once = Counter((unit.article, unit.paragraph) for unit in units)
    again = Counter((article, paragraph) for article, paragraph, _, _ in places)
    # A lookup would answer with the one the reader found, as if there were no other.
    findings += [
        ("unit_twice_in_second_reading", json.dumps(labels, ensure_ascii=False))
        for labels, count in again.items()
        if 0 < once[labels] < count
    ]
    for absent in stated["absent"] if stated else []:
        if any(names_part(absent, part) for part in parts):
            findings.append(("absent_unit_in_second_reading", json.dumps(labels_of(absent), ensure_ascii=False)))
    return findings


def labels_of(absent):
    return {"article": absent["article"], "paragraph": absent["paragraph"]}


def spelled(label):
    """What a label says however it's written: 02, 2. and (2) all say 2, and 2 A says 2a. But 1.02 isn't 1.2."""
    said = " ".join(label.casefold().split()).strip(" .()[]-").lstrip("0")
    return re.sub(r"(?<=\d) (?=[^\W\d_])", "", said) or label


def names_part(absent, part):
    if part.article is None or spelled(part.article) != spelled(absent["article"]):
        return False
    paragraph = absent["paragraph"]
    return paragraph is None or part.paragraph is not None and spelled(part.paragraph) == spelled(paragraph)


SIGN = r"[-+/,;&~‐-―…−]"
LATIN = "bis|ter|quater|quinquies|sexies|septies|octies|novies|nonies|decies"
OPEN_ENDED = re.compile(rf"{SIGN}.*|.*{SIGN}|.*\d\W*(?:ff|e\.?\s?v)|.*\d\W*\s\W*(?!(?:{LATIN})\Z)[^\W\d_]{{2,}}", re.S)


def open_ended(label):
    """Whether a label has no end, such as 5- or 5 ff. A word after the number says so too, unless it's like 7 bis."""
    text = " ".join(label.casefold().split())
    return ".." in text or bool(OPEN_ENDED.fullmatch(text.strip(" .()[]")))


def one_article(label):
    return not open_ended(label) and any(witness.ARTICLE.fullmatch(text) for text in (label, spelled(label)))


def one_paragraph(label):
    """No pattern says what a paragraph's number looks like: 2-4 and 2 and 3 are several, but 1.2 and 1(a) are one."""
    several = re.search(r"[^\W_](?!(?:\.|\)?\()[^\W_])[\W_]+[^\W_]", spelled(label))
    return not several and not open_ended(label)


def unclear_labels(parts, absent):
    """The outermost parts whose label may stand for more numbers, so the absent one can be among them."""
    places, at = [], 0
    for part in sorted(parts, key=lambda part: (part.start, -part.end)):
        if part.start < at or part.article is None:
            continue
        beside = absent["paragraph"] and part.paragraph and spelled(part.article) == spelled(absent["article"])
        if not one_article(part.article) or beside and not one_paragraph(part.paragraph):
            places.append((part.start, part.end))
            at = part.end
    return places


def uncovered(data, start, end, spans):
    """The pieces of data[start:end] outside the spans, without the blanks around them."""
    pieces, at = [], start
    for first, last in sorted(spans) + [(end, end)]:
        text = data[at : max(at, min(first, end))]
        if text.strip():
            begin = at + len(text) - len(text.lstrip())
            pieces.append((begin, begin + len(text.strip())))
        at = max(at, last)
    return pieces


def unaccounted(data, parts):
    """What no part covers. A part that holds other parts is only covered by those, so nothing in it is passed over."""
    whole = [0, len(data), []]
    holders, around = [whole], [whole]
    for start, end in sorted({(part.start, part.end) for part in parts}, key=lambda place: (place[0], -place[1])):
        while len(around) > 1 and around[-1][1] <= start:
            around.pop()
        around[-1][2].append((start, end))
        around.append([start, end, []])
        holders.append(around[-1])
    gaps = (uncovered(data, start, end, inner) for start, end, inner in holders if inner or [start, end] == whole[:2])
    return sorted(set(itertools.chain(*gaps)))


def places_to_check(data, units, parts, absent):
    """Where the absent one could still be: text nobody divided, unclear labels, its number in parts without law."""

    beside = [(part.start, part.end) for part in parts if part.no_law]
    edges = sorted({edge for part in parts for edge in (part.start, part.end)})

    def unread(start, end, read):
        """Split where the second reading starts a part, so that two annexes are two places."""
        pieces = []
        for first, last in uncovered(data, start, end, read + beside):
            cuts = [first, *edges[bisect_right(edges, first) : bisect_left(edges, last)], last]
            for piece in zip(cuts, cuts[1:]):
                pieces += uncovered(data, *piece, [])
        return pieces

    def numbered(start, end, read, label):
        words = re.sub(r"(?<=\d)(?=[^\W\d_])", " ", spelled(label)).split()
        word = re.compile(r"(?<![0-9A-Za-z])0*" + r"\s*".join(map(re.escape, words)) + r"(?![0-9A-Za-z])")

        def named(place):
            # As text, because bytes have no upper and lower case outside ASCII.
            return word.search(data[slice(*place)].decode("utf-8", "replace").casefold())

        inside = [place for place in beside if start <= place[0] and place[1] <= end]
        return [place for place in inside if named(place) and uncovered(data, *place, read)]

    every_unit = [(unit.start, unit.end) for unit in units]
    places = unread(0, len(data), every_unit) + unclear_labels(parts, absent)
    whole_article = {"article": absent["article"], "paragraph": None}
    same = [part for part in parts if part.paragraph is None and names_part(whole_article, part)]
    if not same:
        for part in parts:
            if part.article is None and not part.no_law:
                inside = [(start, end) for start, end in every_unit if part.start <= start and end <= part.end]
                places += unread(part.start, part.end, inside)
        # The heading of another article can name this one, so parts without law count inside articles too.
        return sorted(set(places + numbered(0, len(data), [], absent["article"])))
    for article in same:
        whole = (article.start, article.end)
        paragraphs = [(u.start, u.end) for u in units if u.paragraph and whole[0] <= u.start and u.end <= whole[1]]
        places += unread(*whole, paragraphs) + numbered(*whole, paragraphs, absent["paragraph"])
    return sorted(set(places))


def place_of(mention):
    """Bytes in the edition's own file as (start, end), or the path of a loose file, which is one place as a whole."""
    return mention["file"] if "file" in mention else tuple(mention["at"])


def named_places(places):
    spans = ["{} to {}".format(*place) for place in places if not isinstance(place, str)]
    files = [f"the whole file {place}" for place in places if isinstance(place, str)]
    return ", ".join((["bytes " + ", ".join(spans)] if spans else []) + files)


def given_reasons(absent):
    return [(place_of(m), " ".join(m["reason"].casefold().split())) for m in absent.get("mentions", [])]


def unproven(data, units, every_absent, absent, loose):
    """Why one of the stated absences isn't proven, or None. Only then does it count, in a lookup and the package."""
    parts, given = second_reading(data), absent.get("mentions", [])
    if parts is None:
        return "there is no second reading of this file"
    if not witness.ARTICLE.fullmatch(absent["article"]):
        return "this isn't an article number in this register"
    places = [*loose, *places_to_check(data, units, parts, absent)]
    stated = [place_of(mention) for mention in given]
    missing = [place for place in places if place not in stated]
    if missing:
        shown = named_places(missing[:5])
        return f"nobody accounted for {len(missing)} place(s) where it could be, such as {shown}"
    if len(stated) != len(places):
        return "a mention points at a place that isn't one to check, or at the same place twice"
    digests = {place: loose.get(place) or hashlib.sha256(data[slice(*place)]).hexdigest() for place in places}
    if any(digests[place_of(mention)] != mention["sha256"] for mention in given):
        return "a mention has another SHA-256 than the bytes it points at"
    reasons = [reason for _, reason in given_reasons(absent)]
    if any(len(reason.split()) < 3 for reason in reasons) or len(set(reasons)) < len(reasons):
        return "each mention needs its own reason, in at least three words"
    elsewhere = {pair for other in every_absent if other is not absent for pair in given_reasons(other)}
    if elsewhere & set(given_reasons(absent)):
        return "a mention repeats the place and reason of another entry; say why this article or paragraph isn't there"
    return None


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
    outlines = read_json(root, "outline.json")
    if not isinstance(outlines, dict) or not all(isinstance(editions, dict) for editions in outlines.values()):
        raise Stop("outline.json holds an object per law, with an outline per edition")
    outlines = {(work, label): stated for work, editions in outlines.items() for label, stated in editions.items()}
    for (work, label), stated in outlines.items():
        if not isinstance(stated, dict) or set(stated) != {"absent", "lines"}:
            raise Stop(f"outline.json, {work} {label}: an outline has 'absent' and 'lines', and nothing else")
        if not all(isinstance(stated[field], list) for field in stated):
            raise Stop(f"outline.json, {work} {label}: 'absent' and 'lines' are lists")
        for absent in stated["absent"]:
            whole = isinstance(absent, dict) and set(absent) - {"mentions"} == {"article", "paragraph"}
            whole = whole and usable_mentions(absent.get("mentions", []))
            labels = [absent["article"], "-" if absent["paragraph"] is None else absent["paragraph"]] if whole else []
            if not whole or not all(isinstance(text, str) and text for text in labels):
                raise Stop(
                    f"outline.json, {work} {label}: entry {stated['absent'].index(absent) + 1} in 'absent' isn't "
                    '{"article": "7", "paragraph": null} or {"article": "7", "paragraph": "1"}, with or without '
                    '\'mentions\': [{"at": [120, 164], "sha256": "...", "reason": "..."}], '
                    'or "file": "inputs/..." instead of "at"'
                )
    return outlines


def usable_mentions(mentions):
    def usable(mention):
        if not isinstance(mention, dict):
            return False
        texts = [mention.get("sha256"), mention.get("reason")]
        if set(mention) == {"file", "sha256", "reason"}:
            texts.append(mention["file"])
        elif set(mention) == {"at", "sha256", "reason"}:
            at = mention["at"]
            if not (isinstance(at, list) and [type(offset) for offset in at] == [int, int] and 0 <= at[0] < at[1]):
                return False
        else:
            return False
        return all(isinstance(text, str) and text.strip() for text in texts)

    return isinstance(mentions, list) and all(map(usable, mentions))


def stated_outline(root, work_id, label):
    return stated_outlines(root).get((work_id, label))


def check_cases(root, facts):
    """Every answer that differs from cases.json, and every case that differs from the frozen file itself."""
    findings, proven = [], set()
    files = {(work["work"], edition["edition"]): edition["file"]["path"] for work, edition in held_editions(facts)}
    for case in read_json(root, "cases.json"):
        for field in {"as_of", "as_known_on"} & set(case):
            try:
                day(case[field])
            except (TypeError, ValueError):
                problem = f"{field} {case[field]!r} isn't a day written as YYYY-MM-DD"
                raise Stop(f"cases.json, {case['title']}: {problem}") from None
        fields = ["outcome", "edition"]
        if case["outcome"] == "found":
            fields += ["text", "start", "end", "repealed"]
            data = (root / files[case["work"], case["edition"]]).read_bytes()
            if data[case["start"] : case["end"]] != case["text"].encode("utf-8"):
                findings.append(("case_differs_from_file", case["title"]))
            proven.add((case["work"], case["edition"]))
        days = (case["as_of"], case.get("as_known_on"))
        answer = lookup(root, facts, case["work"], case["article"], case.get("paragraph"), *days)
        for field in fields:
            if answer.get(field) != case.get(field):
                detail = "differs" if field == "text" else f"{answer.get(field)!r}, not {case.get(field)!r}"
                findings.append(("answer_differs_from_case", f"{case['title']}\t{field}: {detail}"))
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


def choose_edition(work, as_of, as_known_on):
    """The edition the Engine picks, or its outcome when it picks none. The rows of its decision table, in order."""
    generated_at = instant(work["publisher_manifest"]["generated_at"])
    cut_off = generated_at if as_known_on is None else end_of_day(as_known_on)
    if not is_in(work["coverage"], as_of):
        return None, "outside_coverage"
    if cut_off > generated_at:
        return None, "outside_knowledge"
    shown_on = amsterdam_day(cut_off[0])
    editions = [e for e in work["editions"] if is_in(e["in_force"], as_of)]
    if not editions:
        raise Stop(f"facts.json lists no edition of {work['work']} in force on {as_of}, a day it covers")
    shown = [e for e in editions if is_in(e["shown"], shown_on)]
    if not shown:
        return None, "not_shown"
    if len(shown) > 1:
        names = ", ".join(e["edition"] for e in shown)
        raise Stop(f"{len(shown)} editions of {work['work']} in force on {as_of} were shown on {shown_on}: {names}")
    live_from = instant(work["register_live_from"]) if "register_live_from" in work else None
    if live_from and live_from <= cut_off < instant(shown[0]["registered_at"]):
        return None, "not_confirmed"
    return shown[0], None


def lookup(root, facts, work_id, article, paragraph, as_of, as_known_on=None):
    """What the reader finds in the edition in force on one day, as the publisher showed it on another."""
    work = next((w for w in facts["works"] if w["work"] == work_id), None)
    if work is None:
        return {"outcome": "work_not_in_package"}
    edition, refusal = choose_edition(work, as_of, as_known_on)
    if refusal:
        return {"outcome": refusal}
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
        asked = [a for a in stated["absent"] if (a["article"], a["paragraph"]) == (article, paragraph)]
        loose = loose_files(root, facts)
        proven = any(unproven(data, units, stated["absent"], absent, loose) is None for absent in asked)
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
    for _, edition in held_editions(facts):
        data = (root / edition["file"]["path"]).read_bytes()
        if read_once(data)[0] and second_reading(data) is None:
            raise Stop(
                f"no_second_reading\t{edition['file']['path']}\twitness.py has to find the articles and paragraphs "
                "again without reader.py. Until it does, nothing can tell whether a start or end is right."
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
        absences, loose = stated["absent"] if stated else [], loose_files(root, facts)
        index["absent"] = [labels_of(a) for a in absences if unproven(data, units, absences, a, loose) is None]
        write_json(out / edition["index"], index)
    paths = sorted(p.relative_to(out).as_posix() for p in out.rglob("*") if p.is_file())
    manifest["files"] = [
        {"path": p, "size": (out / p).stat().st_size, "sha256": hashlib.sha256((out / p).read_bytes()).hexdigest()}
        for p in paths
    ]
    write_json(out / "source.json", manifest)


def print_absences(root, facts):
    """Names the stated absences that don't count, and those that rest on a reason only a person can judge."""
    for work, edition in held_editions(facts):
        stated = stated_outline(root, work["work"], edition["edition"])
        data = (root / edition["file"]["path"]).read_bytes()
        for number, absent in enumerate(stated["absent"] if stated else [], 1):
            name = f"{work['work']} {edition['edition']}\t{json.dumps(labels_of(absent), ensure_ascii=False)}"
            why = unproven(data, read_edition(data).units, stated["absent"], absent, loose_files(root, facts))
            if why:
                print(f"absence not proven\t{name}\t{why}")
            elif absent.get("mentions"):
                places = named_places([place_of(mention) for mention in absent["mentions"]])
                print(f"absence rests on your reasons\t{name}\tentry {number} in 'absent', {places}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check-inputs", help="check every frozen file against your own and the publisher's digest")
    ask = commands.add_parser("lookup", help="try the reader on one article and day")
    ask.add_argument("work")
    ask.add_argument("article")
    ask.add_argument("as_of", type=day, metavar="YYYY-MM-DD")
    ask.add_argument("--paragraph")
    ask.add_argument("--as-known-on", type=day, metavar="YYYY-MM-DD", help="as the publisher showed the law that day")
    commands.add_parser("build-package", help="write the package into an empty folder").add_argument("out", type=Path)
    args = parser.parse_args()
    try:
        facts = load_facts(ROOT)
        if args.command == "build-package":
            build_package(ROOT, facts, args.out)
            print(f"built {facts['package']['name']} {facts['package']['version']} in {args.out}")
            print_absences(ROOT, facts)
            return 0
        require_clean_inputs(ROOT, facts)
        if args.command == "lookup":
            answer = lookup(ROOT, facts, args.work, args.article, args.paragraph, args.as_of, args.as_known_on)
            print(json.dumps(answer, indent=2, ensure_ascii=False))
            return 0
        for work, edition in held_editions(facts):
            path = edition["file"]["path"]
            data = (ROOT / path).read_bytes()
            vouched = "own and publisher digest" if edition["file"]["publisher_sha512"] else "own digest only"
            try:
                reading, parts = read_edition(data), second_reading(data)
                named = "names its edition" if reading.edition else "names no edition"
                named += "\tread once, so no package" if parts is None else "\tread twice"
                units = {(unit.article, unit.paragraph) for unit in reading.units}
                skipped = [p for p in parts or [] if p.article and (p.article, p.paragraph) not in units]
                if skipped:
                    named += f", {len(skipped)} only in the second reading"
            except Unreadable:
                named = "not read"
            print(f"ok\t{path}\t{vouched}\t{named}")
        print_absences(ROOT, facts)
        return 0
    except KeyError as error:
        print(f"facts.json, cases.json or inputs/RETRIEVAL.tsv lacks {error}", file=sys.stderr)
    except (Stop, OSError, json.JSONDecodeError, UnicodeError) as error:
        print(error, file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())

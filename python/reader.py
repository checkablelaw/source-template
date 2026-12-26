"""Reads the publisher's files. Replace this file to read another format.

read(data) finds the articles and paragraphs in one edition, and the law and edition the file itself names.
read_publisher_list(data) reads the publisher's own list of editions. Both get a file's untouched bytes and
return everything in it, or raise Unreadable. They never return part of a file.
"""

import re
from typing import Dict, List, NamedTuple, Optional
from xml.parsers import expat


class Unit(NamedTuple):
    article: str
    paragraph: Optional[str]  # None for a whole article
    path: str  # different for every unit in the file
    parents: List[str]
    start: int  # byte offsets into the file, end not included
    end: int
    status: str  # "current", "not_yet_in_force", "repealed", or "unknown" when the file doesn't say


class Reading(NamedTuple):
    work: Optional[str]  # as the file itself states it, None only when it doesn't
    edition: Optional[str]
    units: List[Unit]


class Listed(NamedTuple):
    """One edition as one row of the publisher's list states it. Never combine rows or fill in what a row leaves out."""

    work: str
    edition: str
    in_force: Dict[str, str]  # "from", and "until" when the row states an end
    file: Optional[str]  # the file's name, with its folders when the row gives them
    sha512: Optional[str]  # 128 lowercase hex digits, or None when the row states none
    withdrawn: Optional[bool] = None  # whether the row says the publisher took it back, None when it doesn't say


class Unreadable(Exception):
    def __init__(self, reason: str, at: int):
        super().__init__(f"{reason} at byte {at}")
        self.reason, self.at = reason, at


# The elements of Examplia's invented format, each with the element it must sit in.
PARENT = {"act": None, "title": "act", "article": "act", "para": "article"}
# The publisher's own words for a status.
MARKS = {"valid": "current", "planned": "not_yet_in_force", "gone": "repealed"}
# Its words for an edition it took back, and for one it didn't.
WITHDRAWN = {"yes": True, "no": False}


def status(name, mark, around):
    """What the file marks an element as, with the status of the element around it."""
    for status in ("repealed", "not_yet_in_force"):
        if status in (mark, around):
            return status
    # Only the article's own mark says that it's in force, and its paragraphs follow it.
    if name == "article" and mark == "current":
        return "current"
    return around if name == "para" else "unknown"


def read(data: bytes) -> Reading:
    if not data.startswith(b"<"):
        raise Unreadable("not_examplia_xml", 0)
    units: List[Unit] = []
    act = {}
    opened = []  # (element, number, status, start)
    parser = expat.ParserCreate()

    def start(name, attributes):
        at = parser.CurrentByteIndex
        inside = opened[-1][0] if opened else None
        number = attributes.get("number", "").strip()
        if name not in PARENT or PARENT[name] != inside or (name in ("article", "para") and not number):
            raise Unreadable("unsupported_structure", at)
        if name == "act":
            if not attributes.get("id") or not attributes.get("edition"):
                raise Unreadable("unnamed_edition", at)
            act.update(attributes)
        mark = attributes.get("status")
        if mark is not None and mark not in MARKS:
            raise Unreadable("unsupported_status", at)  # never guess what a new mark means
        around = opened[-1][2] if opened else "unknown"
        opened.append((name, number, status(name, MARKS.get(mark), around), at))

    def end(name):
        at = parser.CurrentByteIndex
        _, number, own, begin = opened.pop()
        if name not in ("article", "para"):
            return
        # After <para/>, expat already points at what follows, which can be the parent's closing tag.
        closing_tag = data[at : data.find(b">", at) + 1]
        if closing_tag[:2] != b"</" or closing_tag[2:-1].rstrip() != name.encode("ascii"):
            raise Unreadable("unsupported_structure", begin)
        article = opened[-1][1] if name == "para" else number
        parents = [f"Article{article}"] if name == "para" else []
        path = "/" + "/".join(parents + [f"{name.capitalize()}{number}"])
        if any(unit.path == path for unit in units):
            raise Unreadable("unsupported_structure", begin)
        paragraph = number if name == "para" else None
        units.append(Unit(article, paragraph, path, parents, begin, data.index(b">", at) + 1, own))

    def doctype(*_):
        raise Unreadable("unsupported_markup", parser.CurrentByteIndex)

    parser.StartElementHandler = start
    parser.EndElementHandler = end
    parser.StartDoctypeDeclHandler = doctype
    try:
        parser.Parse(data, True)
    except (expat.ExpatError, LookupError):  # LookupError: an encoding Python doesn't know
        raise Unreadable("malformed_xml", parser.ErrorByteIndex) from None
    if not units:
        raise Unreadable("no_articles", 0)
    return Reading(act["id"], act["edition"], sorted(units, key=lambda unit: unit.start))


def read_publisher_list(data: bytes) -> List[Listed]:
    rows: List[Listed] = []
    opened = []  # (element, work)
    parser = expat.ParserCreate()

    def start(name, attributes):
        at = parser.CurrentByteIndex
        if not opened and name == "editions" and attributes.get("work"):
            opened.append((name, attributes["work"]))
            return
        if len(opened) != 1 or name != "edition" or not attributes.get("label") or not attributes.get("in-force"):
            raise Unreadable("unsupported_structure", at)
        in_force = {"from": attributes["in-force"]}
        if "until" in attributes:
            in_force["until"] = attributes["until"]
        sha512 = attributes.get("sha512")
        if sha512 is not None:
            sha512 = sha512.lower()
            if not re.fullmatch("[0-9a-f]{128}", sha512):
                raise Unreadable("unsupported_digest", at)
        mark = attributes.get("withdrawn")
        if mark is not None and mark not in WITHDRAWN:
            raise Unreadable("unsupported_status", at)
        withdrawn = WITHDRAWN.get(mark)
        rows.append(Listed(opened[0][1], attributes["label"], in_force, attributes.get("file"), sha512, withdrawn))
        opened.append((name, None))

    def doctype(*_):
        raise Unreadable("unsupported_markup", parser.CurrentByteIndex)

    parser.StartElementHandler = start
    parser.EndElementHandler = lambda _: opened.pop()
    parser.StartDoctypeDeclHandler = doctype
    try:
        parser.Parse(data, True)
    except (expat.ExpatError, LookupError):
        raise Unreadable("malformed_xml", parser.ErrorByteIndex) from None
    return rows

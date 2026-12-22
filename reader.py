"""Finds the articles and paragraphs in one publisher file. Replace this file to read another format.

read(data) gets the file's untouched bytes and returns every unit in it, or raises Unreadable. It never
returns part of a file: a unit it leaves out counts as absent from that edition.
"""

from typing import List, NamedTuple, Optional
from xml.parsers import expat


class Unit(NamedTuple):
    article: str
    paragraph: Optional[str]  # None for a whole article
    path: str  # different for every unit in the file
    parents: List[str]
    start: int  # byte offsets into the file, end not included
    end: int
    repealed: bool


class Unreadable(Exception):
    def __init__(self, reason: str, at: int):
        super().__init__(f"{reason} at byte {at}")
        self.reason, self.at = reason, at


# The elements of Examplia's invented format, each with the element it must sit in.
PARENT = {"act": None, "title": "act", "article": "act", "para": "article"}


def read(data: bytes) -> List[Unit]:
    if not data.startswith(b"<"):
        raise Unreadable("not_examplia_xml", 0)
    units: List[Unit] = []
    opened = []  # (element, number, repealed, start)
    parser = expat.ParserCreate()

    def start(name, attributes):
        at = parser.CurrentByteIndex
        inside = opened[-1][0] if opened else None
        number = attributes.get("number", "").strip()
        if name not in PARENT or PARENT[name] != inside or (name in ("article", "para") and not number):
            raise Unreadable("unsupported_structure", at)
        opened.append((name, number, attributes.get("repealed") == "yes", at))

    def end(name):
        at = parser.CurrentByteIndex
        _, number, repealed, begin = opened.pop()
        if name not in ("article", "para"):
            return
        if data[at : at + 2] != b"</":  # <para/> has no text and no closing tag
            raise Unreadable("unsupported_structure", begin)
        article = opened[-1][1] if name == "para" else number
        parents = [f"Article{article}"] if name == "para" else []
        path = "/" + "/".join(parents + [f"{name.capitalize()}{number}"])
        if any(unit.path == path for unit in units):
            raise Unreadable("unsupported_structure", begin)
        paragraph = number if name == "para" else None
        units.append(Unit(article, paragraph, path, parents, begin, data.index(b">", at) + 1, repealed))

    def doctype(*_):
        raise Unreadable("unsupported_markup", parser.CurrentByteIndex)

    parser.StartElementHandler = start
    parser.EndElementHandler = end
    parser.StartDoctypeDeclHandler = doctype
    try:
        parser.Parse(data, True)
    except expat.ExpatError:
        raise Unreadable("malformed_xml", parser.ErrorByteIndex) from None
    if not units:
        raise Unreadable("no_articles", 0)
    return sorted(units, key=lambda unit: unit.start)

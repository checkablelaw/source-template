"""A second reading of each edition, made without reader.py. Replace this file together with reader.py.

parts(data) finds the articles and paragraphs again and says what else is in the file. Take another route than the
reader: another parser, labels from another place in the file, the publisher's own table of contents, or a list
made by hand. A second reading that calls the reader, or copies how it works, repeats its mistakes.

This one searches with regular expressions, because reader.py uses an XML parser.
"""

import re
from typing import List, NamedTuple, Optional


class Part(NamedTuple):
    start: int  # byte offsets into the file, end not included
    end: int
    article: Optional[str] = None
    paragraph: Optional[str] = None
    # True only when nobody could ask for anything in it, such as markup or a title. Never for an annex.
    no_law: bool = False
    # Of an article or paragraph: "current", "not_yet_in_force", "repealed" or "unknown".
    status: str = "unknown"


TOKEN = re.compile(rb"<!--.*?-->|<\?.*?\?>|<(/?)([a-z]+)([^>]*)>", re.S)
NUMBER = re.compile(rb"\snumber=(?:\"([^\"]*)\"|'([^']*)')")
MARK = re.compile(rb"\sstatus=(?:\"([^\"]*)\"|'([^']*)')")


def parts(data: bytes) -> Optional[List[Part]]:
    """Every part of the file, or None when there is no second route for it.

    Together they cover everything but spaces and line breaks. A part that holds other parts is covered by those.
    """
    found: List[Part] = []
    opened = []  # [element, number, start, end of the opening tag, whether it holds elements, the publisher's mark]
    for token in TOKEN.finditer(data):
        closing, name, attributes = token.groups()
        if name is None:
            if not any(element == "para" for element, *_ in opened):
                found.append(Part(token.start(), token.end(), no_law=True))
            continue
        if not closing:
            if opened:
                opened[-1][4] = True
            number = NUMBER.search(attributes)
            label = (number[1] or number[2] or b"").decode().strip() if number else ""
            mark = MARK.search(attributes)
            mark = mark and (mark[1] or mark[2] or b"")
            opened.append([name.decode(), label, token.start(), token.end(), False, mark])
        if closing or attributes.endswith(b"/"):
            found += closed(opened, token.start() if closing else token.end(), token.end())
    return found


def status(article, marks):
    """The article's own mark, and every mark on the way down to the unit, the article's included."""
    if unknown := set(marks) - {None, b"valid", b"planned", b"gone"}:
        raise ValueError(f"{len(unknown)} mark(s) this reading doesn't know")
    if b"gone" in marks:
        return "repealed"
    if b"planned" in marks:
        return "not_yet_in_force"
    return "current" if article == b"valid" else "unknown"


def closed(opened, closing_tag, end):
    marks = [mark for *_, mark in opened]
    element, number, start, inside, holds_elements, mark = opened.pop()
    around = [name for name, *_ in opened]
    if "para" in around:
        return []
    if element == "title":
        return [Part(start, end, no_law=True)]
    if element == "para" and around[-1:] == ["article"] and number:
        return [Part(start, end, opened[-1][1], number, status=status(marks[-2], marks))]
    tags = [Part(start, inside, no_law=True)] if holds_elements else []
    tags += [Part(closing_tag, end, no_law=True)] if holds_elements and closing_tag < end else []
    if element == "act":
        return tags
    if element == "article" and number:
        return tags + [Part(start, end, number, status=status(mark, marks))]
    return tags + [Part(start, end)]

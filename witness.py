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


# What the number of one article looks like in this register. Nothing else can be stated absent, and an article with
# another label, such as 5-9, may be the absent one. So this must not fit a label for several articles.
ARTICLE = re.compile("[0-9]+[a-z]*")

TOKEN = re.compile(rb"<!--.*?-->|<\?.*?\?>|<(/?)([a-z]+)([^>]*)>", re.S)
NUMBER = re.compile(rb"\snumber=(?:\"([^\"]*)\"|'([^']*)')")


def parts(data: bytes) -> Optional[List[Part]]:
    """Every part of the file, or None when there is no second route for it.

    Together they cover everything but spaces and line breaks. A part that holds other parts is covered by those.
    """
    found: List[Part] = []
    opened = []  # [element, number, start, end of the opening tag, whether it holds elements]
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
            opened.append([name.decode(), label, token.start(), token.end(), False])
        if closing or attributes.endswith(b"/"):
            found += closed(opened, token.start() if closing else token.end(), token.end())
    return found


def closed(opened, closing_tag, end):
    element, number, start, inside, holds_elements = opened.pop()
    around = [name for name, *_ in opened]
    if "para" in around:
        return []
    if element == "title":
        return [Part(start, end, no_law=True)]
    if element == "para" and around[-1:] == ["article"] and number:
        return [Part(start, end, opened[-1][1], number)]
    tags = [Part(start, inside, no_law=True)] if holds_elements else []
    tags += [Part(closing_tag, end, no_law=True)] if holds_elements and closing_tag < end else []
    if element == "act":
        return tags
    if element == "article" and number:
        return tags + [Part(start, end, number)]
    return tags + [Part(start, end)]

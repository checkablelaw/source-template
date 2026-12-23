"""Lends reader.py and witness.py to the compiled core. Standard library only.

The core runs `python3 python/python_reader.py edition`, `list` or `parts` with a file on standard input. This prints
what the functions return and checks nothing: every rule is in the core.
"""

import json
import sys

from reader import Unreadable, read, read_publisher_list

try:
    import witness
except ModuleNotFoundError as error:
    if error.name != "witness":
        raise
    witness = None


def answer(kind, data):
    if kind == "parts":
        parts = witness.parts(data) if witness else None
        return {"parts": None if parts is None else [part._asdict() for part in parts]}
    try:
        if kind == "list":
            return {"rows": [row._asdict() for row in read_publisher_list(data)]}
        reading = read(data)
    except Unreadable as error:
        return {"unreadable": {"reason": error.reason, "at": error.at}}
    return {**reading._asdict(), "units": [unit._asdict() for unit in reading.units]}


if __name__ == "__main__":
    sys.stdout.buffer.write(json.dumps(answer(sys.argv[1], sys.stdin.buffer.read())).encode("ascii"))

"""Checks the reader for Examplia's invented XML. Replace this file together with reader.py."""

import unittest

from reader import Unreadable, read

ACT = """<?xml version="1.0" encoding="UTF-8"?>
<act>
  <title>Café Act</title>
  <article number="1">
    <para number="1">Tea &amp; café.</para>
    <para number="2" repealed="yes">Gone.</para>
  </article>
  <article number="1a"><para number="1">Later.</para></article>
</act>
""".encode("utf-8")


class ReaderTest(unittest.TestCase):
    def assert_unreadable(self, reason, data):
        with self.assertRaises(Unreadable) as caught:
            read(data)
        self.assertEqual(caught.exception.reason, reason)

    def test_each_unit_covers_its_exact_bytes(self):
        found = [(u.article, u.paragraph, u.repealed, ACT[u.start : u.end].decode("utf-8")) for u in read(ACT)]
        first = '<para number="1">Tea &amp; café.</para>'
        second = '<para number="2" repealed="yes">Gone.</para>'
        later = '<para number="1">Later.</para>'
        self.assertEqual(
            found,
            [
                ("1", None, False, f'<article number="1">\n    {first}\n    {second}\n  </article>'),
                ("1", "1", False, first),
                ("1", "2", True, second),
                ("1a", None, False, f'<article number="1a">{later}</article>'),
                ("1a", "1", False, later),
            ],
        )

    def test_a_file_it_cannot_read_in_full_gives_no_units(self):
        self.assert_unreadable("malformed_xml", ACT[: ACT.index(b"</act>")])
        self.assert_unreadable("not_examplia_xml", b"%PDF-1.4")
        self.assert_unreadable("no_articles", b"<act><title>Empty</title></act>")
        self.assert_unreadable("unsupported_markup", b"<!DOCTYPE act><act/>")

    def test_a_structure_it_does_not_know_is_refused(self):
        for old, new in (
            (b"<title>", b"<title><b/>"),
            (b'<article number="1a">', b"<article>"),
            (b'<article number="1a">', b'<article number="1">'),
            (b"</article>\n</act>", b"</article><annex/>\n</act>"),
        ):
            with self.subTest(new):
                self.assertIn(old, ACT)
                self.assert_unreadable("unsupported_structure", ACT.replace(old, new))


if __name__ == "__main__":
    unittest.main()

"""Checks the reader for Examplia's invented XML. Replace this file together with reader.py."""

import unittest

import reader
from reader import Unreadable, read

ACT = """<?xml version="1.0" encoding="UTF-8"?>
<act id="W" edition="2024-01-01">
  <title>Café Act</title>
  <article number="1" status="valid">
    <para number="1">Tea &amp; café.</para>
    <para number="2" status="gone">Gone.</para>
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
        units = read(ACT).units
        found = [(u.article, u.paragraph, u.status, ACT[u.start : u.end].decode("utf-8")) for u in units]
        first = '<para number="1">Tea &amp; café.</para>'
        second = '<para number="2" status="gone">Gone.</para>'
        later = '<para number="1">Later.</para>'
        self.assertEqual(
            found,
            [
                ("1", None, "current", f'<article number="1" status="valid">\n    {first}\n    {second}\n  </article>'),
                ("1", "1", "current", first),
                ("1", "2", "repealed", second),
                ("1a", None, "unknown", f'<article number="1a">{later}</article>'),
                ("1a", "1", "unknown", later),
            ],
        )

    def test_a_mark_out_of_force_holds_inside_and_an_unknown_one_is_refused(self):
        def statuses(article, para):
            marked = ACT.replace(b'"1a"><para number="1"', b'"1a"%s><para number="1"%s' % (article, para))
            return [unit.status for unit in read(marked).units[-2:]]

        self.assertEqual(statuses(b' status="planned"', b""), ["not_yet_in_force"] * 2)
        self.assertEqual(statuses(b' status="planned"', b' status="gone"'), ["not_yet_in_force", "repealed"])
        self.assertEqual(statuses(b' status="gone"', b' status="valid"'), ["repealed"] * 2)
        self.assertEqual(statuses(b"", b' status="valid"'), ["unknown"] * 2)
        self.assert_unreadable("unsupported_status", ACT.replace(b'"gone"', b'"asleep"'))

    def test_a_file_it_cannot_read_in_full_gives_no_units(self):
        self.assert_unreadable("malformed_xml", ACT[: ACT.index(b"</act>")])
        self.assert_unreadable("malformed_xml", ACT.replace(b"UTF-8", b"UTG-8"))
        self.assert_unreadable("not_examplia_xml", b"%PDF-1.4")
        self.assert_unreadable("no_articles", b'<act id="W" edition="E"><title>Empty</title></act>')
        self.assert_unreadable("unsupported_markup", b"<!DOCTYPE act><act/>")

    def test_the_act_names_its_law_and_edition(self):
        self.assertEqual(read(ACT)[:2], ("W", "2024-01-01"))
        for attribute in (b' id="W"', b' edition="2024-01-01"'):
            with self.subTest(attribute):
                self.assert_unreadable("unnamed_edition", ACT.replace(attribute, b""))

    def test_a_self_closing_unit_never_takes_its_parents_closing_tag(self):
        for old, new in (
            (b"</act>", b'<article number="7"/></act>'),
            (b"  </article>\n  <article", b'<para number="3"/></article>\n  <article'),
        ):
            with self.subTest(new):
                self.assertEqual(ACT.count(old), 1)
                self.assert_unreadable("unsupported_structure", ACT.replace(old, new))

    def test_text_that_looks_like_a_self_closing_tag_is_text(self):
        para = b'<para number="1">Later/></para >'
        data = ACT.replace(b'<para number="1">Later.</para>', para)
        last = read(data).units[-1]
        self.assertEqual(data[last.start : last.end], para)

    def test_the_publishers_list_is_read_row_by_row(self):
        rows = reader.read_publisher_list(
            b'<editions work="W"><!-- edition label="c" sha512="CC" -->'
            b'<edition label="a" in-force="2023-01-01" until="2023-12-31"/>'
            b'<edition label="b" in-force="2024-01-01" file="b.xml" sha512="' + b"BC" * 64 + b'"/></editions>'
        )
        self.assertEqual(
            [tuple(row) for row in rows],
            [
                ("W", "a", {"from": "2023-01-01", "until": "2023-12-31"}, None, None, None),
                ("W", "b", {"from": "2024-01-01"}, "b.xml", "bc" * 64, None),
            ],
        )

    def test_the_lists_own_mark_says_whether_an_edition_was_withdrawn(self):
        def withdrawn(mark):
            row = b'<edition label="a" in-force="2023-01-01"%s/>' % mark
            return reader.read_publisher_list(b'<editions work="W">%s</editions>' % row)[0].withdrawn

        self.assertIs(withdrawn(b' withdrawn="yes"'), True)
        self.assertIs(withdrawn(b' withdrawn="no"'), False)
        self.assertIsNone(withdrawn(b""))
        for mark in (b' withdrawn=""', b' withdrawn="Yes"'):
            with self.assertRaises(Unreadable) as caught:
                withdrawn(mark)
            self.assertEqual(caught.exception.reason, "unsupported_status")

    def test_a_publishers_list_it_does_not_know_is_refused(self):
        for data in (
            b"",
            b"a list in plain text",
            b'<?xml version="1.0" encoding="TTF-8"?><editions work="W"/>',
            b'<editions work="W"><edition label="a" in-force="2023-01-01"/>',
            b'<editions><edition label="a" in-force="2023-01-01"/></editions>',
            b'<editions work="W"><edition in-force="2023-01-01"/></editions>',
            b'<editions work="W"><edition label="a"/></editions>',
            b'<editions work="W"><edition label="a" in-force="2023-01-01" file="a.xml" sha512=""/></editions>',
            b'<editions work="W"><edition label="a" in-force="2023-01-01" file="a.xml" sha512="abc"/></editions>',
            b'<editions work="W"><old><edition label="a" in-force="2023-01-01"/></old></editions>',
        ):
            with self.subTest(data), self.assertRaises(Unreadable):
                reader.read_publisher_list(data)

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

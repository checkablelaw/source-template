"""Checks the second reading of Examplia's invented XML. Replace this file together with witness.py."""

import unittest

from witness import parts

ACT = """<?xml version="1.0"?>
<!-- <article number="9"></article> -->
<act id="W" edition="E">
  <title>Café Act</title>
  <article number="1"><para number='1'>Tea.<!-- cold --></para></article>
  <article number="2">Later.</article>
  <annex number="I">Article seven. Lamps are blue.</annex>
</act>
""".encode("utf-8")


class WitnessTest(unittest.TestCase):
    def test_every_part_has_its_place_and_an_annex_counts_as_law(self):
        found = [(p.article, p.paragraph, ACT[p.start : p.end].decode()) for p in parts(ACT) if not p.no_law]
        self.assertEqual(
            sorted(found, key=str),
            [
                ("1", "1", "<para number='1'>Tea.<!-- cold --></para>"),
                ("1", None, "<article number=\"1\"><para number='1'>Tea.<!-- cold --></para></article>"),
                ("2", None, '<article number="2">Later.</article>'),
                (None, None, '<annex number="I">Article seven. Lamps are blue.</annex>'),
            ],
        )

    def test_only_markup_and_the_title_hold_no_law(self):
        found = [ACT[p.start : p.end].decode() for p in parts(ACT) if p.no_law]
        self.assertEqual(
            sorted(found),
            sorted(
                [
                    '<?xml version="1.0"?>',
                    '<!-- <article number="9"></article> -->',
                    '<act id="W" edition="E">',
                    "</act>",
                    "<title>Café Act</title>",
                    '<article number="1">',
                    "</article>",
                ]
            ),
        )

    def test_each_unit_has_the_status_the_file_marks(self):
        def statuses(article, para):
            marked = ACT.replace(b'<article number="1"><para', b'<article number="1"%s><para%s' % (article, para))
            return [part.status for part in parts(marked) if part.article == "1"]

        self.assertEqual(statuses(b"", b' status="valid"'), ["unknown"] * 2)
        self.assertEqual(statuses(b' status="valid"', b""), ["current"] * 2)
        self.assertEqual(statuses(b" status='planned'", b' status="valid"'), ["not_yet_in_force"] * 2)
        self.assertEqual(statuses(b' status="planned"', b' status="gone"'), ["repealed", "not_yet_in_force"])
        with self.assertRaises(ValueError):
            statuses(b' status=""', b"")

    def test_an_article_in_an_annex_is_found_too(self):
        data = ACT.replace(b"Article seven. Lamps are blue.", b'<article number="7">Lamps are blue.</article>')
        self.assertIn("7", [part.article for part in parts(data)])


if __name__ == "__main__":
    unittest.main()

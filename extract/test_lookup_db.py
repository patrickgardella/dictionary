import sqlite3
import unittest

from build_db import HEADWORD_SCHEMA, PRONUNCIATION_SCHEMA, fold_search_key
from lookup import lookup, render_match


class SQLiteLookupTests(unittest.TestCase):
    def setUp(self):
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        self.db.executescript(HEADWORD_SCHEMA + PRONUNCIATION_SCHEMA)

    def entry(self, entry_id, headword, markup):
        self.db.execute("INSERT INTO entries VALUES (?, ?, ?)", (entry_id, headword, markup))

    def row(self, row, spelling, entry_id):
        self.db.execute("INSERT INTO headwords VALUES (?, ?, ?, 0, ?, ?)",
                        (row, fold_search_key(spelling), spelling, entry_id, entry_id))

    def test_exact_spelling_first_and_wildcards_share_the_fold(self):
        self.entry(1, "cafe", "<e><hg><hw>cafe</hw></hg><s4>First.</s4></e>")
        self.entry(2, "café", "<e><hg><hw>café</hw></hg><s4>Second.</s4></e>")
        self.row(0, "cafe", 1)
        self.row(1, "café", 2)
        self.assertEqual([hit.row for hit in lookup(self.db, "Cafe")], [0, 1])
        self.assertEqual([hit.row for hit in lookup(self.db, "cafe\u0301")], [1, 0])
        self.assertEqual([hit.row for hit in lookup(self.db, "caf?")], [0, 1])
        self.assertEqual(list(lookup(self.db, "missing")), [])

    def test_variant_resolves_the_referenced_homograph(self):
        self.entry(1, "form", "<e><hg><hw>form</hw><ps>n.<hm>1</hm></ps></hg>"
                              "<s4 num=1>Other definition.</s4></e>")
        self.entry(2, "form", "<e><hg><hw>form</hw><ps>n.<hm>2</hm></ps></hg>"
                              "<etym>History.</etym><s4 num=1>A &oq.shape&cq..</s4>"
                              "<qp><q>Quotation.</q></qp></e>")
        self.entry(3, "forme", "<ve><hg><hw>forme</hw></hg>. "
                               "Variant of <xr><x>form</x> <ps>n.<hm>2</hm></ps></xr></ve>")
        self.row(0, "form", 1)
        self.row(1, "form", 2)
        self.row(2, "forme", 3)
        self.db.execute("INSERT INTO pronunciations VALUES (3, 0, 'fOm', 'fɔm', 'fɔm', 'fɔm', NULL)")
        match, = lookup(self.db, "forme")
        output = "\n".join(render_match(self.db, match, 1))
        self.assertIn("IPA /fɔm/", output)
        self.assertIn("See form, n. 2", output)
        self.assertIn("1. A ‘shape’", output)
        self.assertNotIn("Other definition", output)
        self.assertNotIn("Quotation", output)
        self.assertNotIn("History", output)

    def test_cross_reference_cycle_stops(self):
        self.entry(1, "one", "<ve><hg><hw>one</hw></hg>See <xr><x>two</x></xr></ve>")
        self.entry(2, "two", "<ve><hg><hw>two</hw></hg>See <xr><x>one</x></xr></ve>")
        self.row(0, "one", 1)
        self.row(1, "two", 2)
        match, = lookup(self.db, "one")
        self.assertEqual(list(render_match(self.db, match, 1)),
                         ["1. one", "   See two", "   See two", "   See one"])

    def test_definition_hides_stress_marks_and_orphan_periods(self):
        self.entry(1, "'invent", "<e st=obs><hg><hw>&sm.invent</hw></hg>. "
                   "<etym>History.</etym><s4>Make something new.</s4>."
                   "<s4>Hence <sub><bl>&sm.inventer</bl>, one who does so.</sub> "
                   "<sub><bl>&smm.invent&sm.able</bl>, when it's possible.</sub></s4></e>")
        self.row(0, "'invent", 1)
        self.db.execute("INSERT INTO pronunciations VALUES (1, 0, 'Invent', 'ˈinvɛnt', "
                        "'ˈinvɛnt', 'ˈinvɛnt', NULL)")
        match, = lookup(self.db, "invent")
        self.assertEqual(list(render_match(self.db, match, 1)), [
            "1. invent",
            "   IPA /ˈinvɛnt/",
            "   Make something new.",
            "   Hence inventer, one who does so. inventable, when it's possible.",
        ])

    def test_literal_apostrophe_in_a_headword_is_preserved(self):
        self.entry(1, "'tis", "<e><hg><hw>'tis</hw></hg>. <s4>It is.</s4></e>")
        self.row(0, "'tis", 1)
        match, = lookup(self.db, "'tis")
        self.assertEqual(list(render_match(self.db, match, 1)), ["1. 'tis", "   It is."])


if __name__ == "__main__":
    unittest.main()

import sqlite3
import unittest

from build_db import (
    HEADWORD_SCHEMA, LOCATOR_SCHEMA, PRONUNCIATION_SCHEMA, WORD_LIST_LABEL_SCHEMA, fold_search_key,
)
from lookup import DisplaySections, lookup, passage_at, render_match, word_list_label


class SQLiteLookupTests(unittest.TestCase):
    def setUp(self):
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        self.db.executescript(HEADWORD_SCHEMA + PRONUNCIATION_SCHEMA + LOCATOR_SCHEMA)

    def entry(self, entry_id, headword, markup):
        self.db.execute("INSERT INTO entries VALUES (?, ?, ?)", (entry_id, headword, markup))

    def row(self, row, spelling, entry_id, *, is_variant=False):
        self.db.execute("INSERT INTO headwords VALUES (?, ?, ?, ?, ?, ?)", (
            row, fold_search_key(spelling), spelling, is_variant, entry_id, entry_id + is_variant
        ))

    def test_exact_spelling_first_and_wildcards_share_the_fold(self):
        self.entry(1, "cafe", "<e><hg><hw>cafe</hw></hg><s4>First.</s4></e>")
        self.entry(2, "café", "<e><hg><hw>café</hw></hg><s4>Second.</s4></e>")
        self.row(0, "cafe", 1)
        self.row(1, "café", 2)
        self.assertEqual([hit.row for hit in lookup(self.db, "Cafe")], [0, 1])
        self.assertEqual([hit.row for hit in lookup(self.db, "cafe\u0301")], [1, 0])
        self.assertEqual([hit.row for hit in lookup(self.db, "cafe\u0301", word_list_order=True)], [0, 1])
        self.assertEqual([hit.row for hit in lookup(self.db, "caf?")], [0, 1])
        self.assertEqual(list(lookup(self.db, "missing")), [])

    def test_main_rows_precede_interior_rows_for_exact_and_wildcard_queries(self):
        self.entry(10, "first", "<e><hg><hw>first</hw></hg></e>")
        self.entry(20, "second", "<e><hg><hw>second</hw></hg></e>")
        self.entry(30, "sample", "<e><hg><hw>sample</hw></hg></e>")
        self.entry(40, "sample", "<e><hg><hw>sample</hw></hg></e>")
        self.row(0, "sample", 10, is_variant=True)
        self.row(1, "sample", 20, is_variant=True)
        self.row(2, "sample", 30)
        self.row(3, "sample", 40)
        for query in ("sample", "sam?le"):
            with self.subTest(query=query):
                self.assertEqual([hit.row for hit in lookup(self.db, query)], [2, 3, 0, 1])
                self.assertEqual([hit.row for hit in lookup(self.db, query, word_list_order=True)], [0, 1, 2, 3])

    def test_shared_entry_keeps_each_word_list_label(self):
        self.db.execute(WORD_LIST_LABEL_SCHEMA)
        self.entry(1, "and", "<e><hg><hw>and</hw></hg><s4>A shared definition.</s4></e>")
        self.row(0, "and", 1)
        self.row(1, "and", 1)
        self.db.executemany("INSERT INTO word_list_labels VALUES (?, ?)", [(0, b"Da"), (1, b"Fb")])
        rendered = {}
        first, second = lookup(self.db, "and")
        self.assertEqual(list(render_match(self.db, first, 1, rendered)), [
            "1. and prep", "   A shared definition.",
        ])
        self.assertEqual(list(render_match(self.db, second, 2, rendered)), [
            "2. and conj 1", "   Same entry as result 1.",
        ])

    def test_word_list_label_keeps_legacy_marker_and_two_digit_homograph(self):
        self.assertEqual(word_list_label("sample", b"Xk"), "»sample n 10")
        self.assertEqual(word_list_label("sample", b"0a"), "sample")

    def test_headword_pronunciations_follow_source_sections_and_usage_labels(self):
        markup = ("<e><hg><hw>and</hw><pr><ph>&nd</ph>, <la>famil.</la> "
                  "<ph>@n</ph>, <ph>(@)n</ph></pr><pr><ph>@nd</ph></pr></hg>"
                  "<etym><pr><ph>(@)nd</ph></pr></etym><s4>A conjunction.</s4></e>")
        self.entry(1, "and", markup)
        self.row(0, "and", 1)
        forms = [("&nd", "ænd"), ("@n", "ən"), ("(@)n", "(ə)n"), ("@nd", "ənd"), ("(@)nd", "(ə)nd")]
        self.db.executemany("INSERT INTO pronunciations VALUES (1, ?, ?, ?, ?, ?, NULL)", (
            (seq, code, ipa, ipa, ipa) for seq, (code, ipa) in enumerate(forms)
        ))
        match, = lookup(self.db, "and")
        self.assertEqual(list(render_match(self.db, match, 1)), [
            "1. and", "   IPA /ænd/", "   IPA /ən/ (famil.)", "   IPA /(ə)n/ (famil.)",
            "   IPA /ənd/", "   A conjunction.",
        ])

    def test_optional_sections_follow_source_order_and_can_be_enabled_independently(self):
        self.entry(1, "example", "<e><hg><hw>example</hw></hg>"
                   "<vfl>Forms: <vd>1-3</vd> <vf>earlier</vf></vfl>"
                   "<etym>From <cf>&ohook.</cf> and <cf>&abreve.</cf> <pr><ph>@</ph></pr>.</etym>"
                   "<s4 num=1>First sense.</s4>"
                   "<qp><q><qd>1400</qd><a>Writer</a><qt>First quotation.</qt></q>"
                   "<q><qd>1500</qd><qt>Second quotation.</qt></q></qp>"
                   "<s4 num=2>Second sense.</s4><q><qt>Standalone quotation.</qt></q></e>")
        self.row(0, "example", 1)
        match, = lookup(self.db, "example")
        heading = "1. example"
        forms = "   Forms: 1-3 earlier"
        etymology = "   Etymology: From ǫ and ă /ə/."
        first, second = "   1. First sense.", "   2. Second sense."
        quotes = ["     Quotation: 1400 Writer First quotation.",
                  "     Quotation: 1500 Second quotation."]
        standalone = "     Quotation: Standalone quotation."
        for sections, expected in [
            (DisplaySections(), [first, second]),
            (DisplaySections(forms=True), [forms, first, second]),
            (DisplaySections(etymology=True), [etymology, first, second]),
            (DisplaySections(quotations=True), [first, *quotes, second, standalone]),
            (DisplaySections(True, True, True), [forms, etymology, first, *quotes, second, standalone]),
        ]:
            with self.subTest(sections=sections):
                self.assertEqual(list(render_match(self.db, match, 1, sections=sections)),
                                 [heading, *expected])

    def test_interior_row_uses_its_subentry_and_its_own_pronunciation(self):
        markup = ("<e><hg><hw>parent</hw></hg><s4>Parent definition.</s4>"
                  "<sub><bl>other</bl><pr><ph>VD@</ph></pr> Earlier form.</sub>"
                  "<sub><bl>companion</bl>, <bl>target</bl><pr><la>dial.</la> <ph>tA:R</ph></pr>"
                  " Shared definition.<qp><q>Target quotation.</q></qp></sub>"
                  "<sub><bl>next</bl> Next definition.<qp><q>Next quotation.</q></qp></sub></e>")
        self.entry(10, "parent", markup)
        self.row(0, "target", 10, is_variant=True)
        self.db.execute("INSERT INTO pronunciations VALUES (10, 0, 'pE', 'pɛ', 'pɛ', 'pɛ', NULL)")
        label_offset = markup.index("<bl>target")
        self.db.execute("INSERT INTO entry_locators VALUES (10, 11, ?, ?)",
                        (label_offset - 2, label_offset + 2))
        match, = lookup(self.db, "target")
        expected = [
            "1. target (in parent)",
            "   IPA /tɑː(r)/ (dial.)",
            "   companion, target Shared definition.",
        ]
        self.assertEqual(list(render_match(self.db, match, 1)), expected)
        self.assertEqual(list(render_match(self.db, match, 1, sections=DisplaySections(quotations=True))),
                         [*expected, "     Quotation: Target quotation."])

    def test_interior_row_without_an_anchor_does_not_expand_the_parent(self):
        markup = "<e><hg><hw>parent</hw></hg><s4>Parent definition.</s4></e>"
        self.entry(10, "parent", markup)
        self.row(0, "target", 10, is_variant=True)
        self.db.execute("INSERT INTO entry_locators VALUES (10, 11, 5, 13)")
        match, = lookup(self.db, "target")
        self.assertEqual(list(render_match(self.db, match, 1)), [
            "1. target (in parent)", "   Passage unavailable at CD locator 0x0000000b."
        ])

    def test_unwrapped_label_stops_before_the_next_label(self):
        markup = "<e><s4><bl>first</bl> First gloss. <bl>second</bl> Second gloss.</s4></e>"
        start = markup.index("<bl>first")
        passage = passage_at(markup, start, start + 4)
        self.assertEqual(passage.markup, "<bl>first</bl> First gloss. ")

    def test_variant_resolves_the_referenced_homograph(self):
        self.entry(1, "form", "<e><hg><hw>form</hw><ps>n.<hm>1</hm></ps></hg>"
                              "<s4 num=1>Other definition.</s4></e>")
        self.entry(2, "form", "<e><hg><hw>form</hw><ps>n.<hm>2</hm></ps></hg>"
                              "<etym>History.</etym><s4 num=1>A &oq.shape&cq..</s4>"
                              "<qp><q>Quotation.</q></qp></e>")
        self.entry(3, "forme", "<ve><hg><hw>forme</hw><pr><ph>fOm</ph></pr></hg>. "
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
        detailed = list(render_match(self.db, match, 1, sections=DisplaySections(etymology=True)))
        self.assertIn("   Etymology: History.", detailed)

    def test_cross_reference_cycle_stops(self):
        self.entry(1, "one", "<ve><hg><hw>one</hw></hg>See <xr><x>two</x></xr></ve>")
        self.entry(2, "two", "<ve><hg><hw>two</hw></hg>See <xr><x>one</x></xr></ve>")
        self.row(0, "one", 1)
        self.row(1, "two", 2)
        match, = lookup(self.db, "one")
        self.assertEqual(list(render_match(self.db, match, 1)),
                         ["1. one", "   See two", "   See two", "   See one"])

    def test_definition_hides_stress_marks_and_orphan_periods(self):
        self.entry(1, "'invent", "<e st=obs><hg><hw>&sm.invent</hw><pr><ph>Invent</ph></pr></hg>. "
                   "<etym>History.</etym><s4>Make something new.</s4>."
                   "<s4>Hence <sub><bl>&sm.inventer</bl>, one who does so.</sub> "
                   "<sub><bl>&smm.invent&sm.able</bl>, when it's possible.</sub></s4></e>")
        self.row(0, "'invent", 1)
        self.db.execute("INSERT INTO pronunciations VALUES (1, 0, 'Invent', 'ˈinvɛnt', "
                        "'ˈinvɛnt', 'ˈinvɛnt', NULL)")
        match, = lookup(self.db, "invent")
        self.assertEqual(list(render_match(self.db, match, 1)), [
            "1. † invent",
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

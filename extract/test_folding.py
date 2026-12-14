import sqlite3
import unittest

from build_db import WordListCollation, WordListRow, fold_search_key, inventory_display


class SearchKeyTests(unittest.TestCase):
    def test_digit_and_letter_weights_are_distinct(self):
        self.assertEqual(fold_search_key("0123456789"), "`abcdefghi")
        self.assertEqual(fold_search_key("abcdefghi"), "ABCDEFGHI")
        self.assertNotEqual(fold_search_key("a1"), fold_search_key("aa"))

    def test_case_accents_ligatures_and_separators(self):
        for spelling in ("Café", "CAFE", "cafe\u0301"):
            with self.subTest(spelling=spelling):
                self.assertEqual(fold_search_key(spelling), "CAFE")
        self.assertEqual(fold_search_key("Æ-Œ Ð Þ Ø"), "AEOETHTHO")
        self.assertEqual(fold_search_key("a‑b’s"), "ABS")

    def test_glob_contains_only_folded_weights_and_wildcards(self):
        self.assertEqual(fold_search_key("[a]?*"), "A")
        pattern = fold_search_key("[a]?*", wildcards=True)
        self.assertEqual(pattern, "A?*")
        with sqlite3.connect(":memory:") as db:
            self.assertEqual(db.execute("SELECT ? GLOB ?", ("Aa", pattern)).fetchone(), (1,))
            self.assertEqual(db.execute("SELECT ? GLOB ?", ("A", pattern)).fetchone(), (0,))

    def test_unmapped_character_is_reported(self):
        with self.assertRaisesRegex(ValueError, "U\\+1F600"):
            fold_search_key("\U0001f600")

    def test_recovered_legacy_entities(self):
        markup = b"&asg.&ygh.&th.&recipe.&sur.&trli.&amac.c&cdil.i&dotbl."
        display, reason = inventory_display(markup)
        self.assertIsNone(reason)
        self.assertEqual(display, "ᵹȝÞ℞ʳ‖āc\u0327i\u0323")
        self.assertEqual(fold_search_key(display), "GYTHRRACI")

    def test_breve_is_preserved_for_display_and_removed_for_search(self):
        display, reason = inventory_display(b"g&breve.")
        self.assertIsNone(reason)
        self.assertEqual(display, "g\u0306")
        self.assertEqual(fold_search_key(display), fold_search_key("ğ"))
        self.assertEqual(fold_search_key(display), "G")

    def test_unmatched_opening_parenthesis_starts_a_secondary_suffix(self):
        self.assertEqual(fold_search_key("a(b)c (note(extra"), "ABC")
        self.assertEqual(fold_search_key("a(b)c"), "ABC")
        self.assertEqual(fold_search_key("a (b) c (d"), "ABC")
        self.assertEqual(fold_search_key("a* (note?", wildcards=True), "A*")


class WordListSpellingTests(unittest.TestCase):
    collation = WordListCollation(
        ((b"&ae.", 2), (b"1", 1), (b"(", 0), (b"<", 0), (b"note", 0)),
        suffix_index=2,
        final_suffix_index=3,
    )

    def spelling(self, primary, secondary):
        row = WordListRow(0, primary, secondary, 0, 0, False)
        return self.collation.spelling(row)

    def test_restores_letters_entities_and_digits_without_qualifier(self):
        self.assertEqual(self.spelling(b"ZAEa", b"1a\x020001"), b"Z&ae.1")
        self.assertEqual(self.spelling(b"AB", b"0a\x03"), b"ab")

    def test_suffix_entity_replaces_following_secondary_weights(self):
        self.assertEqual(self.spelling(b"A", b"0a\x020204"), b"A(note")
        self.assertEqual(self.spelling(b"A", b"0a\x020304"), b"A<note")

    def test_invalid_secondary_weight_is_reported(self):
        with self.assertRaisesRegex(ValueError, "base-36"):
            self.spelling(b"A", b"0a?")
        with self.assertRaisesRegex(ValueError, "missing collation entry"):
            self.spelling(b"A", b"0azz")


if __name__ == "__main__":
    unittest.main()

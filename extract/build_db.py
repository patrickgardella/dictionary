#!/usr/bin/env python3
"""Audit OED dumps and load the SQLite headword tables."""

import argparse
import csv
import hashlib
import json
import os
import re
import sqlite3
from collections import Counter
from contextlib import closing, contextmanager
from datetime import date
from itertools import zip_longest
from pathlib import Path
from string import digits, punctuation
from struct import Struct
from tempfile import TemporaryDirectory
from typing import NamedTuple
from unicodedata import category, normalize

from pronunciations import pronunciation_records

ENTRY_HEADER = Struct(">II")
COLLATION_HEADER = Struct(">4H")
WORD_LIST_COLLATION_OFFSET = 0x145FE800
ROW_FIELDS = (
    "row", "primary_key_hex", "primary_key_string", "secondary_hex",
    "locator_word1", "locator_word2", "entry_start", "is_interior",
)
HEADWORD = re.compile(rb"<hw(?:\s[^>]*)?>(.*?)</hw>", re.DOTALL)
BOLD = re.compile(rb"<bl(?:\s[^>]*)?>(.*?)</bl>", re.DOTALL)
ENTITY = re.compile(rb"&([^&<>.\s]+)\.")
TAG = re.compile(rb"<[^>]+>")
HOMOGRAPH = re.compile(rb"<hm>.*?</hm>", re.DOTALL)
CONTEXT_STYLE = re.compile(rb"</?(?:gr|r|i|sc)(?: [^>]*)?>")
BUILD_DIR = Path(__file__).resolve().parent.parent / "build"
HEADWORD_SCHEMA = """
CREATE TABLE entries (
    entry_id INTEGER PRIMARY KEY,
    headword TEXT NOT NULL,
    markup TEXT NOT NULL
);
CREATE TABLE headwords (
    row INTEGER PRIMARY KEY,
    key TEXT NOT NULL COLLATE BINARY,
    display TEXT NOT NULL,
    is_variant INTEGER NOT NULL CHECK (is_variant IN (0, 1)),
    entry_id INTEGER NOT NULL REFERENCES entries(entry_id),
    locator INTEGER NOT NULL
);
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
"""
PRONUNCIATION_SCHEMA = """
CREATE TABLE pronunciations (
    entry_id INTEGER NOT NULL REFERENCES entries(entry_id),
    seq INTEGER NOT NULL,
    code TEXT NOT NULL,
    ipa TEXT NOT NULL,
    ipa_rhotic TEXT NOT NULL,
    ipa_nonrhotic TEXT NOT NULL,
    context TEXT,
    PRIMARY KEY (entry_id, seq)
);
"""
LOCATOR_SCHEMA = """
CREATE TABLE entry_locators (
    entry_id INTEGER NOT NULL REFERENCES entries(entry_id),
    locator INTEGER NOT NULL CHECK (locator > entry_id),
    byte_start INTEGER NOT NULL CHECK (byte_start >= 0),
    byte_end INTEGER NOT NULL CHECK (byte_end >= byte_start),
    PRIMARY KEY (entry_id, locator)
) WITHOUT ROWID;
"""
LOCATOR_FIELDS = ("entry_start", "locator", "byte_start", "byte_end")
WORD_LIST_LABEL_SCHEMA = """
CREATE TABLE word_list_labels (
    row INTEGER PRIMARY KEY REFERENCES headwords(row),
    qualifier BLOB NOT NULL CHECK (length(qualifier) = 2)
);
"""

# Word List primary weights at OED2.DAT@0x145fe800. Lowercase
# ASCII a–i are digit weights, independent of uppercase letter weights.
DIGIT_WEIGHTS = dict(zip(digits, "`abcdefghi"))
SPECIAL_WEIGHTS = {
    "æ": "AE", "œ": "OE", "ð": "TH", "þ": "TH", "ø": "O",
    "ᵹ": "G", "ȝ": "Y", "ʳ": "R", "℞": "R",
    "α": "A", "β": "B", "π": "P", "ψ": "Y", "ζ": "Z",
    "£": "P", "®": "R", "©": "C", "°": "", "†": "", "´": "", "‖": "",
}
SEPARATORS = frozenset(punctuation + "‐‑–—‘’“”…")

# Direct text and letter equivalents from entity_tables.inc (1000:71e0)
# and the named Greek glyphs in entity_greek.c (1000:43ac).
HEADWORD_ENTITIES = {
    "Aang": "Å", "Ae": "Æ", "Eacu": "É", "Oe": "Œ", "Pi": "Π",
    "Uacu": "Ú", "Uuml": "Ü",
    "aacu": "á", "aang": "å", "acirc": "â", "ae": "æ", "agrave": "à",
    "alpha": "α", "amp": "&", "atilde": "ã", "auml": "ä", "beta": "β",
    "cced": "ç", "cprt": "©", "dag": "†", "dd": "..", "ddd": "…", "deg": "°",
    "eacu": "é", "ecirc": "ê", "edh": "ð", "egrave": "è", "em": "–",
    "emem": "—", "euml": "ë",
    "iacu": "í", "icirc": "î", "iuml": "ï", "ntilde": "ñ",
    "oacu": "ó", "obar": "ø", "ocirc": "ô", "oe": "œ", "oq": "‘", "ouml": "ö",
    "pi": "π", "psi": "ψ", "pstlg": "£", "reg": "®", "sm": "'", "smm": "\"",
    "ts": " ", "uacu": "ú", "ucirc": "û", "ugrave": "ù", "uuml": "ü", "zeta": "ζ",
    # Legacy glyph overstrikes at 1008:3be6, in the Plantin OUP fonts.
    "acu": "\u0301", "amac": "ā", "breve": "\u0306", "cacu": "ć", "cdil": "\u0327",
    "chacek": "č", "dotab": "\u0307", "dotbl": "\u0323", "ehacek": "ě",
    "hacek": "\u030c", "imac": "ī", "omac": "ō", "shacek": "š", "umac": "ū",
    # Plantin and Pi6OUP glyphs selected at 1000:71e0 and 1000:38fc.
    "asg": "ᵹ", "dubh": "~", "en": "-", "p": "´", "recipe": "℞",
    "sur": "ʳ", "th": "Þ", "trli": "‖", "ygh": "ȝ",
}


def fold_search_key(text: str, *, wildcards: bool = False) -> str:
    """Fold Unicode input to the raw Word List key, or to a SQLite GLOB pattern."""
    # 1020:4688 assigns the first unmatched opener and its suffix secondary weights.
    suffix_start = text.find("(", text.rfind(")") + 1)
    if suffix_start != -1:
        text = text[:suffix_start]
    weights = []
    for char in normalize("NFD", text).lower():
        if wildcards and char in "*?":
            weights.append(char)
        elif "a" <= char <= "z":
            weights.append(char.upper())
        elif char in DIGIT_WEIGHTS:
            weights.append(DIGIT_WEIGHTS[char])
        elif char in SPECIAL_WEIGHTS:
            weights.append(SPECIAL_WEIGHTS[char])
        elif char in SEPARATORS or char.isspace() or category(char).startswith("M"):
            continue
        else:
            raise ValueError(f"Unsupported search character U+{ord(char):04X}")
    return "".join(weights)


class WordListRow(NamedTuple):
    row: int
    primary_key: bytes
    secondary_key: bytes
    entry_id: int
    locator: int
    is_interior: bool


def read_rows(path):
    """Read the Word List in row order, retaining the original key bytes."""
    with path.open(encoding="ascii", newline="") as stream:
        reader = csv.DictReader(stream)
        if tuple(reader.fieldnames or ()) != ROW_FIELDS:
            raise ValueError(f"{path}: unexpected row dump header")
        for expected, row in enumerate(reader):
            if None in row or None in row.values():
                raise ValueError(f"{path}: malformed CSV record at row {expected}")
            if int(row["row"]) != expected:
                raise ValueError(f"{path}: expected Word List row {expected}")
            key = bytes.fromhex(row["primary_key_hex"])
            secondary = bytes.fromhex(row["secondary_hex"])
            start = int(row["entry_start"])
            locator = int(row["locator_word2"], 16)
            interior = {"0": False, "1": True}.get(row["is_interior"])
            if not key.isascii() or not 0 <= start <= locator <= 0xFFFFFFFF:
                raise ValueError(f"{path}: invalid key or locator at row {expected}")
            if interior is None or interior != (locator != start):
                raise ValueError(f"{path}: inconsistent locator at row {expected}")
            yield WordListRow(expected, key, secondary, start, locator, interior)


class WordListCollation(NamedTuple):
    spellings: tuple[tuple[bytes, int], ...]
    suffix_index: int
    final_suffix_index: int

    @classmethod
    def read(cls, disc_path):
        """Read the Word List descriptor used by 1020:4260 in mode 0x100."""
        with disc_path.open("rb") as stream:
            stream.seek(WORD_LIST_COLLATION_OFFSET)
            header = stream.read(COLLATION_HEADER.size)
            if len(header) != COLLATION_HEADER.size:
                raise ValueError("Truncated Word List collation header")
            _, entity_count, last_offset, string_size = COLLATION_HEADER.unpack(header)
            if last_offset < 5 or last_offset % 3 != 0:
                raise ValueError("Invalid Word List collation offset count")
            offset_table = Struct(f">{last_offset + 1}H")
            index_table = Struct(f">{256 + entity_count}h")
            offsets = stream.read(offset_table.size)
            indices = stream.read(index_table.size)
            strings = stream.read(string_size)
            if (len(offsets), len(indices), len(strings)) != (
                offset_table.size, index_table.size, string_size
            ):
                raise ValueError("Truncated Word List collation tables")
        offsets = offset_table.unpack(offsets)
        indices = index_table.unpack(indices)
        if offsets[-1] > len(strings) or any(a > b for a, b in zip(offsets, offsets[1:])):
            raise ValueError("Invalid Word List collation string offsets")
        spellings = tuple(
            (strings[start:end], weights_end - end)
            for start, end, weights_end in zip(offsets[0::3], offsets[1::3], offsets[2::3])
        )
        return cls(spellings, indices[0x78 // 2], indices[0x50 // 2])

    def spelling(self, row):
        """Restore the legacy spelling using inverse collation at 1020:4c40."""
        primary = row.primary_key
        secondary = row.secondary_key
        if len(secondary) < 2 or b"\0" in secondary:
            raise ValueError("Invalid Word List qualifier or secondary weights")
        secondary = secondary[2:]  # Homograph and grammar qualifier.
        if not secondary:
            return primary

        spelling = bytearray()
        cursor = offset = 0
        suffix = False
        while offset < len(secondary):
            weight = secondary[offset]
            if not suffix and weight in (2, 3):
                if cursor < len(primary):
                    value = primary[cursor]
                    spelling.append(value + 32 if weight == 3 else value)
                    cursor += 1
                offset += 1
                continue
            pair = secondary[offset:offset + 2]
            if len(pair) != 2 or any(not (48 <= byte <= 57 or 97 <= byte <= 122)
                                     for byte in pair):
                raise ValueError("Invalid base-36 secondary weight")
            index = int(pair, 36)
            if index >= len(self.spellings):
                raise ValueError(f"Secondary weight refers to missing collation entry {index}")
            name, consumed = self.spellings[index]
            spelling.extend(name)
            if not suffix:
                cursor = min(cursor + consumed, len(primary))
                suffix = (index == self.suffix_index
                          or index == self.final_suffix_index and cursor == len(primary))
            offset += 2
        if not suffix:
            spelling.extend(value + 32 for value in primary[cursor:])
        return bytes(spelling)


def read_entries(path):
    """Yield entry IDs and raw markup from the length-prefixed entry dump."""
    with path.open("rb") as stream:
        size_on_disk = path.stat().st_size
        while header := stream.read(ENTRY_HEADER.size):
            if len(header) != ENTRY_HEADER.size:
                raise ValueError(f"{path}: truncated entry header")
            entry_id, size = ENTRY_HEADER.unpack(header)
            if not size:
                raise ValueError(f"{path}: empty entry 0x{entry_id:08x}")
            if size > size_on_disk - stream.tell():
                raise ValueError(f"{path}: truncated payload for entry 0x{entry_id:08x}")
            payload = stream.read(size)
            if len(payload) != size:
                raise ValueError(f"{path}: truncated payload for entry 0x{entry_id:08x}")
            yield entry_id, payload


def inventory(rows_path, entries_path):
    referenced_entries = set()
    entries_with_interior = set()
    primary_key_bytes = Counter()
    original_keys = set()
    main_rows = {}
    row_count = interior_count = 0
    for row in read_rows(rows_path):
        referenced_entries.add(row.entry_id)
        row_count += 1
        primary_key_bytes.update(row.primary_key)
        original_keys.add(row.primary_key)
        if row.is_interior:
            entries_with_interior.add(row.entry_id)
            interior_count += 1
        else:
            main_rows.setdefault(row.entry_id, []).append(row)

    seen_entries = set()
    headword_entities = Counter()
    bold_entities = Counter()
    missing_headword = []
    fold_results = Counter()
    mismatch_rows = []
    for entry_id, markup in read_entries(entries_path):
        if entry_id in seen_entries:
            raise ValueError(f"{entries_path}: duplicate entry 0x{entry_id:08x}")
        if entry_id not in referenced_entries:
            raise ValueError(f"{entries_path}: unreferenced entry 0x{entry_id:08x}")
        seen_entries.add(entry_id)
        headword = HEADWORD.search(markup)
        if headword:
            headword_entities.update(ENTITY.findall(headword[1]))
            display, reason = inventory_display(headword[1])
            rows = main_rows.get(entry_id, ())
            if reason:
                fold_results[reason] += len(rows)
            else:
                try:
                    folded = fold_search_key(display).encode("ascii")
                except ValueError:
                    fold_results["unsupported_character"] += len(rows)
                else:
                    for row in rows:
                        if folded == row.primary_key:
                            fold_results["match"] += 1
                        else:
                            fold_results["mismatch"] += 1
                            if len(mismatch_rows) < 10:
                                mismatch_rows.append(row.row)
        else:
            missing_headword.append(entry_id)
            fold_results["missing_hw"] += len(main_rows.get(entry_id, ()))
        if entry_id in entries_with_interior:
            for span in BOLD.finditer(markup):
                bold_entities.update(ENTITY.findall(span[1]))

    missing_entries = referenced_entries - seen_entries
    if missing_entries:
        first = min(missing_entries)
        raise ValueError(f"{entries_path}: missing {len(missing_entries)} referenced "
                         f"entries, beginning with 0x{first:08x}")

    def counts(counter):
        return {name.decode("ascii", errors="backslashreplace"): count
                for name, count in sorted(counter.items())}

    all_entities = counts(headword_entities + bold_entities)
    lowercased_keys = Counter(key.lower() for key in original_keys)
    return {
        "rows": row_count,
        "entries": len(seen_entries),
        "interior_rows": interior_count,
        "entries_with_interior_rows": len(entries_with_interior),
        "entries_without_hw": len(missing_headword),
        "example_entry_ids_without_hw": missing_headword[:10],
        "primary_key_byte_counts": {
            f"{byte:02x}": count for byte, count in sorted(primary_key_bytes.items())
        },
        "distinct_primary_keys": len(original_keys),
        "distinct_lowercased_primary_keys": len(lowercased_keys),
        "lowercasing_collision_groups": sum(count > 1 for count in lowercased_keys.values()),
        "main_row_folding": dict(sorted(fold_results.items())),
        "example_main_rows_with_fold_mismatch": mismatch_rows,
        "first_hw_entities": counts(headword_entities),
        "bold_entities_in_entries_with_interior_rows": counts(bold_entities),
        "mapped_entities": {
            name: HEADWORD_ENTITIES[name] for name in all_entities if name in HEADWORD_ENTITIES
        },
        "unmapped_entity_counts": {
            name: count for name, count in all_entities.items() if name not in HEADWORD_ENTITIES
        },
    }


def inventory_display(markup):
    """Convert a simple first headword for the folding audit."""
    if TAG.search(markup):
        return None, "inline_markup"
    try:
        display = ENTITY.sub(
            lambda match: HEADWORD_ENTITIES[match[1].decode("ascii")].encode("utf-8"),
            markup,
        )
    except KeyError:
        return None, "unmapped_entity"
    return display.decode("utf-8"), None


def compare_row_spellings(rows_path, disc_path):
    collation = WordListCollation.read(disc_path)
    outcomes = {"main": Counter(), "interior": Counter()}
    mismatch_rows = {"main": [], "interior": []}
    unmapped_entities = Counter()
    for row in read_rows(rows_path):
        group = "interior" if row.is_interior else "main"
        try:
            spelling = collation.spelling(row)
        except ValueError as error:
            raise ValueError(f"Word List row {row.row}: {error}") from error
        if not spelling:
            outcomes[group]["empty_spelling"] += 1
            continue
        for entity in ENTITY.findall(spelling):
            name = entity.decode("ascii", errors="backslashreplace")
            if name not in HEADWORD_ENTITIES:
                unmapped_entities[name] += 1
        display, reason = inventory_display(spelling)
        if reason:
            outcomes[group][reason] += 1
            continue
        try:
            folded = fold_search_key(display).encode("ascii")
        except ValueError:
            outcomes[group]["unsupported_character"] += 1
            continue
        if folded == row.primary_key:
            outcomes[group]["match"] += 1
        else:
            outcomes[group]["mismatch"] += 1
            if len(mismatch_rows[group]) < 10:
                mismatch_rows[group].append(row.row)
    return {
        "outcomes": {group: dict(sorted(counts.items())) for group, counts in outcomes.items()},
        "example_mismatch_rows": mismatch_rows,
        "unmapped_entity_counts": dict(sorted(unmapped_entities.items())),
    }


def entry_records(entries_path):
    for entry_id, markup in read_entries(entries_path):
        headword = HEADWORD.search(markup)
        if headword is None:
            raise ValueError(f"Entry 0x{entry_id:08x}: no headword element")
        visible = HOMOGRAPH.sub(b"", headword[1]).replace(b"<sc>", b"").replace(b"</sc>", b"")
        display, reason = inventory_display(visible)
        if reason or not display:
            raise ValueError(f"Entry 0x{entry_id:08x}: {reason or 'empty headword'}")
        yield entry_id, normalize("NFC", display), markup.decode("ascii")


def headword_records(rows_path, collation):
    for row in read_rows(rows_path):
        display, reason = inventory_display(collation.spelling(row))
        if reason or not display:
            raise ValueError(f"Word List row {row.row}: {reason or 'empty spelling'}")
        display = normalize("NFC", display)
        key = row.primary_key.decode("ascii")
        if fold_search_key(display) != key:
            raise ValueError(f"Word List row {row.row}: spelling does not fold to its stored key")
        yield row.row, key, display, row.is_interior, row.entry_id, row.locator


@contextmanager
def database_output(output):
    output = output.resolve()
    if not output.is_relative_to(BUILD_DIR.resolve()):
        raise ValueError(f"Write derived dictionary databases under {BUILD_DIR}")
    if output.exists():
        raise FileExistsError(f"Database already exists: {output}")
    output.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=output.parent) as temporary:
        candidate = Path(temporary) / "oed.db"
        with closing(sqlite3.connect(candidate)) as db:
            db.execute("PRAGMA foreign_keys = ON")
            yield db
            if db.execute("PRAGMA quick_check").fetchone() != ("ok",):
                raise ValueError("SQLite quick check failed")
        os.link(candidate, output)


def locator_records(path):
    with path.open(encoding="ascii", newline="") as stream:
        reader = csv.DictReader(stream)
        if tuple(reader.fieldnames or ()) != LOCATOR_FIELDS:
            raise ValueError(f"{path}: unexpected locator dump header")
        for row in reader:
            if None in row or None in row.values():
                raise ValueError(f"{path}: malformed locator at line {reader.line_num}")
            yield tuple(int(row[field]) for field in LOCATOR_FIELDS)


def load_locator_bounds(db, path):
    db.execute(LOCATOR_SCHEMA)
    count = db.executemany(
        "INSERT INTO entry_locators VALUES (?, ?, ?, ?)", locator_records(path)
    ).rowcount
    expected = "SELECT entry_id, locator FROM headwords WHERE is_variant = 1"
    actual = "SELECT entry_id, locator FROM entry_locators"
    if (db.execute(f"{expected} EXCEPT {actual} LIMIT 1").fetchone()
            or db.execute(f"{actual} EXCEPT {expected} LIMIT 1").fetchone()):
        raise ValueError("Locator dump does not cover exactly the interior Word List locators")
    if db.execute("""
        SELECT bounds.entry_id FROM (
            SELECT entry_id, max(byte_end) AS byte_end FROM entry_locators GROUP BY entry_id
        ) AS bounds JOIN entries USING (entry_id)
        WHERE bounds.byte_end > length(CAST(entries.markup AS BLOB)) LIMIT 1
    """).fetchone():
        raise ValueError("Locator dump has an offset beyond the entry markup")
    db.execute("INSERT INTO meta VALUES ('interior_locator_count', ?)", (str(count),))
    return count


def load_word_list_labels(db, path):
    db.execute(WORD_LIST_LABEL_SCHEMA)
    stored = db.execute("SELECT row, key, is_variant, entry_id, locator FROM headwords ORDER BY row")

    def labels():
        for expected, (row, database_row) in enumerate(zip_longest(read_rows(path), stored)):
            if row is None or database_row != (
                row.row, row.primary_key.decode("ascii"), row.is_interior, row.entry_id, row.locator
            ):
                raise ValueError(f"Word List dump does not match database row {expected}")
            qualifier = row.secondary_key[:2]
            if (len(qualifier) != 2
                    or not 0x30 <= qualifier[0] <= 0x7E
                    or not b"a" <= qualifier[1:] <= b"t"):
                raise ValueError(f"Invalid Word List qualifier at row {expected}")
            yield row.row, qualifier

    return db.executemany("INSERT INTO word_list_labels VALUES (?, ?)", labels()).rowcount


def load_headwords(rows_path, entries_path, disc_path, output, locators=None):
    collation = WordListCollation.read(disc_path)
    digest = hashlib.sha256()
    with disc_path.open("rb") as stream:
        while chunk := stream.read(1024 * 1024):
            digest.update(chunk)

    with database_output(output) as db:
        db.executescript(HEADWORD_SCHEMA)
        with db:
            entries = db.executemany(
                "INSERT INTO entries VALUES (?, ?, ?)", entry_records(entries_path)
            ).rowcount
            rows = db.executemany(
                "INSERT INTO headwords VALUES (?, ?, ?, ?, ?, ?)",
                headword_records(rows_path, collation),
            ).rowcount
            db.execute("CREATE INDEX headwords_key ON headwords(key)")
            if not rows or db.execute("""
                SELECT entry_id FROM entries
                EXCEPT SELECT entry_id FROM headwords
                LIMIT 1
            """).fetchone():
                raise ValueError("Headword dump is empty or leaves unreferenced entries")
            db.executemany("INSERT INTO meta VALUES (?, ?)", [
                ("source_sha256", digest.hexdigest()),
                ("entry_count", str(entries)),
                ("row_count", str(rows)),
                ("build_date", date.today().isoformat()),
                ("pronunciations", "pending"),
            ])
            if locators is not None:
                load_locator_bounds(db, locators)
            load_word_list_labels(db, rows_path)
    return {"database": str(output.resolve()), "entries": entries, "rows": rows}


def display_context(label):
    label = CONTEXT_STYLE.sub(b"", HOMOGRAPH.sub(b"", label))
    label = label.replace(b"&and.", b"and").replace(b"&or.", b"or")
    display, reason = inventory_display(label)
    if reason:
        return None
    return normalize("NFC", display).strip() or None


def load_pronunciations(headwords_path, output):
    source = headwords_path.resolve()
    if not source.is_relative_to(BUILD_DIR.resolve()):
        raise ValueError(f"Read derived dictionary databases under {BUILD_DIR}")
    with database_output(output) as db:
        with closing(sqlite3.connect(source.as_uri() + "?mode=ro", uri=True)) as headwords:
            if headwords.execute(
                "SELECT value FROM meta WHERE key = 'pronunciations'"
            ).fetchone() != ("pending",):
                raise ValueError("Expected a headword database with pronunciations pending")
            headwords.backup(db)
        db.executescript(PRONUNCIATION_SCHEMA)
        with db:
            records = db.execute("SELECT entry_id, markup FROM entries ORDER BY entry_id")
            count = db.executemany("INSERT INTO pronunciations VALUES (?, ?, ?, ?, ?, ?, ?)", (
                pronunciation
                for entry_id, markup in records
                for pronunciation in pronunciation_records(
                    entry_id, markup.encode("ascii"), display_context
                )
            )).rowcount
            if not count:
                raise ValueError("Source database contains no pronunciation markup")
            db.execute("UPDATE meta SET value = 'unicode_ipa' WHERE key = 'pronunciations'")
            db.execute("UPDATE meta SET value = ? WHERE key = 'build_date'", (date.today().isoformat(),))
            db.execute("INSERT INTO meta VALUES ('pronunciation_count', ?)", (str(count),))
    return {"database": str(output.resolve()), "pronunciations": count}


def load_row_data(database, rows_path, loader, output, count_key):
    source = database.resolve()
    if not source.is_relative_to(BUILD_DIR.resolve()):
        raise ValueError(f"Read derived dictionary databases under {BUILD_DIR}")
    with database_output(output) as db:
        with closing(sqlite3.connect(source.as_uri() + "?mode=ro", uri=True)) as original:
            original.backup(db)
        with db:
            count = loader(db, rows_path)
    return {"database": str(output.resolve()), count_key: count}


def load_passages(database, locators, output):
    return load_row_data(database, locators, load_locator_bounds, output, "interior_locators")


def load_labels(database, rows, output):
    return load_row_data(database, rows, load_word_list_labels, output, "word_list_labels")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    subcommands = parser.add_subparsers(dest="command", required=True)
    audit = subcommands.add_parser("inventory", help="validate dump coverage and list entities")
    audit.add_argument("rows", type=Path, help="oed-dump --rows CSV")
    audit.add_argument("entries", type=Path, help="oed-dump --entries binary dump")
    comparison = subcommands.add_parser(
        "compare-rows", help="compare folded Word List spellings with the stored keys"
    )
    comparison.add_argument("rows", type=Path, help="oed-dump --rows CSV")
    comparison.add_argument("disc", type=Path, help="OED2.DAT used to produce the row dump")
    loader = subcommands.add_parser("load-headwords", help="load headwords and markup into SQLite")
    loader.add_argument("rows", type=Path, help="oed-dump --rows CSV")
    loader.add_argument("entries", type=Path, help="oed-dump --entries binary dump")
    loader.add_argument("disc", type=Path, help="OED2.DAT used to produce the dumps")
    loader.add_argument("--locators", type=Path, help="oed-dump --locators CSV")
    loader.add_argument("--output", type=Path, default=BUILD_DIR / "sqlite" / "oed-headwords.db")
    phonetics = subcommands.add_parser("load-pronunciations", help="add Unicode IPA to a headword build")
    phonetics.add_argument("headwords", type=Path, help="headword-only SQLite database")
    phonetics.add_argument("--output", type=Path, default=BUILD_DIR / "sqlite" / "oed.db")
    passages = subcommands.add_parser("load-passages", help="add locator bounds to a database copy")
    passages.add_argument("database", type=Path, help="existing lookup database")
    passages.add_argument("locators", type=Path, help="oed-dump --locators CSV")
    passages.add_argument("--output", type=Path, required=True, help="new database under build/")
    labels = subcommands.add_parser("load-labels", help="add Word List labels to a database copy")
    labels.add_argument("database", type=Path, help="existing lookup database")
    labels.add_argument("rows", type=Path, help="oed-dump --rows CSV for that database")
    labels.add_argument("--output", type=Path, required=True, help="new database under build/")
    args = parser.parse_args()
    try:
        if args.command == "inventory":
            result = inventory(args.rows, args.entries)
        elif args.command == "compare-rows":
            result = compare_row_spellings(args.rows, args.disc)
        elif args.command == "load-headwords":
            result = load_headwords(args.rows, args.entries, args.disc, args.output, args.locators)
        elif args.command == "load-pronunciations":
            result = load_pronunciations(args.headwords, args.output)
        elif args.command == "load-passages":
            result = load_passages(args.database, args.locators, args.output)
        else:
            result = load_labels(args.database, args.rows, args.output)
    except (OSError, ValueError, csv.Error, sqlite3.Error) as error:
        parser.exit(1, f"{parser.prog}: {error}\n")
    print(json.dumps(result, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()

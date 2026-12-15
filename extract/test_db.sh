#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
disc=${1:-"$HOME/projects/dosbox/d-drive/OED2.DAT"}
database=${2:-"$PWD/build/sqlite/oed.db"}
mkdir -p build
scratch=$(mktemp -d "$PWD/build/test-db.XXXXXX")
trap 'rm -rf "$scratch"' EXIT

if [ ! -f "$database" ]; then
    ${CC:-cc} -std=c11 -O2 -Wall -Wextra -Wpedantic -Werror \
        extract/oed_dump.c extract/oed_data.c -o "$scratch/oed-dump"
    "$scratch/oed-dump" "$disc" --rows > "$scratch/rows.csv"
    "$scratch/oed-dump" "$disc" --entries > "$scratch/entries.bin"
    "$scratch/oed-dump" "$disc" --locators > "$scratch/locators.csv"
    python3 -B extract/build_db.py load-headwords "$scratch/rows.csv" \
        "$scratch/entries.bin" "$disc" --locators "$scratch/locators.csv" --output "$scratch/headwords.db"
    python3 -B extract/build_db.py load-pronunciations "$scratch/headwords.db" --output "$database"
fi

${CC:-cc} -std=c11 -O2 -Wall -Wextra -Wpedantic -Werror -Iextract \
    -x c - extract/oed_data.c -o "$scratch/read-entries" <<'C'
#include "oed_data.h"

#include <inttypes.h>
#include <stdlib.h>

int main(int argc, char **argv)
{
    if (argc != 2)
        return 1;
    FILE *disc = fopen(argv[1], "rb");
    if (!disc)
        return 1;
    uint32_t locator;
    while (scanf("%" SCNu32, &locator) == 1) {
        char *entry;
        size_t length;
        if (oed_read_entry(disc, locator, &entry, &length) != 0) {
            fclose(disc);
            return 1;
        }
        int written = printf("%zu\n", length) >= 0 && fwrite(entry, 1, length, stdout) == length;
        free(entry);
        if (!written) {
            fclose(disc);
            return 1;
        }
    }
    fclose(disc);
    return fflush(stdout) == 0 ? 0 : 1;
}
C

python3 -B - "$disc" "$database" "$scratch/read-entries" <<'PY'
import hashlib
import io
import random
import re
import sqlite3
import subprocess
import sys
from pathlib import Path
from unicodedata import category, normalize

sys.path.insert(0, "extract")
from build_db import fold_search_key
from lookup import lookup, render_match
from pronunciations import to_ipa

disc, database, reader = sys.argv[1:]
db = sqlite3.connect(Path(database).resolve().as_uri() + "?mode=ro", uri=True)
assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
assert db.execute("PRAGMA foreign_key_check").fetchall() == []
assert db.execute("SELECT count(*), sum(is_variant) FROM headwords").fetchone() == (473257, 152822)
assert db.execute("SELECT count(*) FROM entries").fetchone() == (291588,)
assert db.execute("SELECT count(*) FROM entry_locators").fetchone() == (150340,)
assert db.execute("SELECT count(*) FROM word_list_labels").fetchone() == (473257,)
rendered = {}
and_matches = list(lookup(db, "and"))
assert len(and_matches) == 9
and_prep = list(render_match(db, and_matches[0], 1, rendered))
and_conj = list(render_match(db, and_matches[1], 2, rendered))
assert and_prep[0] == "1. and prep" and len(and_prep) > 2
assert [line for line in and_prep if line.startswith("   IPA /")] == [
    "   IPA /ænd/ (conj. formerly prep.)",
    "   IPA /ənd/ (conj. formerly prep.)",
    "   IPA /ən/ (famil., conj. formerly prep.)",
    "   IPA /(ə)n/ (famil., conj. formerly prep.)",
]
assert db.execute("SELECT code FROM pronunciations WHERE entry_id = ? AND seq = 4",
                  (and_matches[0].entry.entry_id,)).fetchone() == ("(@)nd",)
assert and_conj == ["2. and conj 1", "   Same entry as result 1."]
assert list(render_match(db, and_matches[4], 5))[0] == "5. and- → † angetness"
for index, entity, glyph in [(6, "&ohook.", "ǫ"), (7, "&abreve.", "ă")]:
    output = "\n".join(render_match(db, and_matches[index], index + 1))
    assert glyph in output and entity not in output, entity

cli = [sys.executable, "-B", "extract/lookup.py", "--database", database]
short = subprocess.check_output([*cli, "-feq", "and"], text=True)
long = subprocess.check_output([*cli, "and", "--forms", "--etymology", "--quotations"], text=True)
assert short == long
shared_entry = short.split("\n2. and conj 1\n", 1)[0]
assert any(line.startswith("   Forms:") for line in shared_entry.splitlines())
assert any(line.startswith("   Etymology:") and "/(ə)nd/" in line for line in shared_entry.splitlines())
assert sum(line.startswith("     Quotation:") for line in shared_entry.splitlines()) == 197

# The saved DOSBox-X captures highlight the first row for each of these three terms.
for term, first, count, ranked_rows, original_heading in [
    ("and", 10551, 9, [2, 3, 4, 8, 0, 1, 5, 6, 7], "1. and- → † angetness"),
    ("joint", 194060, 6, [2, 3, 4, 5, 0, 1], "1. joint (in Kelly"),
    ("seal", 350591, 11, [3, 4, 5, 6, 7, 8, 9, 10, 0, 1, 2], "1. seal (in grey"),
]:
    assert [match.row for match in lookup(db, term)] == [first + row for row in ranked_rows]
    assert [match.row for match in lookup(db, term, word_list_order=True)] == list(range(first, first + count))
    ordered_output = subprocess.check_output([*cli, "--word-list-order", term], text=True)
    assert ordered_output.startswith(original_heading), term
assert not db.execute("""
    SELECT entry_id, locator FROM headwords WHERE is_variant
    EXCEPT SELECT entry_id, locator FROM entry_locators LIMIT 1
""").fetchone()
for term, expected in {
    "seal": {"grey": "grey plover, sandpiper, seal", "ribbon": "seal, snake, worm",
             "ringed": "ringed rat, seal"},
    "joint": {"Kelly": "kelly board, joint", "seam": "seam hammer, joint"},
}.items():
    interior = {match.entry.headword: list(render_match(db, match, 1))
                for match in lookup(db, term) if match.is_variant}
    assert interior.keys() == expected.keys(), term
    for headword, snippet in expected.items():
        lines = interior[headword]
        assert len(lines) == 2 and snippet in lines[1], headword
        assert not any("IPA /" in line for line in lines), headword
meta = dict(db.execute("SELECT key, value FROM meta"))
assert meta["pronunciations"] == "unicode_ipa"
digest = hashlib.sha256()
with open(disc, "rb") as source:
    for block in iter(lambda: source.read(1024 * 1024), b""):
        digest.update(block)
assert digest.hexdigest() == meta["source_sha256"]

pronunciations = iter(db.execute("""
    SELECT entry_id, seq, code, ipa, ipa_rhotic, ipa_nonrhotic
    FROM pronunciations ORDER BY entry_id, seq
"""))
count = 0
for entry_id, markup in db.execute("SELECT entry_id, markup FROM entries ORDER BY entry_id"):
    for seq, code in enumerate(re.findall(r"<ph(?: [^>]*)?>([^<]*)</ph>", markup)):
        assert next(pronunciations, None) == (entry_id, seq, code, *to_ipa(code)), (entry_id, seq)
        count += 1
assert count == int(meta["pronunciation_count"]) == 152418
assert next(pronunciations, None) is None
expected = {
    "dictionary": {'ˈdɪkʃənərɪ'},
    "quark": {'kwɔː(r)k', 'kwɑː(r)k'},
    "thought": {'θɔːt'},
    "church": {'tʃɜː(r)tʃ'},
}
for headword, ipa in expected.items():
    returned = {row[0] for row in db.execute("""
        SELECT p.ipa FROM headwords h JOIN pronunciations p USING (entry_id) WHERE h.key = ?
    """, (fold_search_key(headword),))}
    assert ipa <= returned, headword
assert to_ipa("kwO:Rk") == ("kwɔː(r)k", "kwɔːrk", "kwɔːk")
assert to_ipa("A+~(r)")[2] == "ɑ\u0303(r)"
assert to_ipa("6+~GK;") == ("ɐ\u0303ɤʁː",) * 3

sample = random.Random(23).sample(range(473257), 1000)
rows = [db.execute("""
    SELECT h.locator, e.markup FROM headwords h JOIN entries e USING (entry_id) WHERE h.row = ?
""", (row,)).fetchone() for row in sample]
data = subprocess.run([reader, disc], input="".join(f"{locator}\n" for locator, _ in rows).encode(),
                      capture_output=True, check=True).stdout
stream = io.BytesIO(data)
for row, (_, markup) in zip(sample, rows):
    assert stream.read(int(stream.readline())) == markup.encode("ascii"), row
assert not stream.read(1)

patterns = ('qu?rk', 'quar*', '*ology', 'a*e', '???', '*9', '[café]*', 'p???', '*tion', 'ae*', '?*?', 'a(b)*')
keys = {key for key, in db.execute("SELECT DISTINCT key FROM headwords")}
for term in patterns:
    pattern = fold_search_key(term, wildcards=True)
    brute = re.compile(re.escape(pattern).replace(r"\*", ".*").replace(r"\?", "."))
    found = {key for key, in db.execute("SELECT DISTINCT key FROM headwords WHERE key GLOB ?", (pattern,))}
    assert found == {key for key in keys if brute.fullmatch(key)}, term

samples = 0
for display, in db.execute("SELECT display FROM headwords ORDER BY row"):
    plain = "".join(c for c in normalize("NFD", display) if not category(c).startswith("M"))
    if plain == display:
        continue
    query = "SELECT row, display FROM headwords WHERE key = ? ORDER BY (display = ?) DESC, row"
    accented = db.execute(query, (fold_search_key(display), display)).fetchall()
    unaccented = db.execute(query, (fold_search_key(plain), plain)).fetchall()
    assert set(accented) == set(unaccented) and accented[0][1] == display
    samples += 1
    if samples == 20:
        break
assert samples == 20

print("Verified SQLite integrity, CD checksum, 152,418 pronunciations, 1,000 locators, 12 wildcard patterns, and 20 accent pairs.")
PY

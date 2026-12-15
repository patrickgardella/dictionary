# Headword database extractor

The portable reader and baseline lookup tools were copied from `../reverse-engineering/` at commit `04ae80a5b1e584a254ac3f4584cf6d3854af6f20`.

| Local file | Source path in that commit |
| --- | --- |
| `oed_data.c` | `source/oed_data.c` |
| `oed_data.h` | `source/oed_data.h` |
| `oed_lookup.c` | `source/oed_lookup.c` |
| `test_lookup.sh` | `source/test_lookup.sh` |

Run the baseline lookup tests from the modernization repository root. They require a C11 compiler, Python 3, and a local copy of `OED2.DAT`. The command keeps temporary test data under `build/`.

```sh
mkdir -p build
TMPDIR="$PWD/build" sh extract/test_lookup.sh
```

The default CD path is `~/projects/dosbox/d-drive/OED2.DAT`. Supply an absolute path as the script's first argument to use a different copy.

See the [SQLite plan](../docs/PLAN-sqlite-headwords.md) for the planned extractor, builder, and schema.

## Builder input inventory

Run the inventory against a row CSV and its matching length-prefixed entry dump.
It checks entry coverage and reports source key bytes, lowercasing collisions,
and entity mappings for the first `<hw>` in each entry and candidate `<bl>` forms.
Save the report under `build/`.

```sh
python3 extract/build_db.py inventory \
  build/entry-coverage/rows-fixed.csv build/entry-coverage/entries-fixed.bin \
  > build/entry-coverage/builder-inventory.json
```

## Search keys

Keep the raw primary weights as ASCII text in SQLite. Use
`fold_search_key(text)` for exact lookup and
`fold_search_key(text, wildcards=True)` for a SQLite `GLOB` pattern. Letter
weights use uppercase ASCII and digit weights use the backtick and lowercase
`a`–`i`. An unsupported character raises an error with its Unicode code point.

Run the folding and inverse-collation checks with `python3 -B extract/test_folding.py`.
Use `compare-rows` to decode each row's own spelling and audit its fold against
the stored key. The report separates main and interior rows, lists unresolved
entities, and gives example row numbers for mismatches.

```sh
python3 extract/build_db.py compare-rows build/entry-coverage/rows-fixed.csv \
  "$HOME/projects/dosbox/d-drive/OED2.DAT" \
  > build/entry-coverage/row-spelling-comparison.json
```

## SQLite headword load

Load the verified dumps using the same CD data. The command publishes a
database after checking the keys and entry references. It requires a new
output path under `build/`.

```sh
python3 extract/build_db.py load-headwords build/entry-coverage/rows-fixed.csv \
  build/entry-coverage/entries-fixed.bin "$HOME/projects/dosbox/d-drive/OED2.DAT" \
  --locators build/entry-coverage/interior-locators.csv
```

Generate the locator CSV with the same `oed-dump` executable and CD used
for the row and entry dumps.

```sh
cc -std=c11 -O2 extract/oed_dump.c extract/oed_data.c -o build/oed-dump
build/oed-dump "$HOME/projects/dosbox/d-drive/OED2.DAT" --locators \
  > build/entry-coverage/interior-locators.csv
```

The default file is `build/sqlite/oed-headwords.db`. It contains `entries`
with the original markup, `headwords` with one row per Word List spelling,
`word_list_labels` with the original grammatical and homograph qualifier
bytes, `entry_locators` with record boundaries for interior hits, and
`meta` with source and build information. The `pronunciations` metadata
value is `pending` for this headword-only build.

Use `fold_search_key(query)` as `:key` and the NFC spelling as `:display`.
For a wildcard search use `h.key GLOB :key` and
`fold_search_key(query, wildcards=True)`.

```sql
SELECT h.row, h.display, h.is_variant, e.markup
FROM headwords AS h JOIN entries AS e USING (entry_id)
WHERE h.key = :key
ORDER BY (h.display = :display) DESC, h.row;
```

## Pronunciations and final verification

Load pronunciations into a new database from the headword build.

```sh
python3 extract/build_db.py load-pronunciations build/sqlite/oed-headwords.db
sh extract/test_db.sh "$HOME/projects/dosbox/d-drive/OED2.DAT"
```

The final file is `build/sqlite/oed.db`. The `pronunciations` table
stores each original code string, its zero-based order within the entry,
Unicode IPA, and a label where the markup supports a part-of-speech or
variant association. `ipa_rhotic` and `ipa_nonrhotic` resolve the legacy
renderer-controlled `R` byte. Literal source `(r)` remains in both.

The test script can build a database from the CD when the requested file
is absent. Pass a second argument under `build/` to test a separate
database. It checks the CD checksum, SQLite integrity, every pronunciation
span, and sample locator, accent, and wildcard lookups.

## Look up a word

```sh
python3 -B extract/lookup.py barque
python3 -B extract/lookup.py café
python3 -B extract/lookup.py 'qu?rking'
python3 -B extract/lookup.py --forms --etymology --quotations and
```

The command opens `build/sqlite/oed.db` read-only. Use `--database PATH` to
select another build. Results show the Word List label, IPA, and the
entry's sense text. The heading shows pronunciations from the headword
group and any usage labels attached to them there. A dagger (`†`) marks an
obsolete entry. When multiple
rows open the same entry, later results point to the first result that
displayed it. An interior hit shows its marked passage with the containing
entry as context. It shows IPA when the passage explicitly associates a
pronunciation with the matched label. Stress is marked in the IPA. Plain
spellings and definitions omit encoded legacy stress marks and preserve ordinary
apostrophes. A variant cross-reference leads to a definition when the
target resolves to one entry. Unknown legacy entities remain visible
as source tokens.

Use `-f` or `--forms` for dated spellings, `-e` or `--etymology` for the
etymology with inline IPA, and `-q` or `--quotations` for quotations in
source order alongside their senses. The options can be used independently
or combined. They apply to the entry or passage returned by the lookup.

For exact and wildcard lookups, rows that start an entry appear before
rows that point inside another entry. Within each group, exact spellings
appear first, with CD Word List order breaking ties. Use `--word-list-order`
to list the same matches in their original CD order. For example, this
puts `and-` first for `and`, and the passage in `Kelly` first for `joint`.

To add locator boundaries to an existing database, build a separate copy.

```sh
python3 extract/build_db.py load-passages build/sqlite/oed.db \
  build/entry-coverage/interior-locators.csv --output build/sqlite/oed-with-passages.db
```

To add row labels to an older database, use the matching Word List dump.

```sh
python3 extract/build_db.py load-labels build/sqlite/oed.db \
  build/entry-coverage/rows-fixed.csv --output build/sqlite/oed-with-labels.db
```

Run the CLI tests with `python3 -B extract/test_lookup_db.py`.

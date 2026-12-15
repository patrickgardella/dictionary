# Plan: headword look-up database in SQLite

Written 2026-12-10. Status as of 2026-12-15: a clean rebuild from commit `d8c8e87` and the CD passed the host verification suite. Off-screen captures verified representative Word List and pronunciation displays, and the original phonetics font provides evidence for all code bytes. Two interior Word List rows resolve to their containing entry but still lack passage anchors. See the [clean rebuild findings](CD-FORMAT-FINDINGS.md#clean-rebuild-verification-2026-12-15).

**Next deliverable** — Build the [Rust TUI](PLAN-rust-tui.md) against the verified database before starting the modern application. Keep the extraction steps below as the record of this phase.

## Goal

Extract the dictionary from `~/projects/dosbox/d-drive/OED2.DAT` into one SQLite file that supports headword look-up for the modernized application.

Decisions the operator has made:

- Headword look-up only. No Query Language, no full-text search, no FTS5.
- A search term is either a complete word or a word with wildcards.
- The user may type accents or leave them out. Both must find the same entries.
- Variant spellings are included as rows that point to their main entry.
- Pronunciation is stored in standard Unicode IPA so the new tool can pronounce the word. (Added 2026-12-10.)

Out of scope: quotation, definition, and etymology search; producing audio or choosing a speech engine (the database supplies the IPA, the new tool speaks it); the `OEDR.EXE` rebuild; any change to the Ghidra database.

## Where things live

The two repositories are under `~/projects/dictionary/`. Paths in this plan are relative to this repository's root (`modernization/`).

- `../reverse-engineering/` provides read-only references for the original program, Win16 rebuild, and existing findings. The operator permits edits there only to `docs/CD-FORMAT-FINDINGS.md`.
- This repository owns the extractor, builder, and tests under `extract/`, and this project's findings in `docs/CD-FORMAT-FINDINGS.md`. Write the database to the ignored path `build/sqlite/oed.db`.
- Build against the approved local copies in `extract/`. See [the extractor README](../extract/README.md) for source paths, the source commit, and the baseline test command.

## Rules that still apply

- Read `../reverse-engineering/AGENTS.md` before working with the original program, its files, or the emulator. Follow its handling and evidence rules within the repository write boundary above. Open `OED2.DAT` read-only. Run the original only inside DOSBox-X for comparison.
- Run emulator comparisons with an isolated copy of the installed environment under `build/`. Keep the original installed files read-only and save window-only captures under `build/`.
- Label findings Confirmed, Inferred, or Unknown with addresses or file offsets and record them in [the local findings document](CD-FORMAT-FINDINGS.md).
- The dictionary text belongs to Oxford University Press. The database is a local derived copy. Write it under `build/sqlite/` in this repository, which `.gitignore` excludes, never under a tracked folder, and do not upload it anywhere. Redistribution needs the operator's sign-off.
- Use `/efficient-fable` and `/stay-within-limits`: at most three subagents per wave, check `npx -y ccusage@latest blocks --active --json` between waves, and expect a cutoff near $27 per five-hour window. End each completed unit with the `/quick-recap` status line.

## What exists already

- `extract/oed_data.c` and `extract/oed_data.h` contain the portable reader. `oed_find_headword` walks Word List rows and filters by key. `oed_read_entry` returns tagged text for a locator. `entry_bounds` maps an interior locator to the start of its containing entry.
- `extract/oed_lookup.c` and `extract/test_lookup.sh` provide the lookup CLI and its baseline tests, including the `dictionary`, `quark`, and `Oxford` cases.
- `extract/step1_dump.c` is an existing prototype that duplicates parts of the reader. Use it to guide the inventory and move the shared decoding into the local reader as part of Step 2.
- Word List format facts (Confirmed in `oed_data.c`): the index base and locator base are big-endian words at `OED2.DAT@0x10` and `0x14`; each row's key is front-coded with a token table; byte `0x03` separates the primary key from secondary fields; the locator table holds eight bytes per row and the reader uses the second four.
- `../reverse-engineering/source/win16/word_collation.c` (`FUN_1020_4260`, `FUN_1020_4688`, `FUN_1020_4c40`): how the original turns typed text into primary and secondary keys. `../reverse-engineering/source/win16/entity_format.c`, `entity_greek.c`, `phonetics.c`: entity tables.
- `../reverse-engineering/notes/exports/query-parity/` contains reference scripts for driving DOSBox-X and capturing its window. The existing `runw.sh` deletes and moves files in the installed environment and uses a hard-coded temporary helper path. Use manual comparison or a local helper configured for the isolated copy.
- `sqlite3` 3.54.0 is on the host. Python's `sqlite3` module is enough to build the database.

## Unknowns to settle first (step 1)

Do these before writing the extractor. Each is a short read of existing code or a small dump, not new Ghidra work unless stated.

1. **Primary key alphabet.** The CLI uppercases printable ASCII to form a key. Dump the distinct bytes that occur in primary keys across all rows. Confirm whether keys are plain uppercase ASCII or also carry digits, spaces, hyphens, or other bytes.
2. **Secondary fields.** Dump what follows `0x03` for a few hundred rows, including known accented headwords, capitalized ones (`Oxford`), and homographs. Establish whether they hold the display form, accent and case tie-breakers, part of speech, or homograph numbers. `FUN_1020_4688` and `FUN_1020_4c40` say how the original builds them.
3. **First four bytes of each locator pair.** Unused by the CLI. Dump them next to the second word and see whether they are a sort ordinal, an entry number, or flags.
4. **Variant rows.** Confirm that a variant row is one whose locator falls inside an entry instead of at its start (`Quark 3` in the test behaves this way). Find which tag sits at the interior locator so the variant's display form can be read from the entry text.
5. **Display form source.** Decide where the displayed headword comes from: the `<hw>` element for main rows, and the element at the locator for variant rows. Check ten cases by hand against the original's Word List window.
6. **Total counts.** Record the total number of rows and of distinct entries.
7. **Original wildcard characters.** Confirm which wildcard characters the original's look-up accepts (expected `?` and `*`) and whether its Word Look-up box supports them at all. Use the string inventory and the look-up path already traced in `../reverse-engineering/ARCHITECTURE.md`. The new search does not have to match, but the difference should be recorded.

8. **Pronunciation codes.** See "Step 3a" for what is known. List every distinct byte that occurs inside `<ph>` elements across all entries, with counts and three example headwords each. Also record how many entries have no `<ph>`, how many have more than one, and where `<ph>` sits relative to the headword group, parts of speech, and variant forms.

The operator has said the variant display form (items 4 and 5) needs analysis. Treat it as its own piece of work and report the findings before fixing the schema.

Stop and ask the operator if step 4 or 5 shows that variant rows cannot be tied to a display form, since that changes the schema.

## Step 2: extractor

Add `extract/oed_dump.c`, a host C11 program built with the local `extract/oed_data.c`, in the style of `oed_lookup.c`. Preserve the copied CLI's behaviour and run its baseline tests before and after the refactor.

- Refactor the row loop in `oed_find_headword` into a shared enumerator that calls a visitor with row number, the full decoded key (primary and secondary bytes), and both locator words. Keep `oed_find_headword` behaving exactly as before; `test_lookup.sh` must still pass.
- Expose `entry_bounds` through the header so a locator can be resolved to its entry's first record.
- `oed-dump OED2.DAT --rows` writes one line per row: row, primary key, secondary bytes in hex, locator, entry start, and whether the locator is interior.
- `oed-dump OED2.DAT --entries` writes each distinct entry once, keyed by entry start, with its raw tagged text. Use a length-prefixed or NUL-delimited format, since entry text may contain tabs and newlines.
- `oed-dump OED2.DAT --locators` writes one row per distinct interior locator with the half-open byte range of its record in the flattened entry markup.
- Read each entry once. If `oed_read_entry` per entry is too slow because it re-reads headers, cache the headers; measure before optimizing.

## Step 3: entity conversion and folding

Write `extract/build_db.py` (Python standard library only).

- **Entities to Unicode.** Build the mapping from the tables in `entity_format.c`, `entity_greek.c`, and `phonetics.c`. List every distinct entity found in headwords and variant forms first, and report any without a mapping instead of guessing.
- **Search key.** Store the unmodified Word List primary weights as ASCII text with binary collation. The uppercase letter weights and lowercase digit weights must remain distinct.
- **Folding typed input.** Decompose Unicode accents, drop combining marks, and apply the Word List's letter, digit, ligature, and separator weights. Use the same fold for wildcard patterns, keeping `?` and `*` for SQLite.
- **Check the fold.** For every row, fold the Unicode display form and compare it with the stored key. Report the mismatch count and examples. A high match rate confirms the input folding; mismatches show rules still missing.

The first [builder inventory](CD-FORMAT-FINDINGS.md#builder-input-inventory-2026-12-14) found four primary-key collisions caused by lowercasing and two interior locators whose records lack a `<bl>` opener. The [final folding comparison](CD-FORMAT-FINDINGS.md#final-folding-and-headword-load) matched all 473,257 rows. Off-screen captures confirmed the two exceptional spellings in the original Word List.

## Step 3a: pronunciation in Unicode IPA

What is known:

- Confirmed. Pronunciations are in `<ph>` elements in the entry text, as ASCII codes: `dictionary` is `"dIkS@n@rI`, `quark` is `kwO:Rk` and `kwA:Rk`, `thought` is `TO:t`, `church` is `tS3:RtS` (read from `OED2.DAT` with `oed-lookup`, 2026-12-10).
- Confirmed. The original sends these bytes to its own phonetics font (`1000:9fa0`, `../reverse-engineering/source/win16/phonetics.c`). `R` is shown as `(r)` or hidden according to a display setting. `X` is sent as `&`. `+` is dropped.
- Inferred. The codes are close to SAMPA: `"` primary stress, `I` ɪ, `S` ʃ, `@` ə, `O` ɔ, `A` ɑ, `3` ɜ, `T` θ, `:` length. Not yet checked against the font.

Work:

1. **Build the mapping table.** For every code from unknown 8, establish the IPA symbol. Evidence in order of preference: the glyph in the original's phonetics font (find the font file among the installed files and inspect it read-only; do not install it on the host), then a window capture of an entry containing the code in the original under DOSBox-X. Label each row of the table Confirmed or Inferred. Do not fill gaps from SAMPA by assumption; an unverified code is reported, not guessed.
2. **Handle the special codes.** `R` is an optional r: store both readings (see schema). Establish what `X` and `+` mean from entries that use them. Check for markup inside `<ph>` (nested tags, entities, parentheses for optional sounds, commas or other separators between alternatives) and decide how each maps.
3. **Convert.** Produce a Unicode IPA string per `<ph>` element, with stress marks (ˈ ˌ) and length (ː) as proper IPA characters. Keep the original code string alongside it.
4. **Attach to headwords.** An entry may have several pronunciations (alternatives, or one per part of speech) and variants may have their own. Record each `<ph>` with its order in the entry and, where the markup shows it, the part of speech or variant it belongs to. Do not guess an association the markup does not show.
5. **Fitness for speech.** The likely consumer is a speech engine taking IPA, for example SSML `<phoneme alphabet="ipa" ph="…">`. Such engines accept a limited symbol set and one language at a time. Report: the full set of IPA symbols used; any outside ordinary English phonemes (foreign sounds, nasal vowels, optional-sound parentheses); and conventions of this edition that differ from current practice (for example final `ɪ` in "dictionary", and the British Received Pronunciation basis). Do not rewrite the dictionary's transcription to suit an engine.

Decided 2026-12-11: the speech-ready column is not part of this plan. The operator will have it added later as separate work if the new tool needs it. Still write the fitness report in item 5, since it is what that later work would start from, but create no derived column and ask no question about speech engines.

## Step 4: schema

Write to `build/sqlite/oed.db`.

```sql
CREATE TABLE entries (
  entry_id   INTEGER PRIMARY KEY,   -- entry start record from the CD
  headword   TEXT NOT NULL,         -- display form, Unicode
  markup     TEXT NOT NULL          -- original tagged text, entities unconverted
);

CREATE TABLE headwords (
  row        INTEGER PRIMARY KEY,   -- Word List row, preserves original order
  key        TEXT NOT NULL,         -- folded search key
  display    TEXT NOT NULL,         -- display form, Unicode
  is_variant INTEGER NOT NULL,      -- 1 when the row points inside an entry
  entry_id   INTEGER NOT NULL REFERENCES entries(entry_id),
  locator    INTEGER NOT NULL       -- original locator, for traceability
);

CREATE INDEX headwords_key ON headwords(key);

CREATE TABLE word_list_labels (
  row       INTEGER PRIMARY KEY REFERENCES headwords(row),
  qualifier BLOB NOT NULL CHECK (length(qualifier) = 2)
);

CREATE TABLE entry_locators (
  entry_id   INTEGER NOT NULL REFERENCES entries(entry_id),
  locator    INTEGER NOT NULL CHECK (locator > entry_id),
  byte_start INTEGER NOT NULL CHECK (byte_start >= 0),
  byte_end   INTEGER NOT NULL CHECK (byte_end >= byte_start),
  PRIMARY KEY (entry_id, locator)
) WITHOUT ROWID;

CREATE TABLE pronunciations (
  entry_id   INTEGER NOT NULL REFERENCES entries(entry_id),
  seq        INTEGER NOT NULL,      -- order of the <ph> element in the entry
  code       TEXT NOT NULL,         -- original ASCII code string from the CD
  ipa        TEXT NOT NULL,         -- Unicode IPA, optional r shown as (r)
  ipa_rhotic TEXT NOT NULL,         -- optional r pronounced
  ipa_nonrhotic TEXT NOT NULL,      -- optional r omitted
  context    TEXT,                  -- part of speech or variant, when the markup shows it
  PRIMARY KEY (entry_id, seq)
);
```

Adjust after step 1 if the secondary fields carry part of speech or homograph numbers worth keeping as columns. Add a `meta` table with the source file's SHA-256, row and entry counts, and the build date.

Queries the application will use:

- Complete word: `WHERE key = fold(:input) ORDER BY is_variant, (display = :input) DESC, row`.
- Wildcards: use `GLOB` on `key` with the folded pattern. Only `?` and `*` survive folding as GLOB operators. Order the same way. A pattern beginning with a literal weight can use the index. Measure leading-wildcard scans.

Ship a short `extract/README.md` with the schema, the fold rules, and example queries, since the modernization tool will consume it.

## Step 5: verification

- **Counts.** `headwords` row count equals the Word List total from step 1. Every `entry_id` resolves. No entry is unreferenced.
- **Known values.** The local `extract/test_lookup.sh` assertions hold when read back from the database (`dictionary` length and prefix, the three `quark` rows and locators, `Oxford` 1 and 2).
- **Round trip.** For a random sample of 1,000 rows, compare the database's entry markup with the local `oed-lookup` output for the same key and occurrence. For a variant, compare the CLI's variant fragment with the corresponding fragment in the containing entry stored in the database.
- **Accents.** For at least twenty accented headwords, searching with and without accents returns the same rows, and the accented form is listed first when the input has accents.
- **Pronunciation.** Every `<ph>` element in the markup has a row in `pronunciations`. No output string contains an unmapped code. The four known cases convert as expected (`dictionary`, `quark`, `thought`, `church`). Twenty entries chosen to cover every code are compared by eye with the original's rendering in DOSBox-X.
- **Wildcards.** A dozen patterns (`qu?rk`, `quar*`, `*ology`, `a*e`) return the same set as a brute-force regular expression over all keys.
- **Against the original.** In the isolated DOSBox-X environment, type ten headwords into the original's Word Look-up (include accented, capitalized, homograph, and variant cases) and compare the list position and entry opened with the database's answer. Capture only the emulator window and keep the screen unlocked during the comparison.
- **Test script.** Add `extract/test_db.sh` so the host checks can be rerun with the CD data and this checkout alone.

## Step 6: record and report

- Record CD format and behaviour findings in `docs/CD-FORMAT-FINDINGS.md`, including corrections to prior findings and new evidence about the Word List row format. Cite the earlier notes or architecture sections where relevant.
- Report to the operator: counts, database size, fold mismatches, unmapped entities, the pronunciation code table with its Confirmed and Inferred rows, the speech-fitness findings, and any look-up where the database and the original disagree.

## Suggested split of work

- Step 3a: one subagent for the code inventory and conversion; I check the mapping table against the font or captures myself, since a wrong symbol is silent.
- Step 1: one subagent for the dumps and code reading; I review the findings before anything is built.
- Steps 2 and 3: two subagents in parallel (C extractor; Python builder and entity tables) once step 1's findings fix the formats. I review both diffs.
- Step 5: one subagent runs the host checks; I run or closely review the emulator comparison.

## Done when

`build/sqlite/oed.db` exists, `extract/test_lookup.sh` and `extract/test_db.sh` pass without the sibling checkout, the emulator comparison has been made and any differences are explained, every pronunciation code is mapped or reported, and `docs/CD-FORMAT-FINDINGS.md` contains the findings.

# CD format and original application findings

Record observations from the [headword database plan](PLAN-sqlite-headwords.md) here. Label each observation Confirmed, Inferred, or Unknown. Cite the source file and byte offset or the executable address, and include both when a finding links executable behaviour to CD data. For corrections, cite the earlier finding and the evidence that updates it.

Keep raw dumps, dictionary text, and emulator captures under the ignored `build/` directory.

---

## Step 1 Investigation Results (2026-12-11)

Source: `extract/step1_dump.c` run against `~/projects/dosbox/d-drive/OED2.DAT`, output in `build/step1_rows.csv`, `build/step1_ph.txt`, `build/step1_stats.txt`.

### 1. Primary key alphabet — **Confirmed**

**Finding:** The primary key (before the 0x03 delimiter) uses exactly 36 distinct byte values:
- `0x41`–`0x5A` (A–Z)
- `0x60` (` ` backtick)
- `0x61`–`0x69` (a–i)

**Evidence:** `build/step1_stats.txt` lines 6–43. Dump enumerated all 473,257 rows.

**Note:** Lowercase letters only appear through `i` (0x69). The primary key is the original's folded search form (uppercase ASCII for letters, with backtick and a–i for special sorting).

---

### 2. Secondary fields — **Inferred**

**Finding:** The secondary field (after 0x03 delimiter) encodes:
- **Byte 0**: Type/code (values observed: 0x30, 0x31, 0x34, 0x38, 0x3a, 0x3e, 0x42, 0x44, 0x46, 0x48, 0x4a, 0x50, 0x52, 0x54, 0x56, 0x58, 0x5a, 0x5c, 0x5e, 0x60, 0x62, 0x64, 0x66, 0x68, 0x6a, 0x6c, 0x6e, 0x70, 0x72, 0x74, 0x76, 0x78, 0x7a, 0x7c, 0x7e). Correlates with part of speech, homograph number, and capitalization.
- **Byte 1**: Usually `0x61` (`a`).
- **Remaining bytes**: Variable-length data terminated by `0x03` or end of key. For main entries: short (typically 3–7 bytes). For variant rows (is_interior=1): much longer, appearing to encode the variant's display form and cross-reference data using a scheme where `0x6d` ('m') prefixes two-character codes (e.g., `0x6d6e`="mn", `0x6d61`="ma", `0x6d62`="mb").

**Evidence:** `build/step1_rows.csv` columns `secondary_bytes_hex` and `is_interior`. Examples:
- Row 0 (main "A"): `306102`
- Row 7 (main "A"): `386103`
- Row 267120 (main "OXFORD"): `3061020303030303`
- Row 267121 (variant "OXFORD"): `31610203030303036d68306930373038306830346d6130743065306d3064` (long)
- Row 314465 (QUARK n.1): `34610303030303`
- Row 314466 (QUARK v.): `3e610303030303`
- Row 314467 (QUARK n.2 var.): `54610303030303`

**Cross-ref:** `../reverse-engineering/source/win16/word_collation.c` functions `FUN_1020_4688` and `FUN_1020_4c40` build these keys.

---

### 3. First four bytes of each locator pair (locator_word1) — **Inferred**

**Finding:** `locator_word1` (bytes 0–3 of the 8-byte locator pair) is an entry ordinal. There are 291,588 distinct values across 473,257 rows. Each distinct `entry_start` maps to exactly one `locator_word1` value. The 113 rows with `entry_start=0` have `locator_word1=0` and comprise one main row and 112 interior rows. The values are not strictly sequential in Word List order but are unique per entry.

**Evidence:** `build/step1_rows.csv` columns `locator_word1` and `entry_start` and the entry-zero check below.

**Note:** The original lookup code (`oed_data.c:166–170`) reads only the second word (`locator_word2`) as the locator for entry retrieval. `locator_word1` is unused by the search.

---

### 4. Variant rows — **Confirmed**

**Finding:** A variant row is one where `is_interior=1` (locator falls inside an entry rather than at its start). The `entry_bounds` function (from `oed_data.c:198–254`, matching `1020:cc9c` / `1028:0610` / `1028:081a`) correctly maps an interior locator to its containing entry's start record.

**Evidence:**
- Row 267121 (OXFORD variant): `locator=0x01e13707`, `entry_start=31536732`, `is_interior=1` — maps to same entry as main row 267120.
- Row 314469 (QUARKING): `locator=0x023d87b6`, `entry_start=37586859`, `is_interior=1` — maps to QUARK v. entry (row 314466).
- The three QUARK rows (314465, 314466, 314467) are **separate main entries** (homographs), not variants — each has distinct `entry_start` and `is_interior=0`.

---

### 5. Display form source — **Confirmed**

**Finding:**
- **Main rows**: Display form comes from the `<hw>` element in the entry's tagged text (e.g., `<hw>dictionary</hw>`, `<hw>Oxford</hw>`, `<hw>quark</hw>`).
- **Variant rows**: Display form comes from the `<bl>` (bold) element at the interior locator within the containing entry.

**Evidence:** Manual inspection of entry text at interior locators:
- **Oxford variants** (rows 267121–267135, 267140–267149): All point into the main Oxford entry (entry_start=31536732). The entry contains `<sub><bl>Oxford accent</bl>`, `<sub><bl>Oxford bags</bl>`, `<sub><bl>Oxford blue</bl>`, etc. Each variant row's locator targets one of these `<bl>` elements.
- **QUARKING** (row 314469, locator=0x023d87b6): Points into QUARK v. entry (entry_start=37586859). The bold form at that position begins with the legacy stress marker `&sm.`.
- **QUARK homograph 3** (row 314467, is_interior=0): This is a separate main entry, not a variant. Its `<hw>quark</hw>` has a cross-reference `var. <xr><x>quawk</x>...</xr></ve>` — the variant "quawk" is in a cross-reference, not at an interior locator.
- **OXFORDIST** (row 267140, is_interior=1): Points into OXFORDISM entry (entry_start=31541325). The entry contains `<sub><bl>Oxfordist</bl>`.

**Inferred from these examples:** The `<bl>` element beginning in the record at an interior locator is a candidate display form. The full locator census below identifies exceptions and a separate display path used by the original Word List.

---

### 6. Total counts — **Confirmed**

**Finding:**
- Total Word List rows: **473,257**
- Distinct referenced entry starts: **291,588**, including entry zero.

**Evidence:** A set of the `entry_start` column in the fresh `--rows` dump. The earlier 354,238 in `build/step1_stats.txt` counts consecutive runs of the same ID (`extract/step1_dump.c:393–398`), so an ID can be counted more than once.

---

### 7. Original wildcard characters — **Confirmed**

**Finding:** The original's Word Look-up accepts two wildcard characters:
- `*` (asterisk) → encoded as byte value **4** (matches zero or more characters in the collated primary key)
- `?` (question mark) → encoded as byte value **5** (matches exactly one character in the collated primary key)

**Wildcard compilation** (`FUN_1010_35f8` at `1010:35f8`, `word_list_search.c:468–539`):
- Input text is split into literal fragments separated by wildcards
- Each literal fragment is collated via `FUN_1020_4688` (same as exact search)
- Wildcard markers 4 (`*`) and 5 (`?`) are inserted into the pattern buffer
- Consecutive wildcards are normalized: `**` → single `*`; `*?` → `?` (consumes one char)

**Wildcard matching** (`matches_wildcards` at `1010:3b00`, `word_list_read.c:25–47`):
- Pattern is matched against the row's collated primary key (bytes ≥ 4)
- Byte 4 (`*`): matches zero or more key bytes (backtracking via `star`/`rescan`)
- Byte 5 (`?`): matches exactly one key byte
- Match succeeds if pattern exhausts or ends with lone `*`

**Evidence:**
- `word_list_search.c:524` — `wildcard = *source++ == '*' ? 4 : 5;`
- `word_list_read.c:30–46` — matching loop with byte 4/5 semantics
- Revision log 2026-12-09 entries for `1028:5bd0` (primary) and `1028:248c`–`1028:2b6e` (secondary)

**Note:** The new application's search (per plan) translates `?` and `*` to SQL `GLOB` on the folded `key` column. The original's matching is on the collated primary key (which includes secondary weights after the 0x03 separator), while the new design searches only the folded primary key. This difference should be recorded.

---

### 8. Pronunciation codes — **Confirmed**

**Finding:** The Step 1 prototype counted phonetics bytes in its row-based pronunciation scan. The raw pronunciation examples remain in the ignored `build/step1_ph.txt`. The complete unique-entry counts are in the [final Unicode IPA inventory](#final-unicode-ipa-inventory).

**Special codes noted in plan (Confirmed):**
- `R` (0x52): Optional r — appears as `(r)` in `<ph>` (e.g., `bE@(r)`, `"fA:D@(r)`)
- `X` (0x58): Sent as `&` (0x26) in phonetics font — see `&` occurrences
- `+` (0x2b): Dropped — appears as `+~` combinations

**Markup inside `<ph>`:** Parentheses for optional sounds `(r)`, commas separating alternatives (e.g., `<ph>kwO:Rk</ph>, <ph>kwA:Rk</ph>`), nested entities like `&omac.`, `&amac.`.

**Evidence:** `build/step1_ph.txt` (extracted from all entries during dump), post-processed with Python script.

---

## Next Steps

**Step 1 complete** — all 8 unknowns resolved.
**Step 2 complete** — all Word List rows resolve to an exported entry.

### Step 2 Summary

Built `extract/oed_dump.c` with the local `oed_data.c` (refactored):

- **Refactored enumerator**: `oed_enumerate_rows()` in `oed_data.c` shares the row loop logic. `oed_find_headword()` now uses it via a visitor wrapper; baseline tests (`test_lookup.sh`) pass unchanged.
- **Exposed `oed_entry_bounds()`** in header for locator → entry_start resolution.
- **`oed-dump OED2.DAT --rows`**: CSV with row, primary_key_hex, primary_key_string, secondary_hex, locator_word1, locator_word2, entry_start, is_interior. Output matches original `step1_dump` exactly (0 mismatches across 473,257 rows).
- **`oed-dump OED2.DAT --entries`**: Length-prefixed binary format (4-byte BE entry_start, 4-byte BE length, entry text). The extractor outputs 291,588 distinct entries.

### Entry coverage verification (2026-12-14)

**Confirmed.** Before the repair, comparing `--rows` with the entry IDs parsed from `--entries` found 291,583 of 291,588 referenced entries present. The five missing entries affected 151 of 473,257 Word List rows.

| Missing entry start | Word List rows affected | Main row locator-pair offset in `OED2.DAT` | Block where decoding failed |
| --- | ---: | --- | --- |
| `0x00000000` | 113 | `0x14602800` | Excluded by the dumper |
| `0x00358dab` | 1 | `0x14643ce0` | `0x17511000` |
| `0x01a9f3df` | 7 | `0x147d2828` | `0x1d6d9000` |
| `0x02832aac` | 2 | `0x148a2010`, `0x148a27f0` | `0x20fe1000` |
| `0x033a3281` | 28 | `0x149397c8` | `0x23ff1000` |

**Confirmed.** Locator zero resolves to entry range `[0x00000000, 0x00002095)`, and the portable reader returns 69,705 bytes for it. The former `entry_start != 0` check excluded it. The visitor now accepts main rows whose locator equals the entry start (`extract/oed_dump.c:94)). The locator table base is stored at `OED2.DAT@0x14`.

**Confirmed.** For each of the other four starts, the portable reader exhausts the Huffman stream while looking for the delimiter of the last record in the indicated block. The old decoder discarded the entry at this point. The reader now accepts stream exhaustion on the block's final record (`extract/oed_data.c:522`). All four entry ranges continue into the next block.

**Inferred.** At the end of a block the reader should accept the decoded tokens for the final record and continue in the following block. The recovered original code at `1020:1f9a` and `1020:241c` treats end of stream as a record terminator, and `1020:1ce4` advances across blocks. The original executable was not run for this check.

**Confirmed.** A fresh build of the repaired extractor produced all 291,588 referenced IDs exactly once, with nonempty payloads and no unreferenced IDs. The 473,257 Word List rows and all 291,583 previously exported payloads matched byte for byte. The five recovered payload lengths, in table order, were 69,705, 2,900, 11,864, 4,886 and 45,200 bytes. The baseline lookup tests passed. The verification dumps are under `build/entry-coverage/`.

### Builder input inventory (2026-12-14)

**Confirmed.** The builder's inventory pass found a complete `<hw>` in every exported entry, with 52 distinct entities in those first `<hw>` elements. The candidate `<bl>` elements in entries referenced by interior rows contain 61 distinct entities. Across those two sets, `extract/build_db.py` lists 52 direct mappings from the legacy tables (`1000:71e0`, `1000:43ac)) and reports 22 entities awaiting mapping or verification. The full inventory is in `build/entry-coverage/builder-inventory.json`.

**Confirmed.** The Word List collation descriptor at `OED2.DAT@0x145fe800` assigns digits `0` through `9` the primary bytes `0x60` through `0x69`. Letters use uppercase ASCII weights (`1020:4688`). Lowercasing the raw primary keys creates four collision groups in this dump, reducing 400,378 distinct keys to 400,374. The approved database design retains the original bytes, and `fold_search_key` emits weights in that same alphabet.

**Confirmed.** A probe of the original content blocks (`build/variant-record-probe.py`) located exactly one `<bl>` opener in the record at 150,338 of 150,340 distinct interior locators. The other two locators are `0x00000001` and `0x00000014` in entry zero, from Word List rows 288973 and 473251. The lookup payload from `oed_read_entry` joins records without their delimiters (`extract/oed_data.c:515–525`), so it cannot locate an opener by record number after dumping. The recovered original Word List display source calls the key decoder at `1020:2cba`, which uses inverse collation at `1020:4c40` (`word_index.c`, `word_list_read.c`, `word_collation.c` in the sibling checkout). Original application display comparisons remain pending.

**Confirmed.** Only three locator records contain both the opening and closing `<bl>` tags. For the other 150,335 records with an opener, a markup-based extractor would have to read beyond that record. A read-only inverse-collation probe produced a nonempty candidate spelling for every Word List row, including both records without an opener.

### Preliminary folding comparison (2026-12-14)

**Confirmed.** The comparison of simple first `<hw>` forms to the 320,435 main rows found 286,217 matches and 27,700 mismatches. It skipped 5,931 main rows whose first `<hw>` contains inline markup and 587 with unresolved entities. Of the mismatches, 15,856 occurred in entries referenced by more than one main row, where the first `<hw>` is only one candidate spelling. These counts use dump locators based on the table at `OED2.DAT@0x14602800`. Report: `build/entry-coverage/folding-inventory.json`.

**Confirmed.** SQLite exact searches distinguished every key in the four lowercasing collision groups. Seven representative `GLOB` patterns produced the same sets as a brute-force comparison over the 400,378 distinct raw keys. Wildcard lengths are measured in primary weights, so a ligature with two weights occupies two wildcard positions.

### Per-row Word List spelling comparison

**Confirmed.** The builder's `compare-rows` command restored a nonempty legacy spelling for all 473,257 rows using the Word List descriptor at `OED2.DAT@0x145fe800` and the recovered inverse collation at `1020:4c40`. It excluded the two qualifier bytes, converted known entities to Unicode, and compared the folded spelling against the stored primary bytes.

| Word List rows | Exact fold match | Fold mismatch | Unmapped entity |
| --- | ---: | ---: | ---: |
| Main | 313,171 | 6,300 | 964 |
| Interior | 151,837 | 835 | 150 |
| Total | 465,008 | 7,135 | 1,114 |

**Confirmed.** All 7,135 mismatches match exactly when folding stops before the first opening parenthesis without a closing parenthesis after it. The recovered original forward collation at `1020:4688` sends that suffix to the secondary weights. The current typed-input fold still includes the suffix's letters.

**Confirmed.** Word List rows 288973 and 473251, whose locator records lack a `<bl>` opener, both decoded and folded to their stored keys. The initial report at `build/entry-coverage/row-spelling-comparison.json` lists the original 23 unmapped entities and sample mismatch row numbers. The comparison used the CD data and recovered source.

### Off-screen DOSBox-X confirmation

**Confirmed.** The original Windows 3.1 application accepted `quark` in Word Look-up and opened the `quark n.` entry after two Enter presses. This exercises the Word Look-up path at `1018:28a5–28c7` and the entry handoff at `1018:2db3–2dc1`. DOSBox-X 2025.02.01 ran inside Colima on a private Xvfb display with container networking disabled. It used a copy of the Windows and OED folders and mounted the CD data read-only. The emulator-window captures and launch scripts are under `build/dosbox-confirmation/`.

### Word List entity recovery

**Confirmed.** Font inspection and off-screen Word List captures identified 22 of the 23 formerly unmapped names. Plantin OUP's original glyphs show yogh at symbol slot `0xf08a`, capital thorn at `0xf0de`, and insular g at `0xf0bc`. The style byte for `sur` raises the `r` glyph. The special remap at `1000:38fc` selects the Pi6OUP prescription sign and double vertical line for `recipe` and `trli`. The regular and bold font samples and off-screen Word List captures are under `build/entity-verification/`. Source addresses are `1000:71e0` for the entity table and `1008:3be6` for overstrike drawing.

**Confirmed.** The updated comparison (`build/entity-verification/comparison-22.json`) found 466,016 exact matches, 7,239 parenthetical-suffix differences and two rows with an unresolved entity. Excluding the suffix matches the stored key in all 7,239 cases. The two unresolved `breve` spellings are Word List rows 257024 and 425601.

**Confirmed.** In both affected spellings the raw `breve` token follows a lowercase `g`. Its formatter sequence is backspace plus byte `0x83` (`1000:71e0`, name at `1040:172c`). The Plantin OUP symbol font has a thorn-shaped glyph at `0xf083` and the recognizable breve at `0xf08f`, which the original uses for named vowel-and-breve overstrikes. Neither affected Word List capture shows a clear breve over the `g`.

**Inferred.** The CD spelling calls for Unicode combining breve (U+0306), giving `ğ`. The operator approved this display mapping so the builder renders the accent named in the data. This is a visible difference from the legacy Word List captures.

**Confirmed.** After adding the approved mapping, all 473,257 Word List rows decode without unmapped entities. The two `breve` rows fold to their stored keys. The full comparison (`build/entity-verification/comparison-23.json`) found 466,018 exact matches and 7,239 differences attributable to parenthetical suffixes. The entry-based inventory (`build/entity-verification/inventory-23.json`) also reports zero unmapped entities.

### Final folding and headword load

**Confirmed.** The typed-input fold now follows `1020:4688` by ignoring the suffix that starts at the first opening parenthesis with no closing parenthesis after it. Display spellings retain that suffix. All 320,435 main and 152,822 interior rows now match their original primary bytes (`build/entry-coverage/final-fold-comparison.json`).

**Confirmed.** Ten original Word List lookups ran inside the private DOSBox-X display. The captures include accented, capitalized, homograph, yogh, and parenthetical spellings. The list shows `PL` and `20/20` for rows 288973 and 473251, whose locator records lack `<bl>`. The Oxford lookup shows the parenthetical variant immediately after the main form. The breve sample has the previously approved Unicode display difference. The numbered targets and captures are under `build/entity-verification/`. The original Word List rendering path starts at `1020:2cba`.

**Confirmed.** The SQLite headword load contains 291,588 entries and 473,257 Word List rows, including 152,822 interior rows. SQLite integrity and foreign-key checks passed. A deterministic 1,000-entry sample matched the binary dump byte for byte. Twenty accented search pairs, twelve wildcard patterns, the three known quark locators, and the ten emulator targets passed the host checks. The headword build is at `build/sqlite/oed-headwords.db`. Pronunciation conversion is pending.

### Final Unicode IPA inventory

**Confirmed.** The repaired entry stream contains 152,418 `<ph>` elements across 131,130 entries. There are 160,458 entries without pronunciations and 14,920 with more than one. The full corpus has 62 distinct pronunciation bytes. The older row-based inventory above used a partial entry walk. The full scan includes 370 `st=ali` and 12 `st=obs` elements. No pronunciation body contains nested markup. The record formatter suppresses entity parsing in phonetic style at `1000:9fa0` and in the caller's `0x70` style branch.

**Confirmed.** The original Times New Roman Phonetics font (`TNRPHON.TTF`, `cmap@0x12c`, `glyf@0x6b0`) and the renderer at `1000:9fa0` establish the mapping in `extract/pronunciations.py`. The font's historical flat-topped glyph for `G` maps to modern `ɤ`. The rare `6` and `K` glyphs map to `ɐ` and `ʁ`. Both the colon-shaped `:` and triangular `;` map to `ː`. The 1,194 `+~` pairs become combining nasalization, preserving the original bytes in the `code` column. The renderer defines `X` as an alias for `&`, and the corpus contains no `X`. [Historical glyph comparison](https://itre.cis.upenn.edu/myl/ldc/tipaman.pdf#page=22)

**Confirmed.** Renderer-controlled `R` occurs 17,237 times. The database stores `(r)` in the display output, `r` in the rhotic form, and omission in the nonrhotic form. The 11,626 literal `(r)` sequences remain in all three outputs. The conversion also preserves the source punctuation in 18 spans with unmatched parentheses. The `context` column identifies an unambiguous part-of-speech or variant label in 80,279 rows. Other rows have a null context.

**Confirmed.** The IPA text character set includes separators (space, parentheses, hyphen and slash) and these phonetic characters: `abcdefhijklmnoprstuvwxyzæçðøŋœɐɑɒɔəɛɜɡɤɥɪɲʁʃʊʌʎʏʒˈˌː̃θ`. It preserves nasalized vowels, optional sounds and historical British transcription choices such as final `ɪ` in the dictionary example. The corpus includes sounds such as `ç`, `ʎ`, `ɥ`, `ɲ`, `ʁ`, `ʏ`, `ø` and `ɤ` that are outside common English pronunciation inventories. A speech consumer would need to handle these symbols and source punctuation. The database stores the transcription without an engine-specific version. [International Phonetic Alphabet chart](https://www.internationalphoneticassociation.org/content/ipa-chart)

**Confirmed.** Twenty entries were captured in the off-screen DOSBox-X session. The headword pronunciations in the dictionary, quark, thought and church captures correspond to the converted pronunciations with renderer-controlled `R` omitted. The captured pages did not establish the rendering of every rare glyph in its entry context. The original font supplied the glyph evidence for those codes. The captures and glyph sheet are in `build/ipa/` and `build/entity-verification/session/fresh/`. The full code and character counts are in `build/ipa/pronunciation-report.json`.

**Confirmed.** The completed database at `build/sqlite/oed.db` has one pronunciation row per original `<ph>`. The host verification suite checks the CD checksum, all pronunciation code strings and IPA conversions, SQLite integrity and references, 1,000 portable entry reads, 20 accent pairs and 12 wildcard patterns.

### Plain-text lookup formatting

**Confirmed.** The original entity renderer at `1000:71e0` emits quote-shaped characters for `&sm.` and `&smm.`. The derived definitions in the entry at locator `0x01c17469` start their spellings with `&sm.`; the next homograph at `0x01c175bd` also starts its headword with that entity. These entities occur at syllable boundaries, distinct from literal apostrophes in the markup.

**Confirmed.** The period immediately after the header at `0x01c17469` was left on its own line after the CLI removed the header. The CLI now drops that separator and standalone period fragments. It removes encoded stress markers from definition text and from spellings when their source markup identifies them, preserving IPA and literal apostrophes.

### Interior Word List passages

**Confirmed.** The original Word List orders the three interior `seal` rows before the `seal` entries. Selecting the first result opens `grey` at the compound passage. The original `joint` lookup likewise opens `Kelly` at the compound passage. The recovered original formatter finds the containing paragraph and maps the locator record into its rendered text at `1000:bfb8`, `1000:c28e`, and `1000:c4b4`. Local captures are under `build/entity-verification/session/fresh/`.

**Confirmed.** The new locator dump preserves half-open record boundaries within the flattened ASCII entry markup. All 150,340 distinct interior locators resolve to offsets, covering 152,822 Word List rows. Of these, 150,093 identify a bold label within a closed `<sub>` block. Another 245 identify a bold label with a following paragraph or label boundary. Locators `0x1` and `0x14` in entry zero lack a bold anchor. The CLI reports the passage as unavailable for those two locators.

**Confirmed.** Rows 194060–194061 (`joint`) and 350591–350593 (`seal`) target coordinated labels within `<sub>` blocks. The CLI shows the selected block and labels the containing entry. None of those five passages has a pronunciation element of its own. The CLI uses the source association between a label and a pronunciation within the passage to decide whether to show IPA.

### Remaining work for later steps:

The application can consume the verified SQLite data and the search folding rules in the [extractor README](../extract/README.md).

### DOSBox-X comparison for and

**Confirmed.** The original Word List shows nine consecutive matching rows (10551–10559). The typed lookup initially selects row 10551, displayed as `and-`, and opening it shows the `angetness` entry. The CLI moves exact `and` spellings ahead of the affixed spellings. The original expands the row qualifier bytes at `1010:83ce`. The rows at 10553 and 10554 display as `and prep` and `and conj 1`, respectively. Both open the same entry at locator `0x001226ff` with identical entry panes.

**Confirmed.** The SQLite build now retains both qualifier bytes for every Word List row. The CLI expands them with the grammar, homograph, and marker rules from `1010:83ce`. For `and`, the first row displays the shared body and the second row keeps its own label with a reference to the first result. The shared-entry check uses the entry ID, so distinct interior passages still render independently.

**Confirmed.** At locator `0x001226ff`, four pronunciation spans belong to the headword group. The original shows `famil.` before the two reduced forms. The CLI now displays the four headword forms and labels both reduced forms `famil.`. A fifth span at decoded byte offset `0x081d` remains in the etymology markup and the pronunciation table as sequence 4.

**Confirmed.** The shared entry at `0x001226ff` starts its forms block at decoded byte offset `0x0099`, its etymology at `0x0248`, and its first quotation group at `0x09b7`. The original displays these sections in context. The CLI displays them on request with `--forms`, `--etymology`, and `--quotations`. The quotation option displays all 197 quotations for this entry, and the etymology option displays the pronunciation at `0x081d` inline.

**Confirmed.** The original displays a dagger in the `angetness` pane. Its entry at `0x0012a55f` starts with `<e st=obs>`. The original status formatter at `1000:adc8` selects the dagger for that attribute, and the CLI now shows it in the heading. The entity formatter at `1000:71e0` uses `o` with Plantin OUP symbol slot `0xf0a5` for `ohook` and `a` with `0xf08f` for `abreve`. Inspection of the original font shows a hook below and a breve above. The CLI renders them as `ǫ` and `ă`. Their first occurrences in the prefix at `0x0012380f` and first suffix at `0x0012386c` are at decoded offsets `0x011d` and `0x01fd`, respectively.

The evidence is retained locally under `build/entity-verification/`, including `and-word-list.png`, `and-first-entry.png`, and the separately selected preposition and conjunction captures.

### CD Word List order and lookup ranking

**Confirmed.** The original Word List positions the selection through `1010:1a9a` and reads successive rows through `1010:2a4a` and `1020:2cba`. In the saved DOSBox-X captures for `and`, `joint`, and `seal`, the highlighted row is the first CD row matching the term. In the local database those match ranges are 10551–10559, 194060–194065, and 350591–350601. The `and` range begins with `and-` in `angetness`. The `joint` range begins with passages in `Kelly` and `seam`, followed by the four headword rows. The `seal` range begins with passages in `grey`, `ribbon`, and `ringed`, followed by the eight headword rows. The corresponding captures are `and-word-list.png`, `session/fresh/v-joint.png`, and `session/fresh/v-seal.png` under `build/entity-verification/`.

**Confirmed.** The CLI option `--word-list-order` returns the matching rows in ascending CD index order for exact and wildcard lookups. The default CLI ranking still groups headword entries first, prioritizes exact spellings within each group, and uses CD row order to break ties. Tests pin the complete sequence for all three lookups in both modes.

### Clean rebuild verification (2026-12-15)

**Confirmed.** A fresh archive of commit `d8c8e87` rebuilt the database from `OED2.DAT`. The timed `sh extract/test_db.sh` run took 50.69 seconds including verification. The database is 682,442,752 bytes and contains 291,588 entries, 473,257 Word List rows and qualifier records, 150,340 distinct interior locator records, and 152,418 pronunciations. Every entry is referenced by the Word List. The test suite checked the CD checksum, SQLite integrity and references, every pronunciation, 1,000 entry reads, twelve wildcard patterns, twenty accent pairs, and both result orders. The portable reader test and Python lookup and folding tests also passed in the archived checkout.

**Confirmed.** Word List rows 288973 and 473251 still resolve to the containing entry at `0x00000000`. Their locators `0x00000001` and `0x00000014` have no bold passage anchor. The CLI reported “Passage unavailable” at both locators in the rebuilt database.

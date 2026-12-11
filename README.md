# OED modernization

Work toward a modern replacement for the Windows 3.1 Oxford English Dictionary application, using what the reverse-engineering project established about the program and its CD data.

The analysis of the original, the Win16 rebuild, and the portable CD reader are in the sibling repository `../reverse-engineering/`. None of that code has been copied here.

## Status (2026-12-11)

Planning only. Nothing is built.

- `docs/PLAN-sqlite-headwords.md`: plan to extract the dictionary from `OED2.DAT` into a SQLite database for headword look-up.

Decisions so far:

- Headword look-up only, by complete word or with wildcards. No query language and no full-text search.
- Accents are optional in what the user types.
- Variant spellings are included and point to their main entry. How a variant's displayed spelling is obtained still needs analysis.
- Pronunciation is stored as standard Unicode IPA. A speech-engine-specific form is left for later.

## Data

The dictionary text belongs to Oxford University Press. Any extracted database is a local derived copy, written under `build/`, which is excluded from version control.

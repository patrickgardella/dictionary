# OED modernization

Work toward a modern replacement for the Windows 3.1 Oxford English Dictionary application, using what the reverse-engineering project established about the program and its CD data.

The analysis of the original and the Win16 rebuild are in `../reverse-engineering/`. The portable CD reader, lookup CLI, and lookup test have been copied into [`extract/`](extract/README.md) for local development.

## Status (2026-12-14)

The local SQLite build at `build/sqlite/oed.db` contains 291,588 entries, 473,257 Word List rows, and 152,418 Unicode IPA pronunciations. See the [extractor README](extract/README.md) for the build and verification commands.

Run `python3 -B extract/lookup.py barque` for a local lookup.

- `docs/PLAN-sqlite-headwords.md`: plan to extract the dictionary from `OED2.DAT` into a SQLite database for headword look-up.
- `docs/CD-FORMAT-FINDINGS.md`: record for findings about the CD format and the original application.

Decisions so far:

- Headword look-up only, by complete word or with wildcards. No query language and no full-text search.
- Accents are optional in what the user types.
- Variant spellings are decoded from the Word List keys and point to their containing entries.
- Pronunciation is stored as standard Unicode IPA. A speech-engine-specific form is left for later.

## Data

The dictionary text belongs to Oxford University Press. Any extracted database is a local derived copy, written under `build/`, which is excluded from version control.

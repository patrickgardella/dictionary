# OED modernization

Run `make install` with an existing local database, then launch `oed`. [Build and install the terminal reader on Linux or macOS](tui/INSTALL.md).

Work toward a modern replacement for the Windows 3.1 Oxford English Dictionary application, using what the reverse-engineering project established about the program and its CD data.

The analysis of the original and the Win16 rebuild are in `../reverse-engineering/`. The portable CD reader, lookup CLI, and lookup test have been copied into [`extract/`](extract/README.md) for local development.

## Status (2026-12-15)

The local SQLite build at `build/sqlite/oed.db` contains 291,588 entries, 473,257 Word List rows, and 152,418 Unicode IPA pronunciations. See the [extractor README](extract/README.md) for the build and verification commands.

The SQLite lookup CLI is complete for testing. Run `python3 -B extract/lookup.py barque` for a local lookup.

## Delivery order

1. **Complete** — [SQLite database and testing CLI](docs/PLAN-sqlite-headwords.md). Keep the CLI as a reference for later clients.
2. **Ready for review** — [Run the Rust terminal reader](tui/README.md) for interactive headword lookup and entry display. See the [TUI plan](docs/PLAN-rust-tui.md).
3. **Later** — Modern application. Review the TUI with the operator before starting this phase.

See [CD format findings](docs/CD-FORMAT-FINDINGS.md) for evidence and known limitations.

Decisions so far:

- Headword look-up only, by complete word or with wildcards. No query language and no full-text search.
- Accents are optional in what the user types.
- Variant spellings are decoded from the Word List keys and point to their containing entries.
- Pronunciation is stored as standard Unicode IPA. A speech-engine-specific form is left for later.

## Data

The dictionary text belongs to Oxford University Press. Development databases stay under the ignored `build/` directory. `make install` copies the database into the user data directory. `make install-dev` links it to the checkout instead.

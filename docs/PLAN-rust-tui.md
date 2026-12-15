# Rust terminal interface for dictionary lookup

Status 2026-12-15 — [First Rust TUI build](../tui/README.md) ready for operator review. The modern application remains a later phase.

The synthetic host tests passed. A local comparison matched ordered IDs for 14 queries in both orders and the CLI text for 108 result displays across the default and expanded views. A pseudo-terminal smoke test covered navigation, resize, replacement searches, and shell restoration. No new emulator comparison was made.

A reader should be able to look up a word, choose among matches, read a long entry, and return to the same result list for another selection without restarting the program.

## Layout decision

Use split panes with search results on the left and the selected entry on the right. When the terminal is too narrow to read both panes, switch to separate results and entry screens. Preserve the query, selection, and reading position when resizing.

## 1. Review the interaction

Review the working build with a single match, several homographs, a variant, and a narrow terminal. The operator confirmed automatic reading for a single match and keyboard preview for multiple matches.

Approved interaction

- Submit a headword or pattern from a search field. Keep it editable after a miss.
- Move through labeled results with the arrow keys. Update the right pane as the selection moves. Enter focuses the entry or opens it on a narrow terminal. Page Up and Page Down scroll it. Escape returns focus to the results without losing the selection or scroll position.
- Open a single match automatically. Start with the CLI's default content and ranking. Include independent controls for forms, etymology, quotations, and original Word List order in the first release. See the [key bindings](../tui/README.md#display-controls).

Keep the [agreed search scope](../README.md) throughout. Full-text search, a query language, audio, and the modern application's design remain outside this phase.

## 2. Implement and verify lookup in Rust

Create a Cargo project under `tui/`. Keep SQLite access and entry interpretation separate from terminal drawing and input so they can be tested independently. Use the [Python CLI](../extract/lookup.py) as a test reference. Read the existing database directly without parsing CLI output at runtime.

- Open `build/sqlite/oed.db` read-only. Explain how to locate or [build the database](../extract/README.md) if it is missing or incompatible. Never create an empty database on a failed open.
- Match the CLI's trimmed NFC input, accent folding, ligatures, digit weights, and separator handling. Reject empty folded keys. Bind exact keys with equality and folded patterns with SQLite `GLOB` for `?` and `*`.
- Rank main rows before interior rows, then exact spellings first within each group, then Word List row number. Preserve distinct rows and qualifiers even when they share an entry.
- Fetch result metadata in batches and load markup on selection. Measure broad patterns such as `*ology` and `*` on the local build. Keep navigation responsive and all matches reachable.

## 3. Render the selected result

- Follow the [CLI display rules](../extract/README.md) for headwords, usage labels, obsolete marks, Unicode IPA, senses, and unambiguous variant references. Keep unknown entities visible. Treat entry text as data and prevent terminal control sequences from executing.
- Resolve interior hits by entry ID and locator using the stored byte ranges. Show the matched passage with its containing headword and only explicitly associated IPA. For the [two known missing anchors](PLAN-sqlite-headwords.md), report that the passage is unavailable. Never substitute an unrelated definition.
- Wrap by terminal cell width, preserve combining marks, and reflow on resize. Restore the terminal on quit, error, or panic.

## 4. Acceptance and handoff

1. Run Cargo tests with synthetic fixtures for search, rendering, and keyboard navigation without the CD or emulator. Cover empty input, misses, missing databases, long entries, resizing, and recovery after errors.
2. Compare ordered row IDs, selected passages, and visible content with the CLI on the same local database. Include `dictionary`, `Oxford`, `quark`, `café` and `cafe`, `qu?rk`, `quar*`, `*ology`, and both missing anchors. Check accent variants for equal match sets while allowing exact-spelling ranking to differ.
3. Exercise repeated searches, scrolling, back navigation, and exit in a real terminal. Document build, run, controls, tests, and known differences in `tui/README.md`. Keep dictionary-derived fixtures and captures under ignored `build/` and local only.
4. Review the working TUI and discrepancies with the operator before moving to the modern application. CLI agreement alone establishes parity with the CLI. For claims about the original, follow the [existing comparison rules](PLAN-sqlite-headwords.md#rules-that-still-apply) and record unverified behavior explicitly.

# OED terminal reader

Run from the repository root with a current stable Rust toolchain and the [local SQLite build](../extract/README.md).

```sh
cargo run --release --locked --manifest-path tui/Cargo.toml
```

The default path is `build/sqlite/oed.db` in the checkout used to compile the binary. To use a different build, append `-- --database PATH` to the command. The reader opens the database read-only and requires the current row labels, locator ranges, and pronunciation tables. No Python process, CD, or emulator is needed to read entries.

## Reading

Type a headword and press Enter. Accents are optional. Use `?` for one search weight or `*` for any number. Try `quark`, `qu?rk`, or `*ology`.

At 76 columns or wider, selecting a result previews its entry on the right. At smaller widths, Enter switches from the list to the entry. A single match goes straight to reading. Resizing reflows the text around the current reading position.

| Focus | Keys |
| --- | --- |
| Search | Left/Right, Home/End, Backspace/Delete to edit. Ctrl-U clears. Enter submits. |
| Results | Up/Down selects. Enter reads. Esc edits the query. |
| Entry | Up/Down scrolls. Esc returns to results. |
| Results or entry | Page Up/Down moves by page. Home/End jumps. `/` starts a fresh query. `q` quits. |
| Anywhere | Ctrl-C quits. |

Results use the CLI's default ranking and sections. Each row opens independently, including rows sharing an entry. The list uses stored spellings, which can include legacy stress marks. The reader resolves these from the selected entry. Two interior rows lack passage anchors and show an unavailable message. Forms, etymology, quotations, and original-order controls remain available through the [testing CLI](../extract/README.md).

## Verification

From this directory, run the synthetic suite without any dictionary files, then the optional local comparison with the default database and Python 3.

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --release --test local -- --ignored --nocapture
```

The local checks compare ordered row IDs and sampled entry text with the Python CLI, including both missing anchors. They also time a full wildcard scan. Entry text stays in memory. These checks do not establish original Windows display parity.

For a terminal smoke test, search for `quark`, select another row, press Enter, narrow the terminal and return with Esc. Widen it again, search for `and`, and page down in the entry. Start a `*` search and promptly replace it with `dictionary`. Quit and check that the shell echoes input normally.

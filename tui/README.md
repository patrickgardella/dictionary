# OED terminal reader

Run from the repository root with a current stable Rust toolchain and the [local SQLite build](../extract/README.md).

```sh
cargo run --release --locked --manifest-path tui/Cargo.toml
```

The default path is `build/sqlite/oed.db` in the checkout used to compile the binary. To use a different build, append `-- --database PATH` to the command. The reader opens the database read-only and requires the current row labels, locator ranges, and pronunciation tables. No Python process, CD, or emulator is needed to read entries.

## Reading

Type a headword and press Enter. Accents are optional. Use `?` for one search weight or `*` for any number. Try `quark`, `qu?rk`, or `*ology`.

At 76 columns or wider, selecting a result previews its entry on the right. At smaller widths, Enter switches from the list to the entry. A single match goes straight to reading. Resizing reflows the text around the current reading position.

Click a result to read it or click a numbered reference such as `[1]` to follow it. Esc returns to the previous view. The wheel moves one result or three lines at a time in the pane under the pointer. Mouse support requires a terminal that forwards mouse events. Drag across visible text in either pane to highlight it. Release to copy automatically, or double-click a word in the entry. Esc clears the highlight. The selection stays in the pane where the drag started. The reader removes quotation bars and numbered link markers and joins wrapped lines.

Copy uses the desktop clipboard on macOS, Windows and Linux. Linux needs X11, XWayland or a Wayland compositor with data-control support. Keep the reader running until you paste on Linux. A remote session uses the host clipboard if available. If copying fails, the reader displays a notice and lookup remains available.

| Focus | Keys |
| --- | --- |
| Search | Left/Right, Home/End, Backspace/Delete to edit. Ctrl-U clears. Enter submits. |
| Results | Up/Down selects. Enter reads. Esc edits the query. |
| Entry | Up/Down scrolls. Esc returns to results. |
| Results or entry | Page Up/Down moves by page. Home/End jumps. `/` starts a fresh query. `q` quits. |
| Anywhere | Ctrl-C quits. |

## Cross-references

Open `sunbeam` and press Tab until the numbered reference to `ray` is selected. Tab selects a reference directly from the results or entry pane. Shift-Tab cycles backward. If your terminal intercepts Tab, use `]` and `[` instead. You can also press `1` through `9` to select a numbered reference outside the search field. Enter opens the selected reference. Esc returns to your previous entry and reading position. The reader keeps up to 32 previous views.

The reader uses the cited part of speech and homograph number to identify a headword. It searches for the word when it cannot identify a unique target. For a resolved entry it scrolls to the cited sense when the label matches. The reference in `sunbeam` specifies `ray` noun 1, sense 1a, although the related phrase appears in 1e.

Try `e` and Shift-Q on `sunbeam` to review etymology and quotations together. The Derivatives heading separates related forms from the final numbered sense.

## Display controls

Use these keys in the results or entry pane. A highlighted plus sign marks each enabled option. Settings apply to subsequent searches until you quit. The search field treats these keys as text.

| Key | Toggle |
| --- | --- |
| `f` | Dated spelling forms |
| `e` | Etymology, including inline IPA |
| `Q` (Shift-Q) | Quotations alongside their senses. Lowercase `q` quits. |
| `o` | Original Word List order. Press again to restore ranked order. |

Sub-entries use compact labels such as `1a.`, `1b.`, and `1c.` so each line identifies its parent sense. The testing CLI retains `1. a.` style labels.

Etymology and quotations open automatically at 100 columns by 28 rows or larger. Shrinking below either threshold hides them. Once you toggle a section manually, that choice overrides resizing for the rest of the session. Cited forms in etymologies appear in angle quotes with bold yellow highlighting. Forms start hidden and ranking follows the CLI. Changing order keeps the same row selected. Changing content returns to the top of the entry. Each row opens independently, including rows sharing an entry. The list uses stored spellings, which can include legacy stress marks. The reader resolves these from the selected entry. Two interior rows lack passage anchors and show an unavailable message.

## Verification

From this directory, run the synthetic suite without any dictionary files, then the optional local comparison with the default database and Python 3.

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --release --test local -- --ignored --nocapture
```

The local checks compare ordered row IDs and sampled entry text with the Python CLI in both default and original order, including all optional sections in the original-order pass and both missing anchors. They also time a full wildcard scan. Entry text stays in memory. These checks do not establish original Windows display parity.

For a terminal smoke test, search for `quark`, select another row, press Enter, narrow the terminal and return with Esc. Widen it again, search for `and`, and page down in the entry. Toggle `f`, `e`, and `Q` independently and together. Switch order with `o` and verify the selection stays on the same row. Start a `*` search and promptly replace it with `dictionary`. Quit and check that the shell echoes input normally.

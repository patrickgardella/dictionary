#!/bin/sh
set -eu

cd "$(dirname "$0")"
disc=${1:-"$HOME/projects/dosbox/d-drive/OED2.DAT"}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

${CC:-cc} -std=c11 -Wall -Wextra -Wpedantic -Werror oed_lookup.c oed_data.c -o "$tmp/oed-lookup"
"$tmp/oed-lookup" "$disc" dictionary > "$tmp/entry"
"$tmp/oed-lookup" "$disc" --list quark > "$tmp/rows"
"$tmp/oed-lookup" "$disc" Quark 3 > "$tmp/variant"
"$tmp/oed-lookup" "$disc" Oxford > "$tmp/first"
"$tmp/oed-lookup" "$disc" Oxford 2 > "$tmp/second"
"$tmp/oed-lookup" "$disc" A > "$tmp/cross-block"

python3 - "$tmp" <<'PY'
import sys
from pathlib import Path

tmp = Path(sys.argv[1])
entry = (tmp / 'entry').read_bytes().rstrip(b'\n')
assert entry.startswith(b'<e><hg><hw>dictionary</hw>'), entry[:80]
assert entry.endswith(b'</e>'), entry[-80:]
assert len(entry) == 16236, len(entry)
assert (tmp / 'rows').read_text().splitlines() == [
    '1\t314465\t0x023d87de', '2\t314466\t0x023d87ab', '3\t314467\t0x023d89f3',
]
assert (tmp / 'second').read_bytes().startswith(b'<e><hg><hw>Oxford</hw>')
assert (tmp / 'first').read_bytes() == (tmp / 'second').read_bytes()
variant = (tmp / 'variant').read_bytes().rstrip(b'\n')
assert variant.startswith(b'<ve><hg><hw>quark</hw>') and variant.endswith(b'</ve>')
cross_block = (tmp / 'cross-block').read_bytes().rstrip(b'\n')
assert len(cross_block) == 69705 and cross_block.startswith(b'<e><hg><hw>A</hw>')
assert cross_block.endswith(b'</e>')
PY

if "$tmp/oed-lookup" "$disc" qqqqqqqqqqq > "$tmp/missing" 2> "$tmp/error"; then
    echo 'Expected the missing headword to fail' >&2
    exit 1
fi
test ! -s "$tmp/missing"
grep -q 'Headword occurrence not found' "$tmp/error"

printf 'Verified entry extraction, variant and occurrence selection, cross-block reads, locator listing, and missing headwords.\n'

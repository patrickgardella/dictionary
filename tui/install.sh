#!/bin/sh
# Run from the repository root, as the user who will read the dictionary.
set -eu
db="${OED_DB_SOURCE:-$PWD/build/sqlite/oed.db}"
case "$db" in /*) ;; *) db="$PWD/$db" ;; esac
if [ ! -s "$db" ] || [ ! -r "$db" ]; then
    echo "Missing or unreadable $db. See extract/README.md." >&2
    exit 1
fi

bin=${BINDIR:-"$HOME/.local/bin"}
case "$(uname -s)" in
    Darwin)
        data="$HOME/Library/Application Support/oed-tui"
        ;;
    Linux)
        data="${XDG_DATA_HOME:-$HOME/.local/share}/oed-tui"
        ;;
    *) echo "Supported systems are Linux and macOS." >&2; exit 1 ;;
esac

dest="$data/oed.db"
mkdir -p "$data"
if [ -L "$dest" ] && ! [ "$dest" -ef "$db" ]; then
    echo "Different or broken link at $dest. See tui/INSTALL.md." >&2
    exit 1
fi
if [ "${1:-copy}" = link ]; then
    if [ ! -L "$dest" ]; then
        if [ -e "$dest" ]; then
            echo "Refusing to replace $dest with a link." >&2
            exit 1
        fi
        ln -s "$db" "$dest"
    fi
elif [ -L "$dest" ] || [ ! -e "$dest" ]; then
    # Stage beside the destination so a failed copy leaves any link intact.
    tmp=$(mktemp "$data/.oed.db.XXXXXX")
    trap 'rm -f "$tmp"' EXIT
    cat "$db" > "$tmp"
    mv -f "$tmp" "$dest"
    trap - EXIT
elif [ ! -f "$dest" ] || ! cmp -s "$db" "$dest"; then
    echo "Existing database differs at $dest. Back it up and move it aside before replacing it." >&2
    exit 1
fi

mkdir -p "$bin"
install -m 755 tui/target/release/oed-tui "$bin/oed-tui"
install -m 755 tui/oed "$bin/oed"
printf 'Installed %s/oed\nDatabase: %s\n' "$bin" "$dest"

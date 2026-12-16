# Build and install the OED terminal reader

Build on each target machine from the repository root. This guide installs a terminal command named `oed`. It keeps the executable separate from the dictionary, so upgrading the program does not replace the database.

| Component | Linux, current user | macOS, local CLI |
| --- | --- | --- |
| Executable | `~/.local/bin/oed-tui` | `/usr/local/bin/oed-tui` |
| Launcher | `~/.local/bin/oed` | `/usr/local/bin/oed` |
| User data link | `$XDG_DATA_HOME/oed-tui/oed.db` (default `~/.local/share/oed-tui/oed.db`) | `~/Library/Application Support/oed-tui/oed.db` |
| Actual database | `build/sqlite/oed.db` in the local checkout | Same |

These locations follow the [Linux XDG conventions](https://specifications.freedesktop.org/basedir/latest/) and [Apple's Application Support guidance](https://developer.apple.com/library/archive/documentation/FileManagement/Conceptual/FileSystemProgrammingGuide/MacOSXDirectories/MacOSXDirectories.html). The macOS commands install a Unix terminal tool. There is no Finder application bundle. Only the macOS commands that install the two programs require administrator privileges. Each user needs a separate local data link.

## 1. Prepare the build machine

**Linux** — Install a C compiler, linker and build utilities. Choose the command for your distribution.

```sh
# Debian or Ubuntu
sudo apt-get update
sudo apt-get install build-essential pkg-config libwayland-dev curl ca-certificates

# Fedora
sudo dnf install gcc make pkgconf-pkg-config wayland-devel curl ca-certificates
```

**macOS** — Install Apple's Command Line Tools and complete the graphical installer. Skip installation if `xcode-select -p` already reports a working developer directory.

```sh
xcode-select --install
```

**Both** — Install [Rust using rustup](https://rust-lang.org/tools/install/) as your normal user. If rustup is installed, skip the first two commands.

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"
rustup update stable
rustc +stable -vV
```

Check the reported host architecture. Build separately for Linux and macOS and for Intel and ARM. On Apple Silicon, use a native terminal for an ARM build. On Linux, build on the intended distribution or check library compatibility on the target.

## 2. Create the executable

Run from the repository root. Cargo downloads dependencies on the first build. The explicit target directory makes the output path predictable.

```sh
cargo +stable build --release --locked --manifest-path tui/Cargo.toml --target-dir tui/target
file tui/target/release/oed-tui
tui/target/release/oed-tui --help
```

The executable is **`tui/target/release/oed-tui`**. It bundles SQLite. No SQLite server, Rust toolchain, Python, CD or emulator is required to run the built reader. Use a UTF-8 terminal with an IPA-capable font. For runtime libraries, check `ldd tui/target/release/oed-tui` on Linux or `otool -L tui/target/release/oed-tui` on macOS.

## 3. Connect the local dictionary

Use the current database, including row labels, passage ranges and pronunciations. If missing, follow the [extractor instructions](../extract/README.md) first. Building the data separately requires Python 3, a C compiler and local CD data.

The binary's default database path refers to the checkout where it was compiled. The launcher below supplies an explicit path so the command works from any directory. Keep the actual database under the ignored `build/` directory. The user data directory contains only a symbolic link. Moving the checkout or deleting the database breaks the link.

Run this block as the user who will read the dictionary. It leaves any existing destination in place.

```sh
case "$(uname -s)" in
  Linux) data="${XDG_DATA_HOME:-$HOME/.local/share}/oed-tui" ;;
  Darwin) data="$HOME/Library/Application Support/oed-tui" ;;
esac
test -r "$PWD/build/sqlite/oed.db" &&
  mkdir -p "$data" &&
  ln -s "$PWD/build/sqlite/oed.db" "$data/oed.db"
ls -l "$data/oed.db"
```

If the link already exists, inspect it before proceeding. To repair a stale link, remove only the symbolic link with `test -L "$data/oed.db" && unlink "$data/oed.db"` and repeat this step.

## 4. Install the command

Check for existing commands with `command -v oed` and `command -v oed-tui`. The install commands replace files of those names at the indicated destinations. Check ownership before replacing an unrelated program.

### Linux

```sh
mkdir -p "$HOME/.local/bin" build
install -m 755 tui/target/release/oed-tui "$HOME/.local/bin/oed-tui"
cat > build/oed-linux <<'SH'
#!/bin/sh
if [ "$#" -gt 0 ]; then exec "$HOME/.local/bin/oed-tui" "$@"; fi
exec "$HOME/.local/bin/oed-tui" --database "${XDG_DATA_HOME:-$HOME/.local/share}/oed-tui/oed.db"
SH
install -m 755 build/oed-linux "$HOME/.local/bin/oed"
export PATH="$HOME/.local/bin:$PATH"
```

If needed, add the export line to your login shell profile, such as `~/.profile` or `~/.zprofile`. Desktop copying needs an accessible X11 or XWayland session, or a Wayland compositor supporting data control. Without a clipboard, lookup still works.

### macOS

```sh
mkdir -p build
cat > build/oed-macos <<'SH'
#!/bin/sh
if [ "$#" -gt 0 ]; then exec /usr/local/bin/oed-tui "$@"; fi
exec /usr/local/bin/oed-tui --database "$HOME/Library/Application Support/oed-tui/oed.db"
SH
sudo mkdir -p /usr/local/bin
sudo install -m 755 tui/target/release/oed-tui /usr/local/bin/oed-tui
sudo install -m 755 build/oed-macos /usr/local/bin/oed
export PATH="/usr/local/bin:$PATH"
```

If needed, add the export line to `~/.zprofile`. The reader uses macOS system frameworks for clipboard access. Homebrew is optional.

## 5. Verify, update or remove

Open a new terminal and run these commands outside the checkout.

```sh
command -v oed
oed
```

Search for `sunbeam`, check that the entry opens, then press Ctrl-C to quit. If the database cannot open, inspect the link from step 3. To bypass the launcher, run `oed-tui --database "/absolute/path/to/oed.db"`. For keyboard and mouse controls see the [reader guide](README.md).

To upgrade, repeat steps 2 and 4. To uninstall, remove only the two installed programs and the data link listed in the table. On macOS use administrator privileges only for the programs. Removing the link leaves the database intact.

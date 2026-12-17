# Build and install the OED terminal reader

Build on each target machine from the repository root. This guide installs a terminal command named `oed`. It keeps the executable separate from the dictionary, so upgrading the program does not replace the database.

| Component | Linux, current user | macOS, current user |
| --- | --- | --- |
| Executable | `~/.local/bin/oed-tui` | `~/.local/bin/oed-tui` |
| Launcher | `~/.local/bin/oed` | `~/.local/bin/oed` |
| Installed database | `$XDG_DATA_HOME/oed-tui/oed.db` (default `~/.local/share/oed-tui/oed.db`) | `~/Library/Application Support/oed-tui/oed.db` |

These locations follow the [Linux XDG conventions](https://specifications.freedesktop.org/basedir/latest/) and [Apple's Application Support guidance](https://developer.apple.com/library/archive/documentation/FileManagement/Conceptual/FileSystemProgrammingGuide/MacOSXDirectories/MacOSXDirectories.html). The macOS commands install a Unix terminal tool. There is no Finder application bundle. Both platforms install the programs for the current user. Each user needs a separate local database.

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

## Quick install

After installing the prerequisites and [building the database](../extract/README.md), run from the repository root as your normal user. Check for existing programs named `oed` and `oed-tui` first. Installation replaces both at the destination.

```sh
make install
oed
```

Make builds the locked release, copies the database into your user data directory and installs both commands. The installer never invokes sudo. Both platforms default to `$HOME/.local/bin`. To override this, set `BINDIR` to a writable directory. Ensure the chosen directory is on your PATH.

The installed `oed` command works independently of the checkout. Allow space for one database copy (about 651 MiB). To use a local database already present elsewhere, run `make install OED_DB_SOURCE="/absolute/path/to/oed.db"`.

For development, use `make install-dev` to create a symbolic link instead. This requires keeping the checkout in place. Running `make install` later replaces a link to the same source with a standalone copy, leaving the source intact.

Repeat the installation command to upgrade. Identical copies are reused. A different database or stale link stops installation. Back up and move a different database aside before replacing it. See step 3 for link repair.

The remaining steps describe the manual alternative.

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

The binary's default database path refers to the checkout where it was compiled. The launcher below supplies an explicit path so the command works from any directory. The installed copy remains available after moving the checkout.

Run this block as the user who will read the dictionary. It leaves any existing destination in place.

```sh
case "$(uname -s)" in
  Linux) data="${XDG_DATA_HOME:-$HOME/.local/share}/oed-tui" ;;
  Darwin) data="$HOME/Library/Application Support/oed-tui" ;;
esac
test -r "$PWD/build/sqlite/oed.db" &&
  mkdir -p "$data" &&
  test ! -e "$data/oed.db" && test ! -L "$data/oed.db" &&
  install -m 600 "$PWD/build/sqlite/oed.db" "$data/oed.db"
ls -l "$data/oed.db"
```

If a development link already exists, inspect it before proceeding. To repair a stale link, remove only the symbolic link with `test -L "$data/oed.db" && unlink "$data/oed.db"` and repeat this step.

## 4. Install the command

Check for existing commands with `command -v oed` and `command -v oed-tui`. The install commands replace files of those names at the indicated destinations. Check ownership before replacing an unrelated program.

On Linux and macOS, install both programs side by side.

```sh
mkdir -p "$HOME/.local/bin"
install -m 755 tui/target/release/oed-tui "$HOME/.local/bin/oed-tui"
install -m 755 tui/oed "$HOME/.local/bin/oed"
export PATH="$HOME/.local/bin:$PATH"
```

If needed, add the export line to your shell profile, such as `~/.zprofile` or `~/.profile`. macOS uses system frameworks for clipboard access. Linux desktop copying requires X11, XWayland or a Wayland compositor supporting data control.

## 5. Verify, update or remove

Open a new terminal and run these commands outside the checkout.

```sh
command -v oed
oed
```

Search for `sunbeam`, check that the entry opens, then press Ctrl-C to quit. If the database cannot open, inspect the file from step 3. To bypass the launcher, run `oed-tui --database "/absolute/path/to/oed.db"`. For keyboard and mouse controls see the [reader guide](README.md).

To upgrade, repeat steps 2 and 4. To uninstall, remove only the two installed programs listed in the table. Keep the installed database unless you also intend to remove that copy.

#!/usr/bin/env bash
#
# Update an installed BitUI to the latest commit, in one command:
#
#   curl -fsSL https://raw.githubusercontent.com/gut-engel/BitUI/main/scripts/update.sh | bash
#
# or, once BitUI is installed, simply:
#
#   bitui-update
#
# It finds the checkout BitUI was built from, fast-forwards it, rebuilds
# and reinstalls over the top. Nothing is reconfigured: the login
# manager, the PAM service and the wallpapers are left exactly as they
# are, because an update is not an install and should not quietly change
# how the machine logs in.
#
# Same two habits as bootstrap.sh, for the same reason: --dry-run prints
# every command and changes nothing, and everything that touches the
# machine goes through one function.
set -euo pipefail

REPO_URL="${BITUI_REPO:-https://github.com/gut-engel/BitUI}"
REF="${BITUI_REF:-}"
SRC_DIR="${BITUI_SRC:-}"
PREFIX="${PREFIX:-}"
DRY_RUN=0
ASSUME_YES=0
SKIP_TESTS=0
WITH_WALLPAPERS=0

bold=$'\033[1m'; yellow=$'\033[33m'; red=$'\033[31m'; plain=$'\033[0m'
say()  { printf '%s%s%s\n' "$bold" "$*" "$plain"; }
note() { printf '  %s\n' "$*"; }
warn() { printf '%s  %s%s\n' "$yellow" "$*" "$plain"; }
die()  { printf '%s%s%s\n' "$red" "$*" "$plain" >&2; exit 1; }

usage() {
  cat <<'USAGE'
Usage: update.sh [options]

  --ref REF          update to this branch or tag instead of the one
                     the checkout is already on.
  --prefix DIR       install under DIR. Default: wherever the installed
                     bitui-compositor already lives.
  --src DIR          the BitUI checkout to update.
  --wallpapers       also fetch any wallpapers that are missing. Off by
                     default: they are hundreds of megabytes and they do
                     not change when the code does.
  --skip-tests       do not run the test suite before installing.
  --dry-run          print what would happen; change nothing.
  --yes              do not ask for confirmation.
  --help             this.

Environment: BITUI_REPO, BITUI_REF, BITUI_SRC, PREFIX.
USAGE
}

while (( $# )); do
  case "$1" in
    --ref) REF="${2:?--ref needs a branch or tag}"; shift ;;
    --prefix) PREFIX="${2:?--prefix needs a directory}"; shift ;;
    --src) SRC_DIR="${2:?--src needs a directory}"; shift ;;
    --wallpapers) WITH_WALLPAPERS=1 ;;
    --skip-tests) SKIP_TESTS=1 ;;
    --dry-run) DRY_RUN=1 ;;
    --yes) ASSUME_YES=1 ;;
    --help|-h) usage; exit 0 ;;
    *) usage >&2; die "unknown option: $1" ;;
  esac
  shift
done

# Everything that changes the machine goes through here, so the blast
# radius of this script is one function long.
run() {
  if (( DRY_RUN )); then
    printf '  would run: %s\n' "$*"
    return 0
  fi
  "$@"
}

confirm() {
  (( ASSUME_YES )) && return 0
  local answer
  # From the terminal, not stdin: piped into bash, stdin is the script.
  if [[ -r /dev/tty ]]; then
    read -r -p "$1 [y/N] " answer </dev/tty
  elif [[ -t 0 ]]; then
    read -r -p "$1 [y/N] " answer
  else
    echo "$1 [y/N] (no terminal to ask on, assuming no)" >&2
    return 1
  fi
  [[ "$answer" == [yY] || "$answer" == [yY][eE][sS] ]]
}

# --- where BitUI is installed ---------------------------------------------
#
# Asked of the system rather than assumed. The binaries go in
# $PREFIX/bin, so the installed compositor's own grandparent directory
# names the prefix — which means an update lands where the install did,
# including an install into ~/.local that never needed root.
if [[ -z "$PREFIX" ]]; then
  installed=$(command -v bitui-compositor 2>/dev/null || true)
  if [[ -n "$installed" ]]; then
    PREFIX=$(dirname "$(dirname "$(readlink -f "$installed")")")
    note "BitUI is installed under $PREFIX"
  else
    PREFIX=/usr/local
    warn "no installed bitui-compositor found; assuming $PREFIX"
  fi
fi

# --- the checkout to update -----------------------------------------------
#
# Three places, in order of how much they are worth trusting: what the
# user said, the checkout this very script is sitting in, and the one
# bootstrap.sh clones into.
if [[ -z "$SRC_DIR" ]]; then
  here=""
  # $BASH_SOURCE is the script's path when run from a file, and
  # something useless like /dev/fd/63 when piped from curl. Resolving it
  # and checking for a .git is what tells the two apart.
  if [[ -n "${BASH_SOURCE[0]:-}" && -f "${BASH_SOURCE[0]}" ]]; then
    here=$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/.." 2>/dev/null && pwd || true)
  fi
  if [[ -n "$here" && -d "$here/.git" && -f "$here/scripts/install.sh" ]]; then
    SRC_DIR="$here"
  else
    SRC_DIR="$HOME/.local/src/BitUI"
  fi
fi

say "Updating BitUI"
note "source  $SRC_DIR"
note "prefix  $PREFIX"

if [[ ! -d "$SRC_DIR/.git" ]]; then
  # Nothing to update from. Cloning is the right answer rather than an
  # error: this is also what happens when the one-liner is run on a
  # machine where BitUI was installed from a tarball or by a package.
  warn "no checkout at $SRC_DIR"
  confirm "Clone $REPO_URL into $SRC_DIR?" || die "nothing to update from."
  run mkdir -p "$(dirname "$SRC_DIR")"
  run git clone "$REPO_URL" "$SRC_DIR"
fi

cd "$SRC_DIR"

# Refuse to throw away work. Someone updating a checkout they have been
# editing should be told, not silently reset.
if [[ -n "$(git status --porcelain 2>/dev/null)" ]]; then
  warn "$SRC_DIR has uncommitted changes:"
  git status --short | sed 's/^/    /'
  confirm "Update anyway? Your changes are kept, and the merge may fail." \
    || die "stopped with the checkout untouched."
fi

before=$(git rev-parse HEAD)
branch="${REF:-$(git rev-parse --abbrev-ref HEAD)}"
[[ "$branch" == "HEAD" ]] && branch=main

say "Fetching $branch"
run git fetch --quiet origin "$branch" 2>/dev/null \
  || run git fetch --quiet "$REPO_URL" "$branch" \
  || die "could not reach $REPO_URL."

# Fast-forward only. A merge commit made by an update script, in a
# checkout nobody is watching, is how a machine ends up building
# something that exists nowhere else.
if ! run git merge --ff-only FETCH_HEAD; then
  die "cannot fast-forward $SRC_DIR to $branch. Sort the checkout out by hand."
fi

after=$(git rev-parse HEAD)
if [[ "$before" == "$after" ]] && (( ! DRY_RUN )); then
  say "Already up to date"
  note "$(git log --oneline -1)"
  exit 0
fi

say "What changed"
git --no-pager log --oneline "$before..$after" 2>/dev/null | sed 's/^/  /' || true

# --- rebuild and reinstall ------------------------------------------------

say "Building"
run cargo build --release --workspace || die "the build failed; nothing was installed."

install_args=(--no-build --yes --prefix "$PREFIX")
(( SKIP_TESTS )) && install_args+=(--skip-tests)
# The wallpapers are hundreds of megabytes and do not change when the
# code does, so an update leaves them alone unless asked.
(( WITH_WALLPAPERS )) || install_args+=(--no-wallpapers)

say "Installing"
run bash scripts/install.sh "${install_args[@]}" || die "the install failed."

say "Updated"
note "$(git log --oneline -1)"
note "Log out and back in to run the new compositor."
note "From a TTY: pkill bitui-compositor, then start it again."

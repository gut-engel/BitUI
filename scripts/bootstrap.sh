#!/usr/bin/env bash
#
# BitUI, from nothing, in one command:
#
#   curl -fsSL https://raw.githubusercontent.com/gut-engel/BitUI/main/scripts/bootstrap.sh | bash
#
# and with BitUI's own login screen, enabled and started:
#
#   curl -fsSL https://raw.githubusercontent.com/gut-engel/BitUI/main/scripts/bootstrap.sh | bash -s -- --greeter --start
#
# It installs the packages BitUI needs, fetches the source, builds it,
# installs it, and optionally points greetd at BitUI's login screen.
#
# Piping a script from the internet into a shell is a thing worth being
# uneasy about. Two habits make it less bad, and this script follows
# both: --dry-run prints every command it would run and changes nothing,
# and everything that touches the machine goes through one function, so
# the whole blast radius can be read in one place.
set -euo pipefail

REPO_URL="${BITUI_REPO:-https://github.com/gut-engel/BitUI}"
REF="${BITUI_REF:-main}"
SRC_DIR="${BITUI_SRC:-$HOME/.local/src/BitUI}"
PREFIX="${PREFIX:-/usr/local}"
DO_GREETER=0
DO_START=0
DRY_RUN=0
ASSUME_YES=0
SKIP_TESTS=0

bold=$'\033[1m'; yellow=$'\033[33m'; red=$'\033[31m'; plain=$'\033[0m'
say()  { printf '%s%s%s\n' "$bold" "$*" "$plain"; }
note() { printf '  %s\n' "$*"; }
warn() { printf '%s  %s%s\n' "$yellow" "$*" "$plain"; }
die()  { printf '%s%s%s\n' "$red" "$*" "$plain" >&2; exit 1; }

usage() {
  cat <<USAGE
Usage: bootstrap.sh [options]

  --greeter      also set up BitUI's login screen (greetd).
  --start        with --greeter, start it now. This ends your current
                 graphical session.
  --prefix DIR   install under DIR instead of /usr/local.
  --ref REF      build this branch or tag instead of main.
  --skip-tests   do not run the test suite before installing.
  --dry-run      print what would happen; change nothing.
  --yes          do not ask for confirmation.
  --help         this.

Environment: BITUI_REPO, BITUI_REF, BITUI_SRC, PREFIX.
USAGE
}

while (( $# )); do
  case "$1" in
    --greeter) DO_GREETER=1 ;;
    --start) DO_START=1 ;;
    --prefix) PREFIX="${2:?--prefix needs a directory}"; shift ;;
    --ref) REF="${2:?--ref needs a branch or tag}"; shift ;;
    --skip-tests) SKIP_TESTS=1 ;;
    --dry-run) DRY_RUN=1 ;;
    --yes|-y) ASSUME_YES=1 ;;
    --help|-h) usage; exit 0 ;;
    *) die "unknown option: $1" ;;
  esac
  shift
done

# Everything that changes the machine goes through here, so --dry-run is
# a property of the script rather than a promise.
run() {
  if (( DRY_RUN )); then
    printf '  would run: %s\n' "$*"
    return 0
  fi
  "$@"
}

# As above, but as root.
run_root() {
  if (( EUID == 0 )); then
    run "$@"
  else
    run sudo "$@"
  fi
}

confirm() {
  (( ASSUME_YES )) && return 0
  (( DRY_RUN )) && { note "would ask: $1"; return 0; }
  local answer
  # /dev/tty, not stdin: stdin is this script when it is piped to bash.
  if [[ -r /dev/tty ]]; then
    read -r -p "$1 [y/N] " answer </dev/tty
  else
    echo "$1 [y/N] (no terminal to ask on, assuming no)" >&2
    return 1
  fi
  [[ "$answer" == [yY] || "$answer" == [yY][eE][sS] ]]
}

# --- is this a machine we know how to do this on? -------------------------

[[ "$(uname -s)" == "Linux" ]] || die "BitUI is a Wayland compositor; it runs on Linux."

if ! command -v pacman >/dev/null; then
  die "This bootstrap is for Arch. On another distribution, install the
equivalent of: git base-devel rust wayland libinput libxkbcommon mesa
libglvnd libdrm seatd (and greetd for the login screen), then clone
$REPO_URL and run scripts/install.sh."
fi

if (( EUID == 0 )); then
  die "Do not run this as root. It asks for sudo where it needs to, and
building as root leaves a target directory you cannot clean up."
fi

if (( DO_START )) && (( ! DO_GREETER )); then
  die "--start only means something with --greeter: it starts the login
manager that --greeter sets up."
fi

say "BitUI bootstrap"
note "source:  $REPO_URL ($REF)"
note "into:    $SRC_DIR"
note "prefix:  $PREFIX"
(( DO_GREETER )) && note "login:   greetd will be configured and enabled"
(( DO_START ))   && warn "and started now, ending your current session"
(( DRY_RUN ))    && warn "dry run: nothing will be changed"
echo

# --- packages -------------------------------------------------------------

PACKAGES=(git base-devel rust wayland libinput libxkbcommon mesa libglvnd libdrm seatd)
(( DO_GREETER )) && PACKAGES+=(greetd)

missing=()
for package in "${PACKAGES[@]}"; do
  # base-devel is a group, so -Qq on it fails even when it is installed;
  # -Qg catches that case.
  pacman -Qq "$package" >/dev/null 2>&1 && continue
  pacman -Qg "$package" >/dev/null 2>&1 && continue
  missing+=("$package")
done

if (( ${#missing[@]} )); then
  say "Installing packages"
  note "${missing[*]}"
  run_root pacman -S --needed --noconfirm "${missing[@]}"
else
  say "Packages"
  note "everything needed is already installed"
fi

# --- source ---------------------------------------------------------------

say "Fetching the source"
if [[ -d "$SRC_DIR/.git" ]]; then
  note "updating $SRC_DIR"
  run git -C "$SRC_DIR" fetch --depth 1 origin "$REF"
  run git -C "$SRC_DIR" checkout -q FETCH_HEAD
else
  run mkdir -p "$(dirname "$SRC_DIR")"
  run git clone --depth 1 --branch "$REF" "$REPO_URL" "$SRC_DIR"
fi

# --- build and install ----------------------------------------------------

# One invocation, not two. Running it again for the login screen would
# rebuild and re-run the whole test suite, which is minutes for nothing.
install_args=(--prefix "$PREFIX")
(( SKIP_TESTS )) && install_args+=(--skip-tests)
if (( DO_GREETER )); then
  install_args+=(--greeter)
  (( DO_START )) && install_args+=(--start)
  # The greeter questions are the ones worth asking, so --yes is only
  # passed on when it was actually given.
  (( ASSUME_YES )) && install_args+=(--yes)
else
  # Nothing here changes how the machine logs in, and the bootstrap has
  # already said what it is about to do.
  install_args+=(--yes)
fi

say "Building and installing"
note "a cold build takes a few minutes"
run bash "$SRC_DIR/scripts/install.sh" "${install_args[@]}"

if (( ! DO_GREETER )); then
  echo
  say "Done"
  note "Log out and pick BitUI from your login screen's session list,"
  note "or run '$PREFIX/bin/bitui-compositor' from a TTY."
  note "For BitUI's own login screen, run this again with --greeter."
fi

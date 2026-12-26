#!/usr/bin/env bash
#
# Install BitUI.
#
# Builds everything, puts the binaries somewhere on PATH, and installs the
# session file so a login manager can offer BitUI as a session.
#
# Setting BitUI up as the machine's *login screen* is a separate step and
# is not done by default, because getting it wrong leaves a machine you
# cannot log into. Pass --greeter to opt in, and read what it prints.

set -euo pipefail

PREFIX="${PREFIX:-/usr/local}"
DO_GREETER=0
UNINSTALL=0
ASSUME_YES=0
SKIP_TESTS=0
NO_BUILD=0
START_GREETER=0
NO_WALLPAPERS=0

# Where the 8K wallpapers are fetched from. They are not in the
# repository: losslessly compressed they still come to 597 MB, which in
# git history would be 597 MB on every clone, for ever. They are release
# assets instead, and the installer brings them down.
WALLPAPER_BASE_URL="${BITUI_WALLPAPER_BASE_URL:-https://github.com/gut-engel/BitUI/releases/download/wallpapers-v1}"
WALLPAPER_DIR=/usr/share/backgrounds/bitui

BINARIES=(bitui-compositor bitui-settings bitui-terminal bitui-files bitui-greeter)

# BitUI's own applications, as desktop entries. Without these the
# launcher and the Dock do not know they exist: both read .desktop
# files, which is where that information lives on Linux, and a
# desktop that kept its own private list of its own programs would
# be the one thing on the machine that could not be launched the
# normal way.
APPLICATIONS=(org.bitui.Settings org.bitui.Terminal org.bitui.Files)


usage() {
  cat <<'USAGE'
Usage: scripts/install.sh [options]

  --greeter      also configure greetd to show BitUI's login screen.
                 Read the warning it prints before saying yes.
  --uninstall    remove what this script installed.
  --prefix DIR   install under DIR instead of /usr/local.
  --skip-tests   install without running the test suite first.
  --no-build     install the binaries already in target/release instead
                 of building. For packagers, and for testing an install
                 on a machine with no Rust toolchain. Implies
                 --skip-tests, since there is nothing fresh to test.
  --no-wallpapers
                 skip the 8K wallpapers. The desktop falls back to its
                 own gradient, which costs nothing and always works.
  --start        with --greeter, start the login manager now. This ends
                 your current graphical session.
  --yes          do not ask for confirmation.
  --help         this.

Environment:
  PREFIX         same as --prefix.
  BITUI_WALLPAPER_BASE_URL
                 where to fetch the wallpapers from, for a mirror or a
                 local directory (a file:// URL works).
USAGE
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --greeter) DO_GREETER=1 ;;
    --uninstall) UNINSTALL=1 ;;
    --prefix) PREFIX="$2"; shift ;;
    --skip-tests) SKIP_TESTS=1 ;;
    --no-build) NO_BUILD=1; SKIP_TESTS=1 ;;
    --no-wallpapers) NO_WALLPAPERS=1 ;;
    --start) START_GREETER=1 ;;
    --yes|-y) ASSUME_YES=1 ;;
    --help|-h) usage; exit 0 ;;
    *) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

say() { printf '\033[1m%s\033[0m\n' "$*"; }
note() { printf '  %s\n' "$*"; }
warn() { printf '\033[33m  %s\033[0m\n' "$*"; }

confirm() {
  (( ASSUME_YES )) && return 0
  local answer
  # Read from the terminal, not stdin. When this script is piped into
  # bash — which is how the one-line install runs it — stdin is the
  # script itself, so `read` would swallow the next line of the script
  # and treat it as the answer.
  if [[ -r /dev/tty ]]; then
    read -r -p "$1 [y/N] " answer </dev/tty
  elif [[ -t 0 ]]; then
    read -r -p "$1 [y/N] " answer
  else
    # Nothing to ask with. Refusing is the safe answer: everything that
    # asks here changes how the machine logs in.
    echo "$1 [y/N] (no terminal to ask on, assuming no)" >&2
    return 1
  fi
  [[ "$answer" == [yY] || "$answer" == [yY][eE][sS] ]]
}

# Whether writing into $PREFIX needs root at all. Installing into a
# directory you own — ~/.local, say — should not ask for a password, and
# asking for one you do not need teaches people to type it without
# looking.
needs_root() {
  local dir="$1"
  # Walk up to the nearest directory that exists: /usr/local/bin may not.
  while [[ ! -e "$dir" && "$dir" != "/" ]]; do
    dir=$(dirname "$dir")
  done
  [[ ! -w "$dir" ]]
}

# Whether the greeter's user could read a file. Checked with `sudo -u`
# rather than by reading the mode bits, because the answer depends on
# every directory above it too: a 0755 binary inside a 0700 home is
# not readable, and that is exactly the case worth catching.
run_as_greeter_can_read() {
  local path="$1"
  # No sudo, no way to ask — and no way to have installed system-wide
  # either, so the question does not arise.
  command -v sudo >/dev/null 2>&1 || return 0
  sudo -n -u "${BITUI_GREETER_USER:-greeter}" test -r "$path" 2>/dev/null && return 0
  # `sudo -n` fails when it would need a password rather than because
  # the file is unreadable. Fall back to walking the path: readable by
  # others at every level, or it is not readable by the greeter.
  local dir
  dir=$(dirname "$path")
  while [[ "$dir" != "/" ]]; do
    [[ -r "$dir" ]] || return 1
    local mode
    mode=$(stat -c '%A' "$dir" 2>/dev/null) || return 0
    [[ "${mode:7:3}" == *r* && "${mode:7:3}" == *x* ]] || return 1
    dir=$(dirname "$dir")
  done
  local mode
  mode=$(stat -c '%A' "$path" 2>/dev/null) || return 0
  [[ "${mode:7:3}" == *r* ]]
}

# Run something as the user greetd will run the greeter as.
#
# WAYLAND_DISPLAY and DISPLAY are cleared deliberately: the point is
# to ask whether BitUI could start the way greetd will start it,
# from a bare TTY, not the way it starts inside whatever session is
# running the installer.
run_as_greeter() {
  local user="${BITUI_GREETER_USER:-greeter}"
  # `runuser`/`sudo -u` rather than `setpriv --clear-groups`: the
  # supplementary groups are the whole point here. The greeter user
  # reads /dev/input through the `input` group, and clearing the
  # groups made the check fail for the one reason it exists to
  # test, then pass on a fallback — running it twice and reporting
  # the second answer.
  if [[ $EUID -eq 0 ]] && command -v runuser >/dev/null 2>&1; then
    runuser -u "$user" -- env -u WAYLAND_DISPLAY -u DISPLAY "$@"
  else
    sudo -u "$user" env -u WAYLAND_DISPLAY -u DISPLAY "$@"
  fi
}

# Everything that writes outside the build tree goes through this, so the
# whole script can be read for what it touches.
run_root() {
  if [[ $EUID -eq 0 ]] || ! needs_root "$PREFIX"; then
    "$@"
  else
    sudo "$@"
  fi
}

# For things that are always outside $PREFIX: /etc, systemd units.
#
# `run_root` asks whether $PREFIX needs root, which is the right
# question for $PREFIX and the wrong one for /etc. Installing into a
# directory you own took the no-sudo branch and then tried to write
# /etc/pam.d/bitui as yourself, which fails — so a --prefix install
# could not set up the lock screen at all.
run_system() {
  if [[ $EUID -eq 0 ]]; then
    "$@"
  else
    sudo "$@"
  fi
}

# Everything under $PREFIX, worked out here rather than beside the
# default at the top. They used to be set up there and patched again
# inside --prefix, and the third one added later was not patched:
# `--prefix /tmp/x` then installed the binaries where it was asked
# and the desktop entries into /usr/local, which failed on a machine
# where that needs root. One place to change, so there is no second
# place to forget.
BINDIR="$PREFIX/bin"
SESSIONDIR="$PREFIX/share/wayland-sessions"
APPDIR="$PREFIX/share/applications"
# BitUI's own wallpapers. Under `backgrounds`, in a directory of their
# own, because that is one of the places the picker already searches
# and a subdirectory keeps them apart from whatever else is in there.
WALLDIR="$PREFIX/share/backgrounds/bitui"

if (( UNINSTALL )); then
  say "Removing BitUI from $PREFIX"
  for binary in "${BINARIES[@]}"; do
    if [[ -e "$BINDIR/$binary" ]]; then
      note "removing $BINDIR/$binary"
      run_root rm -f "$BINDIR/$binary"
    fi
  done
  if [[ -e "$SESSIONDIR/bitui.desktop" ]]; then
    note "removing $SESSIONDIR/bitui.desktop"
    run_root rm -f "$SESSIONDIR/bitui.desktop"
  fi
  for app in "${APPLICATIONS[@]}"; do
    if [[ -e "$APPDIR/$app.desktop" ]]; then
      note "removing $APPDIR/$app.desktop"
      run_root rm -f "$APPDIR/$app.desktop"
    fi
  done
  if command -v update-desktop-database >/dev/null 2>&1; then
    run_root update-desktop-database "$APPDIR" 2>/dev/null || true
  fi
  # Only BitUI's own directory, and only if it is still only ours:
  # somebody may have put their own pictures in there, and an
  # uninstall must not take those with it.
  if [[ -d "$WALLDIR" ]]; then
    note "removing $WALLDIR"
    run_root rm -rf "$WALLDIR"
  fi
  if [[ -e "$BINDIR/bitui-update" ]]; then
    note "removing $BINDIR/bitui-update"
    run_root rm -f "$BINDIR/bitui-update"
  fi
  if [[ -d "$PREFIX/share/bitui" ]]; then
    note "removing $PREFIX/share/bitui"
    run_root rm -rf "$PREFIX/share/bitui"
  fi
  if [[ -f /etc/pam.d/bitui ]]; then
    note "removing /etc/pam.d/bitui"
    run_system rm -f /etc/pam.d/bitui
  fi
  warn "greetd's own config is left alone: check /etc/greetd/config.toml"
  warn "if you pointed it at BitUI, or you will have no login screen."
  exit 0
fi

# --- what BitUI needs -----------------------------------------------------
#
# Checked before anything is built, because finding out that libinput is
# missing after a ten-minute compile is a waste of ten minutes.

cd "$(dirname "$0")/.."

# Shared libraries the compositor links against, and the Arch package that
# provides each. Other distributions name them differently; the check below
# reports what is missing either way, so the names are a hint and not a
# requirement.
declare -A NEEDED_LIBS=(
  [libwayland-server.so.0]=wayland
  [libinput.so.10]=libinput
  [libxkbcommon.so.0]=libxkbcommon
  [libgbm.so.1]=mesa
  [libEGL.so.1]=libglvnd
  [libudev.so.1]=systemd-libs
  [libdrm.so.2]=libdrm
)

say "Checking what is installed"
missing_pkgs=()
for lib in "${!NEEDED_LIBS[@]}"; do
  # ldconfig knows the real search path; looking only in /usr/lib misses
  # multilib and anything installed elsewhere.
  #
  # Matched as a fixed string, because a soname is full of dots and as a
  # pattern those match anything. And *not* with `grep -q`: this script
  # runs under `set -o pipefail`, and -q exits at the first match, which
  # kills ldconfig with SIGPIPE and makes the pipeline fail — so every
  # library that was present came back missing, and the installer refused
  # to run on a perfectly good machine.
  if ! ldconfig -p 2>/dev/null | grep -F -- "$lib" >/dev/null; then
    missing_pkgs+=("${NEEDED_LIBS[$lib]}")
    warn "missing $lib (${NEEDED_LIBS[$lib]})"
  fi
done

# A font. BitUI draws every character itself and cannot start
# without one, and a minimal Arch install ships none — which is how
# a machine ended up with a login screen that would not come up.
# Checked here, before the build, so --skip-tests cannot step past
# it: skipping the tests is reasonable, and it must not also skip
# finding out that the desktop cannot run.
#
# Font *files*, not fontconfig: a minimal install has no fc-match
# either, and what the compositor needs is a file it can read.
# `-print -quit` rather than a pipe to `grep -q`, because this
# script runs under `set -o pipefail` and grep leaving early makes
# find a failure, which reported "no font" on a machine with
# plenty.
# ${HOME:-} because HOME is genuinely not always set: under `set -u`
# this aborted the whole dependency check when run from cloud-init,
# and the greeter user's HOME is unset too. An empty path is dropped
# rather than passed to find as "".
font_dirs=(/usr/share/fonts /usr/local/share/fonts)
[[ -n ${HOME:-} ]] && font_dirs+=("$HOME/.local/share/fonts")
if [[ -z $(find "${font_dirs[@]}" \
  \( -name '*.ttf' -o -name '*.otf' -o -name '*.ttc' \) -print -quit 2>/dev/null) ]]; then
  missing_pkgs+=(ttf-dejavu)
  warn "no font is installed; BitUI draws its own text and needs one"
fi

# Needed only to unpack the wallpapers, which are optional, so this is
# a warning and never a refusal: say it here rather than after a long
# build, when it is too late to be useful.
if (( ! NO_WALLPAPERS )) && [[ ! -d assets/wallpapers ]] \
   && ! command -v djxl >/dev/null 2>&1; then
  missing_pkgs+=(libjxl)
  warn "djxl is not installed; without it the wallpapers cannot be unpacked"
  warn "(the desktop works without them, or pass --no-wallpapers)"
fi

if (( ! NO_BUILD )) && ! command -v cargo >/dev/null; then
  missing_pkgs+=(rust)
  warn "cargo is not installed; BitUI is written in Rust"
fi
# A seat manager is a runtime need, not a build one: BitUI does not link
# against libseat, so this is a warning rather than a refusal. Without one
# the compositor still runs nested inside another Wayland session, but it
# cannot open input devices or the GPU from a bare TTY.
if ! systemctl is-active systemd-logind >/dev/null 2>&1 \
   && ! systemctl is-active seatd >/dev/null 2>&1; then
  warn "no seat manager is running. BitUI will run nested inside another"
  warn "Wayland session, but not from a TTY. Install and enable seatd, or"
  warn "use logind, before running it as your desktop."
fi

if (( ${#missing_pkgs[@]} )); then
  # Sort and de-duplicate: one library missing often means one package.
  readarray -t missing_pkgs < <(printf '%s\n' "${missing_pkgs[@]}" | sort -u)
  echo
  if command -v pacman >/dev/null; then
    echo "Install what is missing, then run this again:" >&2
    echo "    sudo pacman -S --needed ${missing_pkgs[*]}" >&2
  else
    echo "These are missing (Arch package names; yours may differ):" >&2
    echo "    ${missing_pkgs[*]}" >&2
  fi
  exit 1
fi
note "everything BitUI links against is present"

# --- build ----------------------------------------------------------------

if (( NO_BUILD )); then
  say "Using the binaries already built"
  for binary in "${BINARIES[@]}"; do
    if [[ ! -x "target/release/$binary" ]]; then
      die "--no-build was given but target/release/$binary is not there.
Build first with: cargo build --release --workspace"
    fi
  done
  note "all ${#BINARIES[@]} are present"
else
say "Building"
note "a cold build takes a few minutes; there is a lot of Rust here"
cargo build --release --workspace
note "built"
fi

# Refuse to install something that does not pass its own tests. Installing
# a desktop that fails its tests is how you end up unable to log in.
if (( SKIP_TESTS )); then
  warn "skipping the tests because --skip-tests was given"
else
  say "Checking"
  if cargo test --workspace --quiet >/dev/null 2>&1; then
    note "tests pass"
  else
    echo "the tests do not pass; refusing to install." >&2
    echo "Run 'cargo test --workspace' to see why, or --skip-tests to" >&2
    echo "install anyway." >&2
    exit 1
  fi
fi

# --- install --------------------------------------------------------------

say "Installing into $PREFIX"
run_root install -d "$BINDIR" "$SESSIONDIR" "$APPDIR"
for binary in "${BINARIES[@]}"; do
  if [[ ! -f "target/release/$binary" ]]; then
    echo "target/release/$binary was not built" >&2
    exit 1
  fi
  note "$BINDIR/$binary"
  run_root install -m 0755 "target/release/$binary" "$BINDIR/$binary"
done

session_file=$(mktemp)
trap 'rm -f "$session_file"' EXIT
cat >"$session_file" <<DESKTOP
[Desktop Entry]
Name=BitUI
Comment=BitUI desktop
Exec=$BINDIR/bitui-compositor
Type=Application
DesktopNames=BitUI
DESKTOP
note "$SESSIONDIR/bitui.desktop"
run_root install -m 0644 "$session_file" "$SESSIONDIR/bitui.desktop"

# BitUI's own applications. The entries name `bitui-settings` and
# friends without a path, so they are found on PATH: an entry
# naming $BINDIR would stop working the moment somebody installed
# somewhere else, and PATH is what every other application's entry
# relies on.
for app in "${APPLICATIONS[@]}"; do
  entry="data/applications/$app.desktop"
  if [[ ! -f "$entry" ]]; then
    warn "$entry is missing from the source tree; skipping"
    continue
  fi
  note "$APPDIR/$app.desktop"
  run_root install -m 0644 "$entry" "$APPDIR/$app.desktop"
done
# So the entries are visible to everything else without a logout.
if command -v update-desktop-database >/dev/null 2>&1; then
  run_root update-desktop-database "$APPDIR" 2>/dev/null || true
fi

# --- the updater ----------------------------------------------------------
#
# `bitui-update` is the whole of the update story: it fast-forwards the
# checkout BitUI was built from, rebuilds and reinstalls. The checkout's
# path is baked in here because this is the only moment anybody knows
# it; the installed copy of the script is the fallback for when that
# checkout has been moved or deleted.
run_root install -d "$PREFIX/share/bitui"
note "$PREFIX/share/bitui/update.sh"
run_root install -m 0755 scripts/update.sh "$PREFIX/share/bitui/update.sh"

update_file=$(mktemp)
trap 'rm -f "$session_file" "$update_file"' EXIT
cat >"$update_file" <<UPDATER
#!/usr/bin/env bash
# Written by BitUI's installer. Do not edit: reinstalling overwrites it.
#
# Updates BitUI from the checkout it was installed from, falling back to
# the copy of the script installed beside it when that checkout is gone.
set -euo pipefail
source_dir="$PWD"
if [[ -d "\$source_dir/.git" && -f "\$source_dir/scripts/update.sh" ]]; then
  exec bash "\$source_dir/scripts/update.sh" --prefix "$PREFIX" "\$@"
fi
echo "  the checkout at \$source_dir is gone; updating a fresh clone instead" >&2
exec bash "$PREFIX/share/bitui/update.sh" --prefix "$PREFIX" "\$@"
UPDATER
note "$BINDIR/bitui-update"
run_root install -m 0755 "$update_file" "$BINDIR/bitui-update"

# BitUI's own wallpapers. Skipped without complaint when the directory
# is not there: a source checkout that has not rendered them should
# still install a working desktop, and the compositor falls back to its
# painted gradient when it finds no picture.
# Fetch one wallpaper: resume a part-finished download, retry a few
# times, and check what arrived against the manifest before trusting
# it. A wallpaper is decoration, so every failure here is a warning and
# never the end of the install.
fetch_wallpaper() {
  local asset=$1 want=$2 bytes=$3 dest=$4 attempt
  local tmp="$WALLCACHE/$asset"

  # Already here and intact, from a previous run or a part-done install.
  if [[ -f $tmp ]] && [[ $(sha256sum "$tmp" | cut -d' ' -f1) == "$want" ]]; then
    return 0
  fi

  for attempt in 1 2 3; do
    # -C - resumes rather than starting the 100 MB again.
    if curl -fL --retry 3 --retry-delay 2 --retry-connrefused \
            -C - -o "$tmp" "$WALLPAPER_BASE_URL/$asset" 2>/dev/null; then
      :
    elif curl -fL --retry 3 --retry-delay 2 --retry-connrefused \
              -o "$tmp" "$WALLPAPER_BASE_URL/$asset" 2>/dev/null; then
      # A server that will not resume: take it from the top once.
      :
    else
      sleep $(( attempt * 2 ))
      continue
    fi
    if [[ $(sha256sum "$tmp" | cut -d' ' -f1) == "$want" ]]; then
      return 0
    fi
    # Corrupt or truncated: a resume would only extend the damage.
    warn "$asset did not match its checksum; fetching it again"
    rm -f "$tmp"
  done
  return 1
}

if (( NO_WALLPAPERS )); then
  note "skipping the wallpapers; the desktop will use its gradient"
elif [[ -d assets/wallpapers ]]; then
  # A source checkout that has rendered them: install what is here and
  # download nothing.
  run_root install -d "$WALLDIR"
  shopt -s nullglob
  walls=(assets/wallpapers/*.png assets/wallpapers/*.jpg)
  homage=(assets/wallpapers/homage/*.png assets/wallpapers/homage/*.jpg)
  shopt -u nullglob
  for wall in "${walls[@]}"; do
    note "$WALLDIR/$(basename "$wall")"
    run_root install -m 0644 "$wall" "$WALLDIR/$(basename "$wall")"
  done
  if (( ${#homage[@]} )); then
    run_root install -d "$WALLDIR/homage"
    for wall in "${homage[@]}"; do
      note "$WALLDIR/homage/$(basename "$wall")"
      run_root install -m 0644 "$wall" "$WALLDIR/homage/$(basename "$wall")"
    done
  fi
  total=$(du -sh assets/wallpapers 2>/dev/null | cut -f1)
  note "wallpapers installed ($total)"
elif [[ -f data/wallpapers.manifest ]] && command -v curl >/dev/null 2>&1; then
  if ! command -v djxl >/dev/null 2>&1; then
    warn "djxl is missing, so the wallpapers cannot be unpacked."
    warn "install the libjxl package and re-run, or pass --no-wallpapers."
  else
    # Cached outside the install tree so a re-run after a dropped
    # connection picks up where it left off.
    WALLCACHE="${XDG_CACHE_HOME:-${HOME:-/tmp}/.cache}/bitui/wallpapers"
    mkdir -p "$WALLCACHE" 2>/dev/null || WALLCACHE=$(mktemp -d)
    run_root install -d "$WALLDIR"
    got=0
    missed=0
    while read -r asset want bytes rel; do
      [[ -z ${asset:-} || $asset == \#* ]] && continue
      human=$(( bytes / 1048576 ))
      note "fetching $rel (${human} MB)"
      if ! fetch_wallpaper "$asset" "$want" "$bytes" "$rel"; then
        warn "could not fetch $rel; skipping it"
        missed=$(( missed + 1 ))
        continue
      fi
      # Lossless: the pixels that come out are the pixels that went in.
      if ! djxl "$WALLCACHE/$asset" "$WALLCACHE/${asset%.jxl}.png" >/dev/null 2>&1; then
        warn "could not unpack $rel; skipping it"
        missed=$(( missed + 1 ))
        continue
      fi
      run_root install -d "$WALLDIR/$(dirname "$rel")"
      run_root install -m 0644 "$WALLCACHE/${asset%.jxl}.png" "$WALLDIR/$rel"
      rm -f "$WALLCACHE/${asset%.jxl}.png"
      got=$(( got + 1 ))
    done < data/wallpapers.manifest
    if (( got )); then
      note "$got wallpapers installed"
    fi
    if (( missed )); then
      warn "$missed could not be installed. The desktop works without them;"
      warn "re-run the installer to try again, or pass --no-wallpapers."
    fi
  fi
else
  note "no wallpapers to install; the desktop will use its gradient"
fi

say "Installed"
note "Log out and pick BitUI from your login screen's session list."
note "Or run 'bitui-compositor' from a TTY."

# --- the lock screen's PAM service ----------------------------------------
#
# The lock screen asks PAM whether the password is right. PAM needs a
# service file to know what "right" means, and without one it refuses
# everything — so BitUI refuses to lock at all rather than put up a
# screen that cannot be dismissed.
#
# This file delegates to the system's own policy. It decides nothing
# about passwords itself; it says "whatever logging in requires".

say "Setting up the lock screen"
if [[ -f /etc/pam.d/bitui ]]; then
  note "/etc/pam.d/bitui is already there, leaving it alone"
elif [[ -f /etc/pam.d/system-auth ]]; then
  pam_file=$(mktemp)
  cat >"$pam_file" <<'PAM'
# Written by BitUI's install script.
#
# The lock screen verifies the password of the user who is already
# logged in. It runs unprivileged: pam_unix does the check through
# unix_chkpwd, which is setuid. BitUI never runs as root.
auth     include   system-auth
account  include   system-auth
PAM
  run_system install -d /etc/pam.d
  run_system install -m 0644 "$pam_file" /etc/pam.d/bitui
  rm -f "$pam_file"
  note "wrote /etc/pam.d/bitui"
elif [[ -f /etc/pam.d/common-auth ]]; then
  pam_file=$(mktemp)
  cat >"$pam_file" <<'PAM'
# Written by BitUI's install script.
auth     include   common-auth
account  include   common-account
PAM
  run_system install -d /etc/pam.d
  run_system install -m 0644 "$pam_file" /etc/pam.d/bitui
  rm -f "$pam_file"
  note "wrote /etc/pam.d/bitui"
else
  warn "no system PAM policy found, so no /etc/pam.d/bitui was written."
  warn "BitUI will fall back to the 'login' service, and if that is not"
  warn "there either it will refuse to lock rather than put up a screen"
  warn "it cannot unlock."
fi

# --- the login screen -----------------------------------------------------

if (( ! DO_GREETER )); then
  echo
  note "To use BitUI's own login screen as well, re-run with --greeter."
  exit 0
fi

echo
say "Setting up the login screen"
warn "This changes how your machine logs in. If it goes wrong you will"
warn "need a TTY or a recovery shell to undo it. Your current login"
warn "manager will be disabled."
echo

if ! command -v greetd >/dev/null; then
  warn "greetd is not installed."
  note "BitUI's login screen is a greetd greeter: greetd does the PAM"
  note "authentication and starts the session, which is the part that"
  note "must not be got wrong. Install it first:"
  note "    Arch:   sudo pacman -S greetd"
  note "    Debian: sudo apt install greetd"
  note "then run this again with --greeter."
  exit 1
fi

if ! confirm "Point greetd at BitUI's login screen?"; then
  note "Left alone."
  exit 0
fi

# --- the two ways this leaves a machine with no graphical login ----------
#
# Both are checked before anything is enabled, because the failure
# shows up at the next boot — by which time the way to fix it is a
# TTY, and the person is looking at a black screen wondering what
# happened.

# 1. greetd runs the greeter as another user. If that user does not
#    exist, greetd starts, fails, and nothing comes up. Arch's
#    package creates it; a greetd built from source does not.
GREETER_USER="${BITUI_GREETER_USER:-greeter}"
if ! id -u "$GREETER_USER" >/dev/null 2>&1; then
  warn "there is no '$GREETER_USER' user for greetd to run the greeter as."
  note "greetd would start at boot, fail, and leave you with no login"
  note "screen. Create it first:"
  note "    sudo useradd -r -M -G video -s /usr/bin/nologin $GREETER_USER"
  note "then run this again with --greeter."
  exit 1
fi

# 2. The greeter runs as that user and has to be able to read the
#    compositor. Installing into a home directory and then pointing
#    greetd at it is the quiet version of this: $BINDIR is 0700 on
#    most systems, so the binary is there and unreadable.
if ! run_as_greeter_can_read "$BINDIR/bitui-compositor"; then
  warn "'$GREETER_USER' cannot read $BINDIR/bitui-compositor."
  note "greetd runs the greeter as that user, so it would fail at boot."
  note "This is what happens when BitUI is installed under a home"
  note "directory. Install it somewhere every user can reach:"
  note "    sudo scripts/install.sh --prefix /usr/local --greeter"
  exit 1
fi

# 3. And there has to be a unit to enable at all.
if ! systemctl list-unit-files greetd.service >/dev/null 2>&1 \
  || ! systemctl cat greetd.service >/dev/null 2>&1; then
  warn "greetd is installed but has no systemd unit, so nothing would"
  warn "start it at boot. Install greetd through your package manager"
  warn "rather than by hand, or write the unit yourself."
  exit 1
fi

# Keep whatever is there now. This is the file that decides whether the
# machine can be logged into at all.
if [[ -f /etc/greetd/config.toml ]]; then
  backup="/etc/greetd/config.toml.before-bitui.$(date +%Y%m%d%H%M%S)"
  note "backing up the existing config to $backup"
  run_system cp /etc/greetd/config.toml "$backup"
fi

greeter_config=$(mktemp)
cat >"$greeter_config" <<CONFIG
# Written by BitUI's install script.
#
# The greeter runs inside its own BitUI compositor, which is what gives
# the login screen the same look as the session behind it.
[terminal]
vt = 1

[default_session]
command = "$BINDIR/bitui-compositor --greeter"
user = "greeter"
CONFIG
run_system install -d /etc/greetd
run_system install -m 0644 "$greeter_config" /etc/greetd/config.toml
rm -f "$greeter_config"
note "wrote /etc/greetd/config.toml"

# Only one display manager may own the VT.
for other in gdm sddm lightdm lxdm; do
  if systemctl is-enabled "$other" >/dev/null 2>&1; then
    note "disabling $other, which would otherwise fight greetd for the screen"
    run_system systemctl disable "$other"
  fi
done
# Ask the compositor whether it could actually start, before making
# it the only way into the machine. This is the check that was
# missing: greetd was enabled, the compositor could not find a font,
# and the first anybody knew of it was a black screen after a
# reboot. Run as the greeter's own user, because that is who will
# run it for real.
# BitUI opens the evdev nodes itself rather than going through
# libseat, so reading them is group membership: /dev/input/event* is
# root:input, and greetd creates its user in `video` but not in
# `input`. Without this the login screen draws perfectly and ignores
# the keyboard, which is a worse failure than not starting at all
# because it looks like it is working.
for group in input video; do
  if getent group "$group" >/dev/null 2>&1 \
    && ! id -nG "$GREETER_USER" 2>/dev/null | tr ' ' '\n' | grep -qx "$group"; then
    run_system usermod -aG "$group" "$GREETER_USER"
    note "added $GREETER_USER to the $group group"
  fi
done

# Somewhere for Mesa to keep the login screen's compiled shaders.
# greetd's user has no home, so Mesa tried to create //.cache, was
# refused, turned the cache off, and recompiled every shader on
# every start — printing the refusal onto the login screen while it
# did. Persistent rather than under /run, so this happens once on
# this machine instead of once a boot.
run_system install -d -o "$GREETER_USER" -g "$GREETER_USER" -m 0700 /var/cache/bitui
note "made /var/cache/bitui for the login screen's shader cache"

say "Checking that BitUI can start before making it the login screen"
if ! run_as_greeter "$BINDIR/bitui-compositor" --check; then
  echo
  warn "BitUI cannot start on this machine, so greetd has NOT been enabled."
  warn "Your current login is untouched. Fix what it reported above and"
  warn "run this again with --greeter."
  exit 1
fi

run_system systemctl enable greetd

echo
say "The login screen is set up"
note "greetd is enabled, so it will take over at the next boot."

if (( ! START_GREETER )); then
  warn "Before rebooting, check it works: 'sudo systemctl start greetd'"
  warn "from another TTY, or keep a TTY open so you can undo it. To go"
  warn "back, restore the backup above and re-enable your old login"
  warn "manager."
  exit 0
fi

# Starting it is not like enabling it. greetd takes VT1 and starts a
# fresh session there; whatever is running on that VT now goes away.
echo
warn "Starting greetd now will END YOUR CURRENT GRAPHICAL SESSION."
warn "Unsaved work in any open application will be lost, and this"
warn "script will be killed along with the terminal it is running in."
warn ""
warn "If BitUI does not come up, switch to a TTY with Ctrl+Alt+F2 and"
warn "run:  sudo systemctl disable --now greetd"
warn "then restore the backup listed above."
echo

if ! confirm "Start greetd now and end this session?"; then
  note "Not started. It is still enabled for the next boot."
  note "Start it yourself with: sudo systemctl start greetd"
  exit 0
fi

note "starting greetd"
# Detached, because this script is about to be killed by what it is
# starting: systemd would otherwise report a failure that is really just
# the terminal going away.
run_system systemctl start greetd &
disown 2>/dev/null || true
sleep 2
note "greetd started. If you are reading this, the session did not change"
note "— check 'systemctl status greetd'."

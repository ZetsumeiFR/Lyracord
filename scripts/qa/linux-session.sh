# shellcheck shell=bash
# The private session: its folders, its environment and its services.

readonly DISPLAY_NAME=:99
ACCOUNT=$(id -un)
readonly ACCOUNT
# The client must not find anything of the user's own session through these.
readonly OWN_VARIABLES=" HOME PATH USER LOGNAME LANG DISPLAY XAUTHORITY TMPDIR PULSE_SERVER WAYLAND_DISPLAY $MARK "

# Program and package of everything a session needs.
readonly TOOLS="Xvfb:xvfb xauth:xauth dbus-daemon:dbus-daemon gdbus:libglib2.0-bin openbox:openbox
gnome-keyring-daemon:gnome-keyring dunst:dunst pipewire:pipewire-bin wireplumber:wireplumber
pipewire-pulse:pipewire-pulse pactl:pulseaudio-utils x11vnc:x11vnc xdotool:xdotool
import:imagemagick magick:imagemagick"

# Creates a folder only this user can open. A link, a foreign or an open folder is refused, not repaired.
private_folder() {
  [[ -e $1 || -L $1 ]] || mkdir -m 700 -- "$1"
  [[ ! -L $1 && -d $1 && -O $1 && $(stat -c %a -- "$1") == 700 ]] ||
    refuse "$1 must be a real folder of yours with mode 700"
}

random_hex() { od -An -N"$1" -tx1 /dev/urandom | tr -d ' \n'; }

# use_environment <folder> [plain]: sets ENVIRONMENT, with the home and XDG folders below <folder>.
# "plain" leaves the XDG folders out, as an ordinary start would.
use_environment() {
  ENVIRONMENT=("HOME=$1/home" "PATH=$PATH" "USER=$ACCOUNT" "LOGNAME=$ACCOUNT" LANG=C.UTF-8
    "DISPLAY=$DISPLAY_NAME" "XAUTHORITY=$SESSION/xauthority" "TMPDIR=$SESSION/tmp"
    "XDG_RUNTIME_DIR=$RUNTIME" XDG_SESSION_TYPE=x11 XDG_CURRENT_DESKTOP=openbox
    "DBUS_SESSION_BUS_ADDRESS=unix:path=$RUNTIME/bus" "PULSE_SERVER=unix:$RUNTIME/pulse/native")
  if [[ ${2:-} != plain ]]; then
    ENVIRONMENT+=("XDG_CONFIG_HOME=$1/config" "XDG_DATA_HOME=$1/data" "XDG_CACHE_HOME=$1/cache"
      "XDG_STATE_HOME=$1/state")
  fi
}

# A home folder and its XDG folders. The home gets a stand-in for a regular Discord profile, and a
# list of its content, so that `separation` can tell whether the client touched anything there.
make_profile() {
  local folder
  private_folder "$1"
  [[ ! -e $1/home.before ]] || return 0
  for folder in home config data cache state; do private_folder "$1/$folder"; done
  mkdir -p "$1/data/lyracord/discord" "$1/home/.config/discord/phoenix"
  echo "stand-in for a regular profile" | tee "$1/home/.config/discord/stand-in" >"$1/home/.config/discord/phoenix/stand-in"
  list_home "$1" >"$1/home.before"
}

# Writes down where a client of this session really keeps its data. The program may have chosen that
# folder itself, and nothing else shows it after the end.
note_data_folders() {
  local process recorded home folder
  while read -r process recorded; do
    [[ -n $process ]] || continue
    home=$(variable_of "$process" HOME)
    folder=$(variable_of "$process" LIBDISCORD_DATA_DIR)
    if [[ -n $folder && $home == @("$PROFILE/client"|"$LEAK_TEST")/home ]]; then
      note_data_folder "${home%/home}" "$folder"
    fi
  done <<<"$(ours client)"
}

# note_data_folder <profile> <folder>
note_data_folder() {
  grep -qsxF -- "$2" "$1/data-folders" || printf '%s\n' "$2" >>"$1/data-folders"
}

# is_inside <profile> <path>: also through links, and for a path that does not exist yet.
is_inside() { [[ $2 == /* && $(realpath -m -- "$2") == "$1"/* ]]; }

# One line per entry: path, then type, mode, size, time and link target; and one with the hash of a file.
list_home() {
  (
    cd "$1/home"
    find . -mindepth 1 -printf '%P\t%y %m %s %T@ %l\n'
    find . -type f -printf '%P\t' -exec sha256sum {} \;
  ) | LC_ALL=C sort
}

# Runs a program of ours in the environment of the services.
inside() {
  use_environment "$PROFILE/services"
  env -i "${ENVIRONMENT[@]}" "$@" {CONTROL}>&- {LIVE}>&-
}

# service <name> <seconds> <check> <program> [arguments]: starts it and waits until it answers.
service() {
  local name=$1 seconds=$2 check=$3
  shift 3
  use_environment "$PROFILE/services"
  launch service "$name" "$@" >"$LOGS/$name.log" 2>&1 && wait_for "$seconds" "$LAUNCHED" "$check" ||
    fail "$name did not become ready, see $LOGS/$name.log"
}

bus_name_taken() {
  [[ $(inside gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
    --method org.freedesktop.DBus.NameHasOwner "$1" 2>/dev/null) == "(true,)" ]]
}

display_ready() { [[ -s $SESSION/xvfb.ready ]]; }
bus_ready() { [[ -s $SESSION/bus.ready ]]; }
windows_ready() { [[ -e $SESSION/openbox.ready ]]; }
notifications_ready() { bus_name_taken org.freedesktop.Notifications; }
pipewire_ready() { [[ -S $RUNTIME/pipewire-0 ]]; }
sound_ready() { inside pactl info >/dev/null 2>&1; }
wireplumber_ready() { inside pactl set-default-sink lyracord_output >/dev/null 2>&1; }
keyring_ready() {
  bus_name_taken org.freedesktop.secrets &&
    [[ $(inside gdbus call --session --dest org.freedesktop.secrets \
      --object-path /org/freedesktop/secrets/aliases/default --method org.freedesktop.DBus.Properties.Get \
      org.freedesktop.Secret.Collection Locked 2>/dev/null) == "(<false>,)" ]]
}

viewer_port() { sed -n 's/^PORT=\([0-9]\+\)$/\1/p' "$SESSION/x11vnc.port" 2>/dev/null; }
viewer_ready() { [[ -n $(viewer_port) ]]; }

start_services() {
  local keyring_password=$PROFILE/services/keyring-password
  # Xvfb alone keeps the live lock, so the lock lasts exactly as long as the display.
  : >"$SESSION/xauthority"
  inside xauth -q -f "$SESSION/xauthority" source - <<<"add $DISPLAY_NAME . $(random_hex 16)"
  service xvfb 20 display_ready Xvfb "$DISPLAY_NAME" -screen 0 "${WIDTH}x${HEIGHT}x24" -nolisten tcp \
    -auth "$SESSION/xauthority" -noreset -displayfd 5 5>"$SESSION/xvfb.ready"
  release LIVE
  service bus 10 bus_ready dbus-daemon --session --nofork --nopidfile --address="unix:path=$RUNTIME/bus" \
    --print-address=5 5>"$SESSION/bus.ready"
  service openbox 20 windows_ready openbox --sm-disable --config-file "$HERE/linux-openbox.xml" \
    --startup "touch '$SESSION/openbox.ready'"
  [[ -s $keyring_password ]] || random_hex 16 >"$keyring_password"
  service keyring 20 keyring_ready gnome-keyring-daemon --foreground --unlock --components=secrets \
    <"$keyring_password"
  service notifications 20 notifications_ready dunst
  service pipewire 20 pipewire_ready pipewire
  service pipewire-pulse 20 sound_ready pipewire-pulse
  # Played sound goes to one null sink. The microphone is another one, so the two never mix.
  inside pactl load-module module-null-sink sink_name=lyracord_output >/dev/null
  inside pactl load-module module-null-sink sink_name=lyracord_input >/dev/null
  service wireplumber 20 wireplumber_ready wireplumber
  inside pactl load-module module-remap-source master=lyracord_input.monitor source_name=lyracord_microphone >/dev/null
  inside pactl set-default-source lyracord_microphone
  random_hex 4 >"$SESSION/viewer-password"
  # On a Mac keyboard, Option writes characters such as { and |. The viewer sends the character and also
  # Option as Alt, which would turn the character into a shortcut, so Alt never arrives.
  service x11vnc 30 viewer_ready x11vnc -norc -display "$DISPLAY_NAME" -auth "$SESSION/xauthority" \
    -localhost -no6 -noipv6 -rfbportv6 -1 -autoport 5999 -flag "$SESSION/x11vnc.port" \
    -passwdfile "$SESSION/viewer-password" -forever -shared -nosel -noremote \
    -remap Alt_L-NoSymbol,Alt_R-NoSymbol,Meta_L-NoSymbol,Meta_R-NoSymbol
  # Whatever its options do in another version, x11vnc must be reachable from this machine only.
  [[ $(ss -Hltnp | awk -v owner="pid=$LAUNCHED," 'index($0, owner) { print $4 }') == "127.0.0.1:$(viewer_port)" ]] ||
    fail "x11vnc listens on more than 127.0.0.1"
}

# Prints the names of services that have ended.
ended_services() {
  local role name process recorded
  while read -r role name process recorded; do
    if [[ $role == service ]] && ! is_same "$process" "$recorded"; then echo "$name"; fi
  done <"$SESSION/processes"
}

# Prints none, running or broken.
session_state() {
  if [[ ! -e $SESSION ]]; then
    echo none
  elif [[ -e $SESSION/ready && $(<"$SESSION/boot") == "$(<"$BOOT")" && -z $(ended_services) ]]; then
    echo running
  else
    echo broken
  fi
}

require_running() {
  case $(session_state) in
    running) ;;
    none) refuse "no session, run start" ;;
    *) refuse "the session is damaged, see status; run stop, then start" ;;
  esac
}

# The client goes first, so that it can still write its files and reach its services.
end_session() {
  note_data_folders
  if ! end_processes client 15 || ! end_processes all 10; then
    echo "linux.sh: these processes did not end:" >&2
    ours all >&2
    return 1
  fi
  # A client that opens a link or a file starts the document portal, which mounts a folder here. A
  # removal must never go through that mount: files behind it can be real ones.
  if grep -qF " $RUNTIME/doc " /proc/mounts; then
    fusermount3 -u -- "$RUNTIME/doc" || return 1
  fi
  rm -rf --one-file-system -- "$SESSION" "$RUNTIME"
}

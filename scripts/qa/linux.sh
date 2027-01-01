#!/usr/bin/env bash
# QA on a virtual display of this Linux machine. Usage notes: docs/qa-linux.md.
set -euo pipefail
umask 077
# Character classes and ranges must mean the same for every caller.
export LC_ALL=C.UTF-8

readonly USAGE='usage: linux.sh <command>
  start | stop | status | quit
  run [--detach] [--leak-test] [NAME=value ...] <program> [arguments]
  tool <name> [arguments]
  shot [--no-mask] [--crop x,y,w,h] <file.png> [x,y,w,h to black out ...]
  input [--channel-not-checked] key <key> | type <text> | click <x> <y> [button] | drag <x> <y> <x> <y> | resize <w> <h>
  channel
  separation [--leak-test]
  webhook <text>
  profile keep | profile restore | profile forget [--delete]'

usage() {
  printf 'linux.sh: %s\n%s\n' "$1" "$USAGE" >&2
  exit 2
}
refuse() {
  echo "linux.sh: $1" >&2
  exit 3
}
fail() {
  echo "linux.sh: $1" >&2
  exit 1
}

mkdir -p "$HOME/.cache/lyracord"
CACHE=$(realpath -- "$HOME/.cache/lyracord")
readonly CACHE QA="$CACHE/qa-linux" STORE="$CACHE/phoenix/linux-x64"
readonly SESSION="$QA/session" RUNTIME="$QA/run" LOGS="$QA/logs" PROFILE="$QA/profile" LEAK_TEST="$QA/leak-test"

HERE=$(dirname -- "$(realpath -- "${BASH_SOURCE[0]}")")
# shellcheck source=scripts/qa/linux-process.sh
source "$HERE/linux-process.sh"
# shellcheck source=scripts/qa/linux-window.sh
source "$HERE/linux-window.sh"
# shellcheck source=scripts/qa/linux-session.sh
source "$HERE/linux-session.sh"
# shellcheck source=scripts/qa/linux-profile.sh
source "$HERE/linux-profile.sh"

# Programs of the system that checks may run beside the client. Ubuntu confines notify-send to the
# user's own session bus, so dunstify sends the test notifications.
readonly HELPERS=" vulkaninfo dunstify dunstctl pactl paplay parecord sox xclip "

# The locks are open on nothing while they are not held, so that closing them for a child never hits
# another file that got the same number.
exec {CONTROL}</dev/null {LIVE}</dev/null
release() {
  local -n lock=$1
  exec {lock}>&-
  exec {lock}</dev/null
}

# take_control [-s]: one start or stop at a time, and none while a program is being started.
take_control() {
  private_folder "$QA"
  exec {CONTROL}>>"$QA/control.lock"
  flock -w 60 "$@" "$CONTROL" || refuse "another linux.sh is starting or stopping"
}

cmd_start() {
  local tool missing="" found folder
  for tool in $TOOLS; do
    command -v "${tool%:*}" >/dev/null || missing+=" ${tool#*:}"
  done
  [[ -z $missing ]] || refuse "missing packages:$missing"
  take_control
  if [[ $(session_state) == running ]]; then refuse "already running, stop it first"; fi
  # An empty profile would hide that the sign-in is missing.
  if [[ -e $KEPT ]] && ! has_profile; then refuse "the profile is missing, but there is a copy: run profile restore"; fi
  if [[ -e $SESSION ]]; then
    echo "cleaning up a session that did not end properly"
    end_session || exit 1
  fi
  found=$(strangers)
  [[ -z $found ]] || refuse "the client already runs, not started by this script:"$'\n'"$found"
  exec {LIVE}>>"$CACHE/live.lock"
  flock -n "$LIVE" || refuse "$CACHE/live.lock is held by another live check; start takes it itself, do not wrap it in flock"

  rm -rf -- "$RUNTIME" "$LOGS"
  for folder in "$SESSION" "$SESSION/tmp" "$RUNTIME" "$LOGS" "$PROFILE"; do private_folder "$folder"; done
  make_profile "$PROFILE/services"
  make_profile "$PROFILE/client"
  : >"$SESSION/processes"
  cat "$BOOT" >"$SESSION/boot"
  random_hex 16 >"$SESSION/id"
  trap 'end_session' EXIT
  trap 'exit 130' INT TERM
  start_services
  touch "$SESSION/ready"
  trap - EXIT INT TERM
  cmd_status
}

cmd_stop() {
  local found
  take_control
  if [[ -e $SESSION ]]; then
    end_session || exit 1
    echo stopped
  else
    echo "no session"
  fi
  found=$(strangers)
  [[ -z $found ]] || fail "left alone, because this script cannot prove that it started them:"$'\n'"$found"
}

# Ends the client and keeps the session, for a restart.
cmd_quit() {
  take_control
  require_running
  note_data_folders
  end_processes client 15 || fail "the client did not end"
}

cmd_status() {
  local state
  state=$(session_state)
  echo "session: $state"
  case $state in
    none) return 3 ;;
    broken)
      if [[ -e $SESSION/processes ]]; then echo "ended:" $(ended_services); fi
      return 1
      ;;
  esac
  echo "viewer: 127.0.0.1:$(viewer_port), password in $SESSION/viewer-password"
  echo "client processes: $(ours client | wc -l)"
  client_windows | while read -r window process; do
    echo "window $window of $process:" $(inside xdotool getwindowgeometry --shell "$window" | grep -E '^(X|Y|WIDTH|HEIGHT)=')
  done
}

# Prints the real path of a program that may run as the client.
managed_program() {
  local name=$1 path
  if [[ $name == lyracord ]]; then name="${CARGO_TARGET_DIR:?is needed to find lyracord}/debug/lyracord"; fi
  [[ $name == */* ]] || refuse "give the path of $name"
  path=$(realpath -e -- "$name" 2>/dev/null) || refuse "$name does not exist"
  case $path in
    "$STORE"/* | "$CACHE/target"/* | "$PROFILE/client"/*) ;;
    *) refuse "$path is not in a folder managed by Lyracord" ;;
  esac
  [[ -f $path && -x $path ]] || refuse "$path is not a program"
  # The kernel runs a script through a program from outside the folders.
  [[ $(head -c 4 -- "$path" | od -An -tx1) == " 7f 45 4c 46" ]] || refuse "$path is a script, name the program itself"
  echo "$path"
}

cmd_run() {
  local detach=no profile=$PROFILE/client plain="" program log code=0 entry data=""
  local -a extra=()
  while (($#)); do
    case $1 in
      --detach) detach=yes ;;
      --leak-test) profile=$LEAK_TEST plain=plain ;;
      -*) usage "unknown option $1" ;;
      *=*)
        [[ $1 =~ ^[A-Za-z_][A-Za-z0-9_]*= ]] || break
        if [[ $OWN_VARIABLES == *" ${1%%=*} "* || $1 == @(XDG_|LD_|DBUS_)* ]]; then refuse "${1%%=*} cannot be set"; fi
        extra+=("$1")
        ;;
      *) break ;;
    esac
    shift
  done
  (($#)) || usage "run needs a program"
  # These decide where the client, or Lyracord, writes.
  for entry in "${extra[@]}"; do
    if [[ $entry == @(LIBDISCORD|DISCORD|LYRACORD)_*@(DIR|HOME|PATH|FILE)=* || $entry == @(LIBDISCORD|DISCORD|LYRACORD)_*=*/* ]]; then
      is_inside "$profile" "${entry#*=}" || refuse "${entry%%=*} must name a place inside $profile"
    fi
  done
  program=$(managed_program "$1")
  shift
  take_control -s
  require_running
  if [[ $plain ]]; then
    [[ -z $(ours client) ]] || refuse "end the client before a leak test"
    rm -rf -- "$LEAK_TEST"
    make_profile "$LEAK_TEST"
  fi
  use_environment "$profile" "$plain"
  # The client puts all of its own data here, whatever the XDG variables say. Lyracord uses the same
  # place, so both find the same sign-in.
  [[ $plain ]] || ENVIRONMENT+=("LIBDISCORD_DATA_DIR=$profile/data/lyracord/discord")
  if [[ -n ${LYRACORD_QA_CHANNEL:-} ]]; then ENVIRONMENT+=("LYRACORD_QA_CHANNEL=$LYRACORD_QA_CHANNEL"); fi
  ENVIRONMENT+=("PATH=/usr/local/bin:/usr/bin:/bin" "${extra[@]}")
  for entry in "${ENVIRONMENT[@]}"; do
    if [[ $entry == LIBDISCORD_DATA_DIR=* ]]; then data=${entry#*=}; fi
  done
  [[ -z $data ]] || note_data_folder "$profile" "$data"
  if [[ $detach == no ]]; then
    launch client program "$program" "$@" || fail "the program did not start"
    release CONTROL
    wait "$LAUNCHED" || code=$?
    return "$code"
  fi
  log=$(mktemp "$LOGS/client.XXXXXX")
  launch client program "$program" "$@" </dev/null >"$log" 2>&1 || fail "the program did not start"
  release CONTROL
  echo "process $LAUNCHED, log $log"
  wait_for 60 - shown_or_ended || fail "no window after 60 s, the program still runs"
  note_data_folders
  [[ -n $(client_windows) ]] || fail "the program ended without a window"
  cmd_status
}

shown_or_ended() { [[ -n $(client_windows) || -z $(ours client) ]]; }

cmd_tool() {
  local code=0
  [[ -n ${1:-} && $HELPERS == *" $1 "* ]] || usage "tool runs one of:$HELPERS"
  take_control -s
  require_running
  use_environment "$PROFILE/services"
  launch tool "$1" "$@" || fail "$1 did not start"
  release CONTROL
  wait "$LAUNCHED" || code=$?
  return "$code"
}

cmd_separation() {
  local folder=$PROFILE/client changed data leak=no
  case ${1:-} in
    "") ;;
    --leak-test) folder=$LEAK_TEST ;;
    *) usage "unknown option $1" ;;
  esac
  [[ -e $folder/home.before ]] || refuse "nothing ran there yet"
  # Deeper names can hold account ids.
  changed=$(LC_ALL=C comm -3 "$folder/home.before" <(list_home "$folder") | sed 's/^\t//' | cut -f1 | cut -d/ -f1-3 | sort -u)
  if [[ -n $changed ]]; then
    printf 'LEAK: changed outside the private folders:\n%s\n' "$changed"
    leak=yes
  fi
  note_data_folders
  if [[ -e $folder/data-folders ]]; then
    while IFS= read -r data; do
      if is_inside "$folder" "$data"; then
        echo "the client's data was in $data"
      else
        echo "LEAK: the client's data was outside the private folders, in $data"
        leak=yes
      fi
    done <"$folder/data-folders"
  fi
  [[ $leak == no ]] || return 1
  echo "separate: the home folder and the stand-in profile are unchanged"
}

cmd_webhook() {
  local file="$HOME/.config/lyracord-qa/webhook" url code
  (($# == 1)) || usage "webhook needs one text"
  [[ -f $file && ! -L $file && -O $file && $(stat -c %a -- "$file") == 600 ]] ||
    refuse "$file must be a file of yours with mode 600"
  url=$(<"$file")
  [[ $url =~ ^https://discord\.com/api/webhooks/[0-9]+/[A-Za-z0-9_-]+$ ]] || refuse "$file holds no webhook address"
  # The address goes through a pipe: arguments are visible to every process.
  code=$(python3 -c 'import json, sys; print(json.dumps({"content": sys.argv[1], "allowed_mentions": {"parse": []}}))' "$1" |
    curl -q --silent --max-time 30 --output /dev/null --write-out '%{http_code}' \
      --config <(printf 'url = "%s"\n' "$url") --header 'Content-Type: application/json' --data-binary @-) ||
    fail "the webhook could not be reached"
  [[ $code == 204 ]] || fail "the webhook answered $code"
  echo posted
}

[[ -z ${!MARK:-} ]] || refuse "do not run this from inside the session"
command=${1:-}
(($# == 0)) || shift
case $command in
  start | stop | status | quit)
    (($# == 0)) || usage "$command takes no arguments"
    "cmd_$command"
    ;;
  run | tool | shot | input | channel | separation | webhook | profile) "cmd_$command" "$@" ;;
  *) usage "unknown command '$command'" ;;
esac

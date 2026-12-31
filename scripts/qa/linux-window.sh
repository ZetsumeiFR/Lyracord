# shellcheck shell=bash
# Pictures of the virtual display, and input for the client's own window.

readonly WIDTH=1600 HEIGHT=1000

# Prints "<window> <process id>" for every visible window of the client.
client_windows() {
  local clients window process
  clients=$(ours client)
  [[ -n $clients ]] || return 0
  for window in $(inside xdotool search --onlyvisible --name '' 2>/dev/null); do
    process=$(inside xdotool getwindowpid "$window" 2>/dev/null) || continue
    if [[ $'\n'$clients == *$'\n'"$process "* ]]; then echo "$window $process"; fi
  done
}

# Sets AREA=(x y width height) from "x,y,width,height" inside the display.
parse_area() {
  [[ $1 =~ ^[0-9]{1,4}(,[0-9]{1,4}){3}$ ]] || usage "not an area (x,y,width,height): $1"
  local x y w h
  IFS=, read -r x y w h <<<"$1"
  AREA=($((10#$x)) $((10#$y)) $((10#$w)) $((10#$h)))
  ((AREA[2] > 0 && AREA[3] > 0 && AREA[0] + AREA[2] <= WIDTH && AREA[1] + AREA[3] <= HEIGHT)) ||
    refuse "the area $1 is empty or not inside the ${WIDTH}x$HEIGHT display"
}

cmd_shot() {
  local unmasked=no file="" partial
  local -a AREA crop=() draw=()
  while (($#)); do
    case $1 in
      --no-mask) unmasked=yes ;;
      --crop)
        parse_area "${2:-}"
        crop=(-crop "${AREA[2]}x${AREA[3]}+${AREA[0]}+${AREA[1]}" +repage)
        shift
        ;;
      -*) usage "unknown option $1" ;;
      *)
        if [[ -z $file ]]; then
          file=$1
        else
          parse_area "$1"
          draw+=(-draw "rectangle ${AREA[0]},${AREA[1]} $((AREA[0] + AREA[2] - 1)),$((AREA[1] + AREA[3] - 1))")
        fi
        ;;
    esac
    shift
  done
  [[ $file == *.png ]] || usage "shot needs a .png file"
  case $unmasked,${#draw[@]} in
    no,0) refuse "no area to black out was given; say --no-mask if nothing on the display is private" ;;
    yes,0 | no,*) ;;
    *) usage "--no-mask and areas exclude each other" ;;
  esac
  [[ ! -e $file && ! -L $file ]] || refuse "$file exists"
  require_running
  partial=$(mktemp "$(dirname -- "$file")/.shot.XXXXXX") || fail "cannot write beside $file"
  # The unmasked picture exists only in the pipe.
  if inside import -silent -window root png:- |
    inside magick png:- -fill black "${draw[@]}" "${crop[@]}" -strip png:- >"$partial" &&
    ln -- "$partial" "$file"; then
    rm -- "$partial"
    echo "saved $file"
  else
    rm -- "$partial"
    fail "no picture was saved"
  fi
}

# Sets WINDOW and PROCESS to the active window and its owner, which must be the client.
active_client() {
  local window owner
  WINDOW=$(inside xdotool getactivewindow 2>/dev/null) || refuse "no window is active"
  PROCESS=""
  while read -r window owner; do
    if [[ $window == "$WINDOW" ]]; then PROCESS=$owner; fi
  done < <(client_windows)
  [[ -n $PROCESS ]] || refuse "the active window does not belong to the client"
}

# test_channel <link or title>: what linux-channel.py says for the client in PROCESS.
test_channel() {
  python3 -I "$HERE/linux-channel.py" "$(variable_of "$PROCESS" LIBDISCORD_DATA_DIR)" "$1"
}

# Sets TITLE to the title that only the test channel has.
shows_test_channel() {
  TITLE=$(test_channel title) || return 1
  [[ $(shown_title) == "$TITLE" ]]
}

shown_title() { inside xdotool getwindowname "$WINDOW" 2>/dev/null; }

# Opens the test channel through its own address, which a second start hands to the running client.
cmd_channel() {
  local link program entry
  (($# == 0)) || usage "channel takes no arguments"
  take_control -s
  require_running
  active_client
  link=$(test_channel link) || refuse "the test channel cannot be opened"
  program=$(readlink "/proc/$PROCESS/exe")
  ENVIRONMENT=()
  while IFS= read -r -d '' entry; do
    [[ $entry == @("$MARK="|LD_)* ]] || ENVIRONMENT+=("$entry")
  done <"/proc/$PROCESS/environ"
  launch client link "$program" "$link" </dev/null >/dev/null 2>&1 || fail "the program did not start"
  release CONTROL
  # Quiet while it waits; the last try gives the reason.
  wait_for 20 - shows_test_channel 2>/dev/null || shows_test_channel || fail "the client does not show the test channel"
  echo "the test channel is open"
}

# require_guard <yes or no>: the client in PROCESS has Lyracord and guards the user's test channel, and
# with "yes" its window shows that channel. Sets TITLE, which `deliver` compares again.
require_guard() {
  local channel
  channel=$(<"$HOME/.config/lyracord-qa/channel") || refuse "the test channel is not known"
  [[ $channel =~ ^[0-9]+$ ]] || refuse "the file of the test channel holds no channel id"
  grep -qzxF "LYRACORD_QA_CHANNEL=$channel" "/proc/$PROCESS/environ" &&
    grep -q '/liblyracord\.so' "/proc/$PROCESS/maps" ||
    refuse "the client runs without Lyracord and the user's test channel in LYRACORD_QA_CHANNEL"
  if [[ $1 == yes ]]; then
    shows_test_channel || refuse "the client does not show the test channel, run channel first"
  else
    TITLE=$(shown_title) && [[ -n $TITLE ]] || refuse "the title of the client's window cannot be read"
  fi
}

# deliver <xdotool arguments>: the only place that sends input. The window and its title must still be
# those that were checked.
deliver() {
  [[ $(inside xdotool getactivewindow 2>/dev/null) == "$WINDOW" && $(shown_title) == "$TITLE" ]] ||
    refuse "the client's window changed after the check"
  inside xdotool "$@"
}

# Prints the value of a line "<name>=<value>" of xdotool's shell output.
field() { sed -n "s/^$1=//p" <<<"$2"; }

# Prints "<left> <top> <right> <bottom>" of a window.
edges() {
  local place x y
  place=$(inside xdotool getwindowgeometry --shell "$1")
  x=$(field X "$place") y=$(field Y "$place")
  echo "$x $y $((x + $(field WIDTH "$place"))) $((y + $(field HEIGHT "$place")))"
}

# point_at <window> <x> <y>: moves the pointer there, if the client is what the display shows there.
point_at() {
  local x=$((10#$2)) y=$((10#$3)) place top left upper right lower l u r b
  ((x < WIDTH && y < HEIGHT)) || refuse "the point is outside the display"
  # On its own line, so that a refusal ends the script.
  place=$(deliver mousemove "$x" "$y" getmouselocation --shell)
  top=$(field WINDOW "$place")
  # A menu of the client is a window of its own.
  if [[ $'\n'$(client_windows) == *$'\n'"$top "* ]]; then return; fi
  # Otherwise it must be the frame that openbox put around the active window, and the point inside it.
  read -r left upper right lower < <(edges "$1")
  read -r l u r b < <(edges "$top")
  ((x >= left && y >= upper && x < right && y < lower && l <= left && u <= upper && r >= right && b >= lower)) ||
    refuse "the point $2 $3 does not show the client"
}

cmd_input() {
  local check=yes kind i
  if [[ ${1:-} == --channel-not-checked ]]; then
    check=no
    shift
  fi
  kind=${1:-}
  [[ $kind,$# =~ ^(key,2|type,2|click,[34]|drag,5|resize,3)$ ]] ||
    usage "input needs key, type, click, drag or resize"
  shift
  case $kind in
    key) [[ $1 =~ ^[A-Za-z0-9_+]+$ ]] || usage "not a key name" ;;
    # A line break would send the line, and the rest would go to whatever is open then.
    type) [[ $1 =~ ^[[:print:]]+$ ]] || refuse "the text is empty or holds a line break or another control character" ;;
    *) [[ "$*" =~ ^[0-9]{1,4}(\ [0-9]{1,4})+$ ]] || usage "$kind needs numbers" ;;
  esac
  if [[ $kind == click ]]; then [[ ${3:-1} == [1-5] ]] || usage "the button is 1 to 5"; fi
  # What this lets through can reach a conversation, so it is as little as possible: nothing that writes,
  # and no key that presses or changes what happens to have the focus.
  if [[ $check == no ]]; then
    case $kind,$1 in
      key,Escape | resize,*) ;;
      click,*) [[ ${3:-1} == [145] ]] || refuse "only the left button and the wheel work without the checked test channel" ;;
      *) refuse "this input needs the checked test channel" ;;
    esac
  fi
  require_running
  active_client
  require_guard "$check"
  case $kind in
    key) deliver key --clearmodifiers "$1" ;;
    type)
      # In short pieces, so that a longer text stops when the window changes on the way.
      for ((i = 0; i < ${#1}; i += 10)); do
        printf %s "${1:i:10}" | deliver type --clearmodifiers --delay 20 --file -
      done
      ;;
    click)
      point_at "$WINDOW" "$1" "$2"
      deliver click "${3:-1}"
      ;;
    drag)
      # Both ends are checked before the button goes down.
      point_at "$WINDOW" "$3" "$4"
      point_at "$WINDOW" "$1" "$2"
      deliver mousedown 1 mousemove --sync "$((10#$3))" "$((10#$4))" mouseup 1
      ;;
    resize) deliver windowsize --sync "$WINDOW" "$1" "$2" ;;
  esac
}

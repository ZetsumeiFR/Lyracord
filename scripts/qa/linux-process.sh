# shellcheck shell=bash
# Which processes belong to the QA session, and how they are started and ended.
#
# Every program gets a marker in its environment that only its descendants inherit. Because a
# program can overwrite or hide its environment, its process id, start time and path are also
# written to $SESSION/processes. Children of either are found through their parents.

readonly MARK=LYRACORD_QA_SESSION
readonly BOOT=/proc/sys/kernel/random/boot_id

# wait_for <seconds> <process id or -> <check ...>: until the check passes. Gives up at the limit,
# or as soon as the process has ended.
wait_for() {
  local end=$((SECONDS + $1)) process=$2
  shift 2
  until "$@"; do
    [[ $process == - ]] || identity "$process" >/dev/null || return 1
    ((SECONDS < end)) || return 1
    sleep 0.05
  done
}

# Prints "<start time> <path>". The path is "-" when the kernel hides it. Fails for an ended process.
identity() {
  local stat path fields
  { stat=$(<"/proc/$1/stat"); } 2>/dev/null || return 1
  # The name, in parentheses, may itself hold spaces and parentheses.
  read -ra fields <<<"${stat##*) }"
  [[ ${fields[0]} != [ZX] ]] || return 1
  path=$(readlink "/proc/$1/exe" 2>/dev/null) || path=-
  printf '%s %s\n' "${fields[19]}" "${path% (deleted)}"
}

# Prints "<process id> <start time> <path>" for every living process of the session that has the
# role (client, tool or service), or for all of them.
ours() {
  [[ -s $SESSION/id ]] || return 0
  local id role name process recorded roots found
  local -a marks=()
  id=$(<"$SESSION/id")
  for role in client tool service; do
    if [[ $1 == all || $1 == "$role" ]]; then marks+=(-e "$MARK=$id:$role"); fi
  done
  roots=$(grep -lzxF "${marks[@]}" /proc/[0-9]*/environ 2>/dev/null | cut -d/ -f3) || true
  if [[ -s $SESSION/processes && $(<"$SESSION/boot") == "$(<"$BOOT")" ]]; then
    while read -r role name process recorded; do
      if [[ $1 == all || $1 == "$role" ]] && is_same "$process" "$recorded"; then roots+=" $process"; fi
    done <"$SESSION/processes"
  fi
  found=$(ps -eo pid=,ppid= | awk -v roots="${roots//$'\n'/ }" '
    BEGIN { n = split(roots, list, " "); for (i = 1; i <= n; i++) own[list[i]] = 1 }
    { parent[$1] = $2 }
    END { for (p in parent) { q = p; while (q in parent && !(q in own)) q = parent[q]; if (q in own) print p } }')
  for process in $found; do
    if recorded=$(identity "$process"); then printf '%s %s\n' "$process" "$recorded"; fi
  done
}

# variable_of <process id> <name>: a value from the environment the process was started with.
variable_of() { { tr '\0' '\n' <"/proc/$1/environ"; } 2>/dev/null | sed -n "s/^$2=//p" || true; }

is_same() { [[ $(identity "$1") == "$2" ]]; }

executed() {
  identity "$1" >/dev/null || return 0
  grep -qzxF "$MARK=$2" "/proc/$1/environ" 2>/dev/null
  # 2: the kernel hides the environment, which it does only after a privileged program has started.
  [[ $? != 1 ]]
}

# launch <role> <name> <program> [arguments]: starts the program with $ENVIRONMENT and nothing else,
# with the standard streams of the caller. Sets LAUNCHED. Fails if it does not start.
launch() {
  local role=$1 name=$2 mark known
  mark="$(<"$SESSION/id"):$role"
  shift 2
  # shellcheck disable=SC2261 # The empty redirections close the lock descriptors.
  setsid env -i "${ENVIRONMENT[@]}" "$MARK=$mark" "$@" <&0 {CONTROL}>&- &
  LAUNCHED=$!
  wait_for 10 - executed "$LAUNCHED" "$mark" || return 1
  if known=$(identity "$LAUNCHED"); then
    printf '%s %s %s %s\n' "$role" "$name" "$LAUNCHED" "$known" >>"$SESSION/processes"
  fi
}

all_gone() {
  local process recorded
  while read -r process recorded; do
    if is_same "$process" "$recorded"; then return 1; fi
  done <<<"$1"
}

send_signal() {
  local process recorded
  while read -r process recorded; do
    if is_same "$process" "$recorded" && kill "-$1" "$process" 2>/dev/null; then
      echo "$1 $process ${recorded#* }"
    fi
  done <<<"$2"
}

# end_processes <role or all> <seconds before it uses force>
end_processes() {
  local group _
  for _ in 1 2 3; do
    group=$(ours "$1")
    [[ -n $group ]] || return 0
    send_signal TERM "$group"
    if ! wait_for "$2" - all_gone "$group"; then
      send_signal KILL "$group"
      wait_for 5 - all_gone "$group" || true
    fi
  done
  [[ -z $(ours "$1") ]]
}

# Processes that run from the folders of the client without proof that this session started them.
strangers() {
  local known link process
  known=$(ours all)
  while read -r link; do
    process=${link//[!0-9]/}
    if [[ $'\n'$known != *$'\n'"$process "* ]] && identity "$process" >/dev/null; then
      echo "$process $(readlink "$link" 2>/dev/null)"
    fi
  done < <(find /proc -maxdepth 2 -name exe \( -lname "$STORE/*" -o -lname "$PROFILE/*" \) 2>/dev/null)
}

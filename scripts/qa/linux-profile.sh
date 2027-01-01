# shellcheck shell=bash
# A copy of the profile, as the way back from something that could cost the sign-in in it.
#
# The copy holds that sign-in and the password of its keyring, so it stays in the private folder of the
# session. Nothing is deleted or written over here, except by `forget --delete`: every attempt gets a new
# folder, and only a copy that was compared gets the name from which `restore` takes it.

readonly KEPT="$QA/profile-kept"

cmd_profile() {
  case "$*" in
    keep) keep_profile ;;
    restore) restore_profile ;;
    forget) show_copies ;;
    "forget --delete") delete_copies ;;
    *) usage "profile needs keep, restore or forget [--delete]" ;;
  esac
}

# Holds both locks until this command ends, so that no session starts meanwhile.
take_unused_profile() {
  local found
  take_control
  [[ $(session_state) == none ]] || refuse "the session is not stopped, run stop first"
  exec {LIVE}>>"$CACHE/live.lock"
  flock -n "$LIVE" || refuse "$CACHE/live.lock is held by another live check"
  found=$(profile_users)
  [[ -z $found ]] || refuse "these processes use the profile:"$'\n'"$found"
}

# Processes with a folder of the profile in their environment, or with a file or folder of it open.
profile_users() {
  local process
  {
    grep -lzF -- "$PROFILE/" /proc/[0-9]*/environ || true
    find /proc -maxdepth 3 \( -path '/proc/[0-9]*/fd/*' -o -path '/proc/[0-9]*/cwd' -o -path '/proc/[0-9]*/exe' \) \
      \( -lname "$PROFILE" -o -lname "$PROFILE/*" \) -print || true
  } 2>/dev/null | cut -d/ -f3 | sort -u | while read -r process; do
    echo "$process $(readlink "/proc/$process/exe" 2>/dev/null)"
  done
}

has_profile() { [[ -d $PROFILE && ! -L $PROFILE ]]; }

# Everything below a folder: names, kinds, modes, owners, times, targets of links, and contents.
list_tree() (
  cd -- "$1" && {
    find . -type f -printf '%p\t%y %m %U %G %T@ %s\n' &&
      find . ! -type f -printf '%p\t%y %m %U %G %T@ %l\n' &&
      find . -type f -print0 | sort -z | xargs -0r sha256sum --
  } | sort
)

# is_listed <folder> <list>: whether the folder is exactly what the list says.
is_listed() { list_tree "$1" | cmp -s -- - "$2"; }

# Creates a new private folder and sets ASIDE to it.
make_aside() {
  local number=1
  until mkdir -m 700 -- "$QA/profile-aside.$number" 2>/dev/null; do
    [[ -e $QA/profile-aside.$number ]] || fail "$QA/profile-aside.$number cannot be made"
    number=$((number + 1))
  done
  ASIDE=$QA/profile-aside.$number
}

keep_profile() {
  take_unused_profile
  has_profile || refuse "there is no profile"
  [[ ! -e $KEPT && ! -L $KEPT ]] || refuse "there is a copy already, in $KEPT: that one is the way back, go on with it"
  make_aside
  cp -a -T -- "$PROFILE" "$ASIDE/profile" || fail "the copy is not complete, the profile is as it was; see $ASIDE"
  # The list is made after the copy, so a change in between shows as well.
  list_tree "$PROFILE" >"$ASIDE/list" && is_listed "$ASIDE/profile" "$ASIDE/list" ||
    fail "the copy differs from the profile, which is as it was; see $ASIDE"
  sync -f -- "$ASIDE" || fail "the copy is not safely on the disk; see $ASIDE"
  mv -T --no-clobber -- "$ASIDE" "$KEPT"
  echo "copy proven: $(find "$KEPT/profile" -type f -printf x | wc -c) files in $KEPT"
}

restore_profile() {
  take_unused_profile
  [[ -d $KEPT/profile && -f $KEPT/list ]] || refuse "there is no copy, $KEPT comes from keep"
  has_profile || [[ ! -e $PROFILE && ! -L $PROFILE ]] || refuse "$PROFILE is not a folder, move it away"
  make_aside
  cp -a -T -- "$KEPT/profile" "$ASIDE" || fail "the disk may be full; the profile and the copy are as they were; see $ASIDE"
  is_listed "$ASIDE" "$KEPT/list" || fail "this is not the profile that was kept, so the copy may be damaged; nothing was changed; see $ASIDE"
  sync -f -- "$ASIDE" || fail "the new profile is not safely on the disk, nothing was changed; see $ASIDE"
  if has_profile; then
    # One step: there is a whole profile at every moment.
    mv -T --exchange -- "$ASIDE" "$PROFILE"
    echo "the profile is the copy again; the one before is in $ASIDE"
  else
    mv -T --no-clobber -- "$ASIDE" "$PROFILE"
    echo "the profile is the copy again"
  fi
}

show_copies() {
  local folder
  for folder in "$KEPT" "$QA"/profile-aside.*; do
    if [[ -e $folder ]]; then du -sh -- "$folder"; fi
  done
  echo "forget --delete removes these for good, the profile stays"
}

delete_copies() {
  take_unused_profile
  has_profile || refuse "there is no profile, so a copy may be the only one; run restore first"
  rm -rf --one-file-system -- "$KEPT" "$QA"/profile-aside.*
  echo "deleted, the profile stays"
}

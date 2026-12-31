# QA on the MacBook

`bun scripts/qa/mac.ts` runs checks on an Apple Silicon MacBook through the Doriterm SDK
(`~/.agents/skills/doriterm`). The machine is `LYRACORD_MAC`, default `macbook-air`.

The MacBook is somebody's own computer. The script writes only under `~/lyracord-qa/`, never starts
or stops Discord, and never installs anything. The Mac needs a stable Rust toolchain with `clippy`
and `rustfmt` already installed; automatic installation is turned off.

## Commands

| Command | What it does |
| --- | --- |
| `sync <todo>` | Replaces `~/lyracord-qa/<todo>` with the tracked files of this checkout, including uncommitted edits. Untracked files are not sent. |
| `test <cargo test args>` | Syncs again, then runs `cargo test` there and exits with its code. |
| `exec <program> [args]` | Runs a program in the synced folder, without a shell. Binaries built there are on `PATH`. |
| `identify` | Prints `pid:start-ms` for the frontmost managed copy. Does not grant consent. |
| `shot --go-ahead <pid:start-ms> <file.png> x,y,width,height [more masks ...]` | Saves one masked window. |
| `input --go-ahead <pid:start-ms> text <string>`, `input --go-ahead <pid:start-ms> key <code> [modifiers]`, `input --go-ahead <pid:start-ms> click <x> <y>` | Sends input to that process. |
| `baseline [name]` | Records the regular Discord the first time, compares with that record afterwards. |

`<todo>` is the todo number (or `F1`, `F4`). A folder belongs to the checkout that first synced it,
identified by its full path, and recorded in `~/lyracord-qa/owners/<todo>` on the Mac. Another
checkout, even one with the same folder name, is refused; so is a folder with no recorded owner. To
hand a todo number to another checkout, remove its folder and its `owners` file on the Mac by hand.
`test` and `exec` use the folder of the last `sync` from the same checkout.

`sync` and the automatic sync in `test` build the entire archive on the Linux VM before contacting
the Mac. Git's index selects the names, but the bytes and executable bits come from the working
tree, including unstaged edits. Untracked files and locally deleted tracked files are omitted, so
the next successful sync removes stale copies. An empty selection is refused.

Only regular, unconflicted Git entries are supported. A Git-tracked symlink is refused even if the
working tree now contains a regular file there. A symlink at any directory or file, including a
dangling link, or a non-regular file such as a FIFO refuses the entire sync (exit 3). The reader
opens each component without following links relative to a pinned directory via Linux
`/proc/self/fd`, then archives bytes from the open file rather than reopening the path. This is
not a snapshot of concurrent edits: finish editing before starting a sync.

Exit codes: the remote program's own code for `test` and `exec`; 1 a baseline difference or a failed
step; 2 bad usage; 3 refused; 4 an incomplete or unusable baseline; 75 the Mac is busy (load per core above 1, under 15% memory or 10 GiB
disk free); 124 the remote command passed the 600 s limit and was ended.

Cargo's registry and build output are in `~/lyracord-qa/cargo-home` and `~/lyracord-qa/target/<todo>`,
so the first run of a todo downloads and builds everything.

## Where the runner writes

The Mac needs Bun 1.5 (`~/.bun/bin` or `PATH`). `mac-output.ts` supplies `qaPath` to both Mac
programs. It starts at the real home directory, checks each component (including `lyracord-qa`)
for ownership and type without following links, and requires the resolved path to match the
requested path under the QA root and outside both regular Discord trees. A file must be regular
and have one link. Missing directories are created one at a time; new files use exclusive creation.

| Operation | Mac writes and removals, relative to `~/lyracord-qa` |
| --- | --- |
| `sync`, including the sync in `test` | Creates `owners/` and claims `owners/<todo>` exclusively. Stages regular tracked files only under a new `.sync-<todo>.<uuid>/`, checking every parent and destination. Preserves executability, not arbitrary archive modes or links. Checks each old entry before unlink/rmdir, then checks the staging folder and vacant destination before renaming to `<todo>`. Failed staging uses the same checked cleanup. |
| `test`, `exec` | Checks the owner and working directory; creates or checks `cargo-home`, `target/<todo>` and `tmp/<todo>` before handing control to the requested program. |
| `baseline` | Opens the checked `baseline/` directory without following links, restricts permissions through the descriptor, and reads only checked references. Creates `baseline/<name>.ref` exclusively after two valid, matching passes. An interrupted write may leave an unusable record: use a new name. |
| `shot` | Checks a vacant random `shot-<uuid>.png` before capture. The Mac guard rechecks its directory and writes the masked PNG without overwriting existing files. The runner checks the file again before transfer and before unlinking it. |

These are checks on the runner's own operations, **not a sandbox** for a supplied program, Cargo,
build scripts or tests. Only run trusted code. Do not modify the tree concurrently. Path checks
and filesystem calls are separate: an actor able to swap an ancestor after the last check could
still redirect an operation. Exclusive creation protects the final name; it cannot pin its parents.
Cleanup refuses an unsafe replacement, which may leave files for manual inspection.

## shot and input

Ask the user for permission **before every live session**. Hold `flock ~/.cache/lyracord/live.lock`
throughout. Verify the isolated copy and the intended control, run `identify`, then supply its
literal result after `--go-ahead` on each command. Never automate approval. A restart invalidates
the result; a new session requires fresh consent even if the same process is still running.
Never type in a message box without the proven channel guard and `LYRACORD_QA_CHANNEL` set to the
approved test channel. Vanilla and recovery have no such guard.

Both actions refuse unless all of this holds:

- PID and launch time in milliseconds match the frontmost application;
- its exact executable matches `LYRACORD_COPY`, either
  `~/lyracord-qa/phoenix/Discord.app/Contents/MacOS/Discord` (default, todo 28) or
  `~/Library/Application Support/Lyracord/Discord.app/Contents/MacOS/Discord` (todo 12).
  Quote `~` so it expands on the Mac. Absolute Mac paths work too. These are fixed locations;
  no arbitrary `LYRACORD_HOME`, renamed copies, links below home or multiply linked executables.
  The regular app and profile are independently excluded;
- macOS already grants the permission (Screen Recording for `shot`, Accessibility for `input`). The
  script only asks whether it is granted, which shows no prompt. It never requests it.

The check and the action are one process on the Mac (`mac-guard.jxa.js`). Events are posted to the
process id (`CGEventPostToPid`), so there is no global input. `shot` captures only that window in
memory. Masks and clicks use whole points from the top left, excluding shadows. Out-of-bounds
rectangles are refused. At least one mask is required. Each is scaled outward to pixel boundaries
and painted black before encoding any PNG or writing any file. No unmasked fallback.

On the blank sign-in screen **before any input**, mask the entire QR region with margin. The
caller must know the layout first. Only the approved Lyracord surfaces, test message area or test
viewer may otherwise be visible. Mask everything else, including names and sidebars. If uncertain
about the layout or window, do not capture; use counters or sampled colors. Keep images local.

What remains open:

- Focus can change between the check and the action. The event or capture still goes to the checked
  process, which may then no longer be in front.
- Keys go to whatever has keyboard focus inside that process, not to one chosen window.
- `shot` and `click` use the process's front-most ordinary window. Its content can change after the
  check; the script cannot identify sensitive content or decide which rectangles to mask.
- The executable path is the one macOS LaunchServices reports for the running application. A file
  replaced on disk after the start is not detected.

No event has been posted and no window has
been captured on a real Mac yet, so delivery to Phoenix, clicks in particular, is unproven.

The script has no command that stops a process.

## Baseline

`baseline [name]` uses Bun on the Mac (`~/.bun/bin` or PATH). Only part names, row counts, digests
and verdicts come back: no file name, path or keychain label. The validated reference stays in
`~/lyracord-qa/baseline/<name>.ref` (format 3, owner only); subsequent captures stay in memory.
Before recording **or** comparing, the collector independently reads all six parts twice. A
difference between passes names the unstable part and returns INCOMPLETE (4), never EQUAL or a
new reference. This is not an atomic snapshot: it cannot detect a change after a part's final read
or a change undone between reads. New references omit raw helper paths. Sorted rows, not display
digests, determine equality. To start over, for
example after Discord updated itself, use a new name.

Required parts, each reported as complete or as unreadable with its reason:

- `processes`: process id and start time of each running Discord main process. Discord must be
  running, and must not be restarted before the comparison.
- `regular-signature`, `regular-files`: `codesign -dv` lines, and every entry with type, size and
  modification time, of `/Applications/Discord.app`.
- `phoenix-signature`, `phoenix-files`: the same for the Phoenix `Discord.app` of the running process
  and for any recorded one.
- `keychain`: name and modification date of the generic password records for **both**
  `discord Safe Storage` and `com.discord.libdiscord.storage.integrated`. Only attributes are listed
  (`security dump-keychain` without `-d`). Values are never read.

If any part is unreadable or empty, nothing is recorded, the result is INCOMPLETE and the exit code is 4. A part that cannot be read never counts as equal. A reference from an older format is refused the
same way. Helper processes change by themselves and are only counted.

**Not covered:** the profile data in `~/Library/Application Support/discord` outside the Phoenix app
(settings, caches, logs, local storage). macOS refuses the Doriterm host access to that folder, and
the script neither asks for the permission nor opens the folder. EQUAL says nothing about it. That a
Lyracord copy stays out of it has to be shown with `lsof` on the copy.

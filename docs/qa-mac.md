# QA on the MacBook

`bun scripts/qa/mac.ts` runs checks on an Apple Silicon MacBook through the Doriterm SDK
(`~/.agents/skills/doriterm`). The machine is `LYRACORD_MAC`, default `macbook-air`.

The MacBook is somebody's own computer. The script writes only under `~/lyracord-qa/`, never starts
or stops Discord, and never installs anything. Its companion `mac-copy.ts` starts a separate copy, after
the user agreed to that start; see [The managed Phoenix copy](#the-managed-phoenix-copy). The Mac needs a stable Rust toolchain with `clippy`
and `rustfmt` already installed; automatic installation is turned off.

## Commands

| Command | What it does |
| --- | --- |
| `sync <todo>` | Replaces `~/lyracord-qa/<todo>` with the tracked files of this checkout, including uncommitted edits. Untracked files are not sent. |
| `test <cargo test args>` | Syncs again, then runs `cargo test` there and exits with its code. |
| `exec <program> [args]` | Runs a program in the synced folder, without a shell. Binaries built there are on `PATH`. |
| `identify` | Prints `pid:start-ms` for the frontmost managed copy. Does not grant consent. |
| `shot --go-ahead <pid:start-ms> <file.png> x,y,width,height\|sign-in [more masks ...]` | Saves one masked window. `sign-in` blacks out the QR code side of the sign-in screen. |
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

The program that runs our commands on the Mac has access keys in its environment. Every script that `mac.ts` starts there, and so
every command of `test` and `exec` and the copy that `mac-copy.ts` starts, gets a short list of variables instead (`KEPT` in
`mac-scripts.ts`). `test` and `exec` refuse a command or a test that names an identifier of the regular Discord (`com.hnc.`).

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

Ask the user for permission **before every live session**. Hold `flock ~/.cache/lyracord/live-mac.lock`
throughout. The Linux session has its own `live.lock`: the two machines share no display, profile or session. Verify the isolated copy and the intended control, run `identify`, then supply its
literal result after `--go-ahead` on each command. Never automate approval. A restart invalidates
the result; a new session requires fresh consent even if the same process is still running.
Never type in a message box without the proven channel guard and `LYRACORD_QA_CHANNEL` set to the
approved test channel. Vanilla and recovery have no such guard.

Both actions refuse unless all of this holds:

- PID and start time in milliseconds match the frontmost application. The start time comes from the
  kernel (`proc_pidinfo`), because Launch Services knows none for a program started inside the sandbox.
  A missing or doubtful one refuses;
- the program path the kernel reports passes the same check as the one from Launch Services;
- its exact executable matches `LYRACORD_COPY`, either
  `~/lyracord-qa/phoenix/Discord.app/Contents/MacOS/Discord` (default, todo 28) or
  `~/Library/Application Support/Lyracord/client/Lyracord Phoenix.app/Contents/MacOS/Lyracord Phoenix` (todo 12).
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

On the blank sign-in screen **before any input**, use the mask `sign-in`. It covers everything right of
x = 560; the code was measured at x 740-1080, y 240-620 on Linux. Only the window sizes 1280x800 and
1280x801 are accepted, any other is refused before a capture. It assumes a left-to-right language. On
other screens the caller must know the layout first. Only the approved Lyracord surfaces, test message area or test
viewer may otherwise be visible. Mask everything else, including names and sidebars. If uncertain
about the layout or window, do not capture; use counters or sampled colors. Keep images local.

What remains open:

- Focus can change between the check and the action. The event or capture still goes to the checked
  process, which may then no longer be in front.
- Keys go to whatever has keyboard focus inside that process, not to one chosen window.
- `shot` and `click` use the process's front-most ordinary window. Its content can change after the
  check; the script cannot identify sensitive content or decide which rectangles to mask.
- A program file replaced on disk after the start is not detected.

One masked picture of the real sign-in screen was taken, in start B. No event has been posted to Phoenix
on a real Mac yet, so the delivery of keys and clicks is unproven.

`mac.ts` has no command that stops a process. `mac-copy.ts` below stops the managed copy only.

## The managed Phoenix copy

`mac-copy.ts` prepares, tests, starts and stops an isolated Phoenix in `~/lyracord-qa/phoenix`. It runs
on the Mac: `bun scripts/qa/mac.ts sync 28`, then
`bun scripts/qa/mac.ts exec bun scripts/qa/mac-copy.ts <command>`.

| Command | What it does |
| --- | --- |
| `prepare <package sha256>` | Downloads the official package, checks its hash and every file against `delta_manifest.json`, asks Apple's tools about the untouched bundle, then renames and signs it. Refuses if the folder exists. |
| `inspect` | Proves that no `com.hnc` identifier, group or link scheme is left and that Launch Services has no record of the copy that claims links or files. |
| `sandbox-test [--open-app]` | Tests `mac-copy.sb` with `mac-probe.m` and stand-in folders. `--open-app` also opens an own test application and proves that macOS still refuses one that asks for macOS 99. **Run it with `--open-app` after every update of macOS**, because `inspect` and `start` check only the entry. |
| `resign` | Changes one byte of the copy and signs it again, as a new version would. For start D. |
| `wipe` | Deletes everything the copy stored. Run it after the last start. |
| `rehearse` | Starts, watches and stops a harmless signed program in place of the copy, also through the real start path with its go-ahead value. |
| `plan <A-D>` | Prints the start command and its go-ahead value. Starts nothing. |
| `start <A-D> --go-ahead <value>` | Runs the copy for a bounded time, watches it and stops it. |
| `stop` | Stops the copy and makes it unstartable again. |

**Ask the user before every start.** The go-ahead value is bound to the kind of start, the signature, the
program file and the sandbox file. It is valid for 30 minutes and for one start: a used value is refused.
Printing it is not consent. `plan` and `start` verify the signature first. `start` also refuses a damaged
`watchdog.json`: run `stop`, then delete that file.

Two things keep the copy from being started without the sandbox:

- Its `Info.plist` asks for macOS 99, so macOS never opens it, whether by a double click or from another
  application. Running the program file directly, as a session does, is not affected. Measured with an own
  application.
- Outside a session its program file is not executable. During a session it has to be, because `shot` and
  `input` require it.

**The watchdog.** Before the program is unlocked, `start` starts a process of its own that belongs to no script
and no process tree. When the script ends, however it ends, or 40 seconds after the planned end, the watchdog locks the
program and stops the copy. Without a running watchdog nothing is unlocked; when it disappears, the script
stops the copy. Rehearsed with TERM, INT, HUP and KILL to the script, KILL to the watchdog, and with Doriterm
ending the whole command at its time limit.

| Start | Network | Permission prompts possible | Ends after |
| --- | --- | --- | --- |
| A window only | no | no | 60 s |
| B blank sign-in screen | yes | no | 120 s |
| C the user signs in and answers permission prompts | yes | yes | 480 s |
| D after `resign`: which permissions survived, is the sign-in gone | no | yes | 45 s |

During a start the script checks once a second and stops the copy when a file of the regular Discord or
a keychain is open in it, it started a program from outside its folder, the regular Discord started,
ended or restarted, `/Applications`, the regular app or the login items changed, a password dialog is
open, an updater is at work, macOS counts the copy as part of another program, its own data folder stays
empty for 20 seconds, the watchdog is gone, or the script was asked to end. One function decides, with one
test for each reason. At the end it prints counts of known log messages, never their text. A person
has to watch for prompts. Programs are selected by the path the kernel reports; `ps` shows a name the
program can choose.

### What the sandbox denies

Since start C the copy's own program file counts as writable, so that the client does not try to move
itself. It cannot be renamed or replaced, and the files beside it stay read-only. Starts A and B ran without
this rule.

Measured on macOS 27.3 with `sandbox-test`. "Control" is the same action outside the sandbox, which worked.

| Denied | Proof |
| --- | --- |
| Reading or writing the regular profile | stand-in folder with control; for the real folder the kernel's decision only, nothing opened |
| Reading files of the home, writing files anywhere outside `run/` | stand-in home with control; for changes through system services see below |
| Login items, `/Applications` | same rule, plus the services `smd` and `backgroundtaskmanagement` with control |
| Keychain | invented record in an own keychain file: refused, readable outside, and readable inside once only this rule is removed; three keychain services with control |
| Signals to other processes | an own process: refused, still alive, ended by the same signal from outside |
| Other programs and applications | `/usr/bin/true` and an own test application with control |
| Apple events | decision only: a real event could show a prompt |
| Permission prompts in A and B | the service `tccd` with control |
| Network in A | own local port and one HTTPS request with control |
| The regular client's `discord-ipc` sockets | own socket of that name with control |

macOS itself already refuses the test program three of the real paths (reading and writing the regular
profile, writing `/Applications`). There the control says nothing; the stand-in shows that the rule works.

Allowed and tested: its own folder, network from B on with certificate checks, Metal, a window that is
never shown, its own programs and their signals.

### System services

A change made through a system service is not a file write, so the rules for files do not stop it. Before
attempt 2 the copy could have written the settings of any application of the user, the regular Discord's
included. No start did: that file is older than the starts. Of 2089 services that a program of the
user can reach, start C now closes 369 and the others 462.

| Area | What it could change | Decision | Proof |
| --- | --- | --- | --- |
| Settings (`cfprefsd`) | settings of every application | write only the domain `dev.lyracord.phoenix-copy`; read that, the user's general settings and Apple's | invented domains, control outside |
| Launch Services (`lsd*`) | default applications, registrations, opening links | closed, except reading the list (`lsd.mapdb`), which AppKit needs | services, control outside |
| `launchservicesd`, `coreservicesd` | the copy's own entry as a running application | open: no window without them | - |
| Login items, jobs (`smd`, `backgroundtaskmanagement*`, `loginitemregisterd`, `job-creation`) | programs that start by themselves | closed | services, control outside |
| Shared file lists (`sharedfilelistd*`) | recent and favorite items | closed | service |
| Clipboard (`pasteboard*`) | what the user copied | closed | an own pasteboard; the clipboard was not touched |
| Distributed notifications | what other programs do | closed in both directions; the rule for posting alone did not stop one | own listener, control outside |
| Darwin notifications (`notify_post`), system-wide and only a name | what programs that listen for that name do | open | a program outside heard one sent from inside |
| Apple events, automation | other applications | closed | decision only |
| Notifications (`usernotifications*`, `usernoted*`) | prompt and entries in the notification center | closed in A and B; open in C and D, in the copy's name | service, control outside |
| Dialogs in the system's name, do not disturb, notification center settings | what the user sees | closed | services, control outside |
| Permissions (`tccd`) | prompts in the copy's name, for any permission | closed in A and B; open in C and D | service, control outside |
| Keychain, authorization (`securityd*`, `SecurityServer`, `authorization-right-obtain`) | stored secrets, administrator rights | closed | invented record; `authd` itself stays reachable, the right is refused by rule and was not tried |
| Accounts, contacts, calendars, photos, mail, iCloud, Siri, shortcuts, handoff | personal data | closed by name | one service for some areas |
| Disks, backups, file coordination, file providers | other programs' files, mounted disks | closed | services, control outside |
| Installation, updates, device management, wallpaper, screen sharing, Safari | the system and other applications | closed by name | one service for some areas |
| Sound, camera (`audiohald`, `cameracaptured`) | volume and the chosen device of the system | open: needed for the tests in C | - |
| Dock (`dock.server`) | the copy's own icon | open | - |
| Cookies and downloads (`nsurlsessiond`, Apple's web view processes) | a cookie file named after the copy | open; see "Files outside the copy's folder" | - |
| Keyboard state, accessibility of the own window | nothing by itself | open; controlling others needs a permission | - |
| Bluetooth, network settings, printing | devices | open; changes need a permission or an administrator | not tried |

About 1700 further services stay reachable and were not examined one by one. The client is the official program,
so the rules aim at changes by accident, not at an attacker. Closing everything except a list would be
stronger; what the client needs is not known without a start, so this was not done.

### The starter

macOS gives a program the permissions of whatever started it, and asks in that name. Measured with an own
program: started through Doriterm it had the Doriterm host's screen recording, accessibility and microphone
permission, without a prompt. `mac-starter.c` makes the program responsible for itself; then none of them
reaches it. In starts C and D macOS named the copy itself as the responsible program.

The starter uses `responsibility_spawnattrs_setdisclaim`, which **is not public**. It is for these test
scripts only; a test in `mac-copy.test.ts` fails when a crate uses it.

### What start A showed

Phoenix 2.0.102170 runs and draws its sign-in screen in this sandbox without network. The files it wrote
itself went to `run/`.

- **The client tried to move itself to `/Applications`, and the sandbox refused it.** It does so only when all
  of this holds: it runs outside a Discord install, its own program file is not writable (`access` with
  `W_OK`), and it is not already in an Applications folder. The sandbox of starts A and B made the file
  read-only, so the sandbox caused the attempt. The conditions come from reading the program; starts C and
  D, where the file counted as writable, showed no attempt. The code moves an existing application of the
  same name to the Trash first.
- It asks the keychain service once even with `--secrets file`. The record it would use is the regular
  Discord's `com.discord.libdiscord.storage.integrated`.
- macOS services write outside `run/` for the copy: a settings file (see "Files outside the copy's folder")
  and a Launch Services record without a link scheme. Remove both when the copy is removed.
- Without network it logs "single instance: running without it", because that check needs a local port.

### What start B showed

With network the sign-in screen and its QR code are ready about 1.5 seconds after the start. The
single-instance check works and updates stay off. No web view was opened.

- A red banner says when the build expires. It is expected, and not a reason to stop.
- macOS counted the copy as part of the program that started it. Starts C and D therefore use the starter.

### What starts C and D showed

The user signed in by QR code. Discord asked for a captcha; it loaded in the window and was verified
four seconds later. Whether the user had to do anything for it is not known.
macOS asked for microphone and camera in the copy's own name, and both worked. Nothing in the system log
shows a prompt for another program. The client no longer tried to move itself.

Start D ran with one changed byte and a new ad hoc signature. It showed the sign-in screen although the data
of start C was still there, so the sign-in had not been stored. macOS refused the two permissions, because
the new signature did not match the one they were given to.

- The client's own file `device_prefs.json` said "denied" although microphone and camera worked. Do not rely
  on it; read the system log of `tccd`.

### Files outside the copy's folder

macOS writes two files for the copy into the real home, named after its identifier. Expect both after every
signed-in start. `wipe` does not remove them, so a clean-up after tests and the uninstaller (todo 22) have to:

| File | Seen |
| --- | --- |
| `~/Library/HTTPStorages/dev.lyracord.phoenix-copy.binarycookies` | first in start C, at the time of the sign-in |
| `~/Library/Preferences/dev.lyracord.phoenix-copy.plist` | since start A, also without a sign-in |

Delete them only while the copy is not running, each by its exact name, after checking that it is an ordinary
file of the user and not a link. Remove the settings with `defaults delete dev.lyracord.phoenix-copy`, because
the preferences service could write the file back. The cookie file can hold account data: never read or copy
it. Both were deleted this way after start D, with the user's consent. The product has another identifier, so
its files have other names.

### What re-signing and the test sandbox cost

"Measured" was seen in a start, in macOS's log or with an own program; "expected" follows from the signature or the program and was
not tried.

| # | Loss | Cause | State |
| --- | --- | --- | --- |
| 1 | The sign-in is not kept | `--secrets file` keeps it in memory, and the sandbox closes the keychain | measured: client's log line in C, sign-in screen in D |
| 2 | Microphone permission after a new signature | the permission is bound to the exact program | measured: macOS logged that the signature does not match. Whether it asks again was not seen |
| 3 | Camera permission after a new signature | same | measured, same limit |
| 4 | Keyboard monitoring permission after a new signature | same | measured, same limit |
| 5 | Krisp noise suppression | the client checks for Discord's signature | measured: client's log; it offers its standard suppression |
| 6 | Keychain groups of Discord | need Discord's signature | measured: not in the signature |
| 7 | Passkeys for discord.com | associated domain needs Discord's signature | expected |
| 8 | Communication notifications | entitlement needs Discord's signature | expected |
| 9 | Persistent voice-encryption keys | use one of the keychain groups | expected |
| 10 | Links open no browser, files of the home cannot be attached | test sandbox only | measured with own programs |
| 11 | Web views of the bundled web framework | a process in this sandbox cannot create a second one; test sandbox only | expected; Apple's own web view works, and the captcha used a native one |
| 12 | Clipboard, distributed notifications from other applications, for example about a changed appearance | test sandbox only, since attempt 2 | measured with own programs |
| - | Screen sharing, notifications, voice calls | | not tested |

### Facts about the starts

- **Both clients ran at the same time.** The regular Discord ran during all four starts with the same process, and its baseline stayed
  EQUAL.
- **Build:** 2.0.102170, commit time 2026-12-22 22:20 UTC. It should expire about 2027-01-05 23:20 local time. That is calculated from 14 days,
  which fit the banner of the Linux build; the number in the banner of this copy was not read.
- **Updates of the re-signed copy:** off, because it is outside a Discord install. This build ignores `DISCORD_DESKTOP_UPDATER`.
- **Updates of an unmodified copy:** not known. A copy with Discord's own signature was never started. By reading the program the same rule about
  the install should apply to it.
- **The comparison with Discord's original signature (IS-8) was not run.** That copy could read the regular client's keychain groups without a
  prompt, so it would need a second macOS account. Whether the user wants that or drops it is open. Until then nothing here separates a
  loss caused by the signature from a fault of the client itself.

### Limits

- **The client was not started with the sandbox rules of attempt 2** (system services, settings). Own programs show that a window, graphics, network,
  Apple's web view, camera and audio devices still work with them. The next start has to show it for the client.
- If the script and the watchdog are both killed at the same moment, the copy keeps running and its program stays executable. A double click
  still does not open it.
- `lsof` misses files that are opened and closed between two looks. The proof that a start stayed out of the regular profile is the sandbox
  rule, together with no logged refusal for it; `lsof` only adds to that.
- Opening and unregistering the test application makes the system's Shortcuts service busy for a minute or
  two. Do not run `sandbox-test --open-app` right before a start.
- `sandbox-exec` is deprecated by Apple.
- The media library still contains the name of one Discord keychain group, which it can no longer use.
- `baseline` lists file keychains only. A change in the data protection keychain is invisible to it, and so is one in the regular Discord's
  settings file.

### What the product has to solve (todo 12)

The product has no sandbox like this one. What the starts and the reading of the program showed:

| To solve | What is known | What is open |
| --- | --- | --- |
| A keychain record of its own | The record name does not follow the bundle identifier. Outside an install it is the regular Discord's `com.discord.libdiscord.storage.integrated`. The program uses four calls: `SecItemAdd`, `SecItemCopyMatching`, `SecItemUpdate`, `SecItemDelete`. `--secrets file` avoids the keychain, except for one probe at the start, and keeps the sign-in in memory only. | Redirecting the four calls, first with an invented record. If that part does not load, start with `--secrets file`. Whether macOS asks again for the own record after a new signature. |
| A signature that survives updates | An ad hoc signature is bound to the exact program. After one changed byte macOS logged that the signature no longer matches the permissions for microphone, camera and keyboard monitoring. A new prompt was not seen. | Whether a local signing identity keeps permissions and the keychain record. It needs the user's consent and was not tried. |
| A public way to start | A program started by another one gets that one's permissions and its name in prompts. The function used here is not public. | Launch Services (`NSWorkspace.openApplication`, or `open` with `--env` and `--args`) should make the copy responsible for itself. Not measured. |
| The writable program file | The client moves itself to `/Applications` when its program file is not writable. No attempt when it counted as writable. | Check it before every start, remove the quarantine mark, and name the bundle `Lyracord Phoenix.app`, so that a move could not hit the regular application. The fixed path in `mac-guard.jxa.js` changes with it. No start outside the sandbox was made. |
| Krisp noise suppression | The client checks that it is signed by Discord and otherwise offers its standard suppression. | No way is known that keeps it with another signature. Tell the user. |
| Keeping apart without this sandbox | Only the own identifier and `HOME` keep settings and files apart; nothing stops the client from writing elsewhere. | What the product can enforce by itself. |
| Loading the library | The copy keeps the hardened runtime and allows foreign libraries (`disable-library-validation`). | `DYLD_INSERT_LIBRARIES` also needs the entitlement `allow-dyld-environment-variables`, which this copy does not have. |
| Files outside the data folder | The login item is found through `HOME`. With the real `HOME`, switching off "open at startup" in the copy could remove the regular Discord's item (read in the program, not tried). Preferences and cookies go to the real home, under the own identifier. | Keep a private `HOME`; remove the two files, the Launch Services record and the permission entries on uninstall. |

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

## A visit

A visit starts the product's own copy while the user is there. `mac-visit.ts` runs on the Mac. Everything of it lies in
`~/lyracord-qa/visit`, the copy's data included.

**State: prepared, not yet asked for.** The copy's own sandbox now keeps it away from the regular Discord; see
[macos-copy.md](macos-copy.md#the-sandbox). Ask the user before every visit.

### How a step works

`launch`, `dock`, `handover` and `resign` need a go-ahead value, as `mac-copy.ts start` does: `plan <step> [arguments]` prints it, **then ask
the user**, then run the step with `--go-ahead <value>`. A value is valid for 30 minutes and for one use. It is bound to the step and its
arguments, to the launcher, the library, the guard, the compile helper and the stored builds, and to the signature of the copy, which
is verified first. `stop` never needs one.

`mac.ts exec` ends a command and all it started after 600 seconds. So `launch` leaves the launcher, the copy and a watcher behind
that belong to no command, and returns when the copy runs.

The watcher looks from before the start, without a pause, and ends the copy when

- a file of the regular Discord, another keychain, or a file of the home that is not in `EXPECTED` (`mac-visit-look.ts`) is open in it;
- two looks in a row failed: `lsof` did not answer within five seconds, or said nothing about a program of the copy that runs;
- one of the reasons of `mac-copy.ts` holds (`verdict` in `mac-copy-watch.ts`): the regular Discord started, ended or restarted; `/Applications`,
  the regular app or the login items changed; macOS counts the copy as part of another program; the copy started a program from outside
  its folder; a password dialog is open; an updater is at work; the data folder stays empty for 20 seconds; the watchdog is gone;
- an hour has passed.

**Nobody starts the copy unwatched.** Outside a step its program is not executable, so a click in the Dock starts nothing; macOS may
say that it cannot be opened. Only the
watcher allows a start, after its first look, and starts the launcher itself. `dock` starts the watcher alone and waits five minutes for the click. The watchdog
of `mac-copy.ts` watches the watcher: when either dies, the other locks and ends the copy. A watcher that has not looked for 15 seconds counts as dead, so
the copy can also end when the Mac wakes up. A watcher that waits for a start ends when the launcher
has ended, after five minutes, or on `stop`.

Limits: a file that is opened and closed between two looks is not seen (about eight looks a second). When the watcher and the watchdog are killed at the
same moment, the copy goes on; `status` says so and `stop` ends it.

### What replaces the sandbox of `mac-copy.ts`

The guard sets up a sandbox in every start of the copy. [macos-copy.md](macos-copy.md#the-sandbox) says what it refuses to whom, and what stays open.
It is smaller than the one of `mac-copy.ts`, because people use the copy. "Watched" means that the copy is ended after the fact.

| The sandbox of `mac-copy.ts` refused | In a visit |
| --- | --- |
| Reading and writing the regular profile | **refused** by the copy's sandbox, for the web framework's helpers by Chromium's; also watched |
| Writing the settings of other applications, reading the regular client's | **refused** |
| The regular client's keychain record | **refused** by the guard, and to the helpers by the sandbox |
| `/Applications`, signals to other programs | **refused** |
| Login items | `HOME` is the copy's own, and the folder is watched. Services for login items are open: answer "No", and look in System Settings afterwards |
| Reading other files of the home | watched: the user has to be able to attach files |
| Programs from outside | watched |
| Apple events | macOS asks before an application is controlled |
| The regular client's `discord-ipc` sockets | open: a game may show its status in the other client |
| Links of Discord | the guard refuses, and `after` compares the program for them |
| Clipboard, notifications between programs, contacts, calendars, disks, installation | open, as for every application; macOS asks for personal data |
| A double click starts nothing | the same lock |

### The plan

One person at the Mac, one at the terminal (`M` is `bun scripts/qa/mac.ts`, `V` is `bun scripts/qa/mac.ts exec bun scripts/qa/mac-visit.ts`). Hold
`flock ~/.cache/lyracord/live-mac.lock`. **The Mac is on mains power** (`M exec pmset -g batt` says `AC Power`) and stays awake: `caffeinate -di` runs in
a terminal window of its own on the Mac until the visit is over (not through `mac.ts exec`, which ends it after 600 seconds). No voice call. Before each `plan`, say what will happen; **only a clear yes counts**.

Preparation, without the user and without a start:

```sh
M sync 12
M exec cargo build --release -p lyracord-cli -p lyracord-loader -p lyracord-guard-library --features lyracord-loader/qa
V prepare release
M exec cargo run --release -p lyracord-phoenix --example phoenix-store -- fetch osx-arm64 '<home>/lyracord-qa/visit/phoenix'
M baseline visit
V before
V records
```

| Step | Commands | The user | Good when |
| --- | --- | --- | --- |
| 1 First start, without Lyracord | `V plan launch --vanilla`, yes, `V launch --go-ahead <value> --vanilla`, `V status` | looks, touches nothing | sign-in screen 1, signed in 0, nobody's account. Only note whether web helpers run: none is fine here, step 4 decides |
| 2 The sentence | none; read it out | answers "yes, I understand" | otherwise `V stop`, and the visit is over |
| 3 Sign-in | `V status`, `V records` | scans the code, solves a captcha | signed in 1; one new record `dev.lyracord.phoenix.<code>.*`, the others as before |
| 4 Permissions | `V status` | tries microphone and camera in the settings, clicks a web link; opens an activity **made by Discord** from the app launcher, alone in the test channel, and says when the page shows | both work, the link opens the browser; `V status` **while the page is open**: the web helpers run |
| 5 With Lyracord, and a second start | the user quits; `W plan launch`, yes, `W launch --go-ahead <value>`; `V plan handover`, yes, `V handover --go-ahead <value>`; `V status` after 30 seconds, then once more | quits, later looks at the window and types into the search field | still signed in; the table below; handed over, no window |
| 6 Quit with waiting work | none | quits while the copy runs | `V status`: launcher ended with 0; no new crash report |
| 7 New signature, without the frame | `V plan resign`, yes, `V resign --go-ahead <value>`; `X plan launch`, yes, `X launch --go-ahead <value>`; `V status` | tries microphone and camera again | still signed in, macOS asks again; `frame: missing`, self-test passed with `"frame":"next"` |
| 8 Dock | the user quits; `V plan dock`, yes, `V dock --go-ahead <value>` | clicks the icon after "the copy can be started now" | runs and is watched |
| 9 End | `V stop`, `V after`, `V records`, `M baseline visit` | quits | `after` lists only files of Lyracord; EQUAL |

`W` and `X` are `V` with the test switches of todo 29: `M exec env LYRACORD_QA_SELF_TEST=waiting bun scripts/qa/mac-visit.ts`, and for `X`
also `LYRACORD_QA_MISSING=frame`. A value is bound to them.

**The web framework's helpers** (`Discord Helper`, `(GPU)`, `(Renderer)`) are what only the real client can show about the sandbox. The client starts them only for pages
inside its window, such as activities, and the sign-in does not need them. So step 1 only looks, and step 4 decides:

- a page was opened and they run: the way out of our sandbox works with the real client;
- a page was opened and none runs, or the page stays empty: it does not work. Go on, because nothing of the regular client depends on it, but pages inside the client are
  then an open point of todo 12;
- no page was opened: note "not tested", and go on.

The activity has to be one made by Discord, because others ask for access to the account. If it joins a voice channel, the user leaves that afterwards.

What `status` has to say in step 5 (todo 29, part B):

| Question | Answer in `status` |
| --- | --- |
| Do the three parts work | `allocator`, `interface-thread` and `frame` active; self-test `passed`, `values` 10000, `closures` 1000, `frame` asked |
| Does the allocator give what was asked for (`malloc_size`) | `allocator: active`: the library compares three blocks at every start, one of them with an alignment of 64, and otherwise names the reason |
| Does the hook engine accept `queue_effect` in the signed copy | `frame: active`; otherwise the reason of the engine |
| Is the client well | `healthy: yes` after 30 seconds, 0 panics |
| Quit with work waiting | `"waiting":20` before, then step 6 |
| Does the picture change after a refresh | `frame_ms` shows that the client drew everything again. Nothing looks different, because nothing of Lyracord changes a color yet: todo 17 sees it first. The user says whether the window stays whole |

A crash inside the client sends Discord a report of its own, as every crash of the client does.

The sentence of step 2: "Any program that you run can read the sign-in of this copy without a question from macOS. For your regular Discord
macOS would ask first. Is that all right for you?"

What the user answers:

| Question of macOS or of the client | Answer |
| --- | --- |
| microphone, camera, for "Lyracord Phoenix" | Allow |
| the same for any other name | Don't Allow, and stop |
| keychain, "confidential information", a password | Deny or Cancel, and stop |
| data of other applications | Don't Allow. Tell us: the sandbox should have refused it before macOS asks |
| "Move to Applications" | No |
| open at login, be the program for Discord links, control another application | No |
| keystrokes, screen recording, notifications, local network | No is right; nothing of the visit needs them |

**If the watcher ends the copy**, the visit is over, also when the file it names is harmless, such as one that macOS opens in every application. Thank the user and
let them go: nobody waits while a list is changed. Look at the file afterwards, add it to `EXPECTED` with its reason, and ask for a new visit.

Stop at once (`V stop`) when one of the answers above says so, an account shows before the sign-in, the regular Discord changes, closes or
comes to the front, a window says "was not started", `status` ends with 1, or `baseline` is not EQUAL.

**The user alone** ends everything by quitting "Lyracord Phoenix" (Command-Q; if it hangs, Option-Command-Esc, "Lyracord Phoenix", Force
Quit). Within seconds the watcher ends and locks the copy; nothing of it runs or can be started after that. Logging out ends it too. Nothing
depends on the connection to the other person.

**Afterwards** the copy stays signed in, locked, in `~/lyracord-qa/visit`. To remove the sign-in: in the regular Discord, Settings, Devices, log out
the one named like this visit. The folder, its keychain record and the files named in
[macos-copy.md](macos-copy.md#what-the-copy-leaves-outside-its-folders) are removed only after the user said so.

The tests of `launch-mac` rehearse every step with a stand-in, except `prepare`, `records` and what only the real client does.

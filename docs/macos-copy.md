# The client's copy on macOS

On Linux, `lyracord launch` starts the stored build itself. On macOS that would be a second regular Discord to the
system: same identifier, same links, same permissions, same groups in the keychain. So Lyracord makes a copy of the
verified build and starts that. The regular `/Applications/Discord.app` is neither read nor changed nor started.

**State:** proven with stand-ins on a Mac, and the copy of the real build was made and checked. The real client has not
been started from this copy yet.

The module comments hold the details: `lyracord-macos` (making, checking and starting the copy),
`lyracord-guard` (the rules) and `lyracord-guard-library` (what runs inside the copy).

## Where everything is

Below `~/Library/Application Support/Lyracord`, or `LYRACORD_HOME`:

| Path | What |
| --- | --- |
| `phoenix/` | the store, with the build as Discord signed it |
| `client/Lyracord Phoenix.app` | the copy, signed on this Mac, identifier `dev.lyracord.phoenix` |
| `client/copy.json` | what the copy is made of, and the hash of its code |
| `client/library` | a link to Lyracord's library; missing after `--vanilla` and in recovery |
| `client.new/` | only while a copy is made, or after an interruption; the next start removes it |
| `discord/`, `home/` | the copy's data and its `HOME` |

Lyracord's library and the compile helper stay beside each other outside the copy, in `lib` and `libexec` of the
installation. The signature covers everything inside the copy, and a new signature costs the user their permissions, so
an update of Lyracord alone must not need one. The linker signs the helper, and `build.rs` takes its hash after that;
nothing may sign or strip it later.

## The guard

The copy's program lists `liblyracordguard.dylib` among the libraries it needs. macOS does not start the program without
it, whoever asks: the launcher, `--vanilla`, recovery, the Dock, or the client itself. The guard

- gives every keychain request of the client the name of a record of this copy, and refuses what it does not know;
- answers `HOME` and `LIBDISCORD_DATA_DIR` for the client and its helpers, without touching the real environment,
  which macOS passes on to every program that the client opens;
- loads the library that `client/library` leads to, and lets the client start when that fails;
- calls the library before `_exit`;
- refuses to make the copy the program for Discord's links;
- sets up a small sandbox that keeps the copy away from a regular Discord; see below.

When it cannot keep the sign-in or the files apart, the program ends with code 117 before any code of the client runs, and a small
window says why. Before each start, `lyracord launch` runs the program once just up to that point
(`LYRACORD_TASK=check`) and tells the user itself. A new copy takes the place of the old one only after that.

Only `getenv` is answered. `NSHomeDirectory`, `NSSearchPathForDirectoriesInDomains` and `~` in a path still give the
user's real home. The client imports the first, its web framework both. So the sandbox names the regular client's places there.

### The sandbox

Since a copy can only ask macOS nicely where its folders are, the guard also sets up a sandbox (`lyracord_guard::apart`). It begins
before the client's code, in every start: with Lyracord, `--vanilla`, recovery, from the Dock, after the client starts itself again, and
for each task of the sign-in's hand-over. It refuses what would touch a regular Discord, and nothing else.

| Refused | To whom | By | Proof, with a stand-in |
| --- | --- | --- | --- |
| The regular client's places; [the list](#the-places-of-a-regular-discord) is below. To look, read, write, create, or pass on | client and helpers | our sandbox | `the_files_of_the_regular_client_are_out_of_reach` |
| The same places in the user's library. To read, write or create; **not** to look whether something is there | the web framework's helpers | Chromium's sandbox | its own rules, taken from 2.0.102170 and run against invented files |
| Writing any setting but the copy's own, reading the regular client's | client and helpers | our sandbox; the service obeys because the setting **and** its file are refused, one alone does nothing | `only_the_settings_of_the_copy_can_be_written` |
| The regular client's keychain record | client | the guard, for each request | `no_request_reaches_the_record_of_the_regular_client` |
| The keychain as a whole | helpers, and every program that the client starts itself | our sandbox | `no_helper_reaches_the_keychain` |
| Changing the record | the web framework's network helper | Chromium's sandbox | as above |
| Writing in `/Applications`, signals to other programs | client and helpers | our sandbox | `applications_and_other_programs_are_left_alone` |

Without it, macOS itself would stop another program from reading the record, but not from **writing over it**, without a question
(measured with a keychain file of the test).

**What stays open.** Everything a user expects: files they choose, downloads, clipboard, links, notifications, microphone, camera, screen,
network. And, towards a regular Discord:

- the local connection for games (`discord-ipc`): both use the same folder for temporary files, so a game may show its status in either client;
- the web framework's helpers can see **that** a file of the regular Discord is there, how large it is and its dates. They cannot open it;
- its network helper can see that the sign-in record exists, not what is in it;
- its graphics helper can read the settings of any application. It can also read, change and delete what programs keep for a while in the two folders that macOS
  gives each user for that (caches and temporary files of the system, not `~/Library`). The regular Discord has folders there too: by their
  names prepared graphics and working folders of its web views. What is in them was not looked at.
  The same is true in every browser built on Chromium: its published rules
  ([for all helpers](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/sandbox/policy/mac/common.sb),
  [for graphics](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/sandbox/policy/mac/gpu.sb)) allow looking at every file, reading
  all settings, and reading and deleting in the temporary folder. This client's version also allows changing files there, unless Chromium's switch
  `RestrictGpuDarwinUserDirs` is on, and for the cache folder newer versions are stricter than it;
- between its start and its own sandbox, a web helper runs without one. That is Discord's small starter, which does nothing else first;
- a program that the client only asks macOS to open is free, and has to be: a browser, or a regular Discord that a link opens.

**The web framework.** macOS refuses a second sandbox inside another, whatever the rules say. Chromium's helpers set up their own, much stricter
one, and do not start without it. So the copy's own program, and nothing else, may be started outside of ours. Its guard then sets ours up
again, or turns into the web helper that was asked for. It does that only for a program in the copy's `Contents/Frameworks`, and only
with the argument `--seatbelt-client=`, which Chromium gives exactly to the helpers that set up a sandbox of their own. Any other helper
stays in ours.

**Apple's function.** `sandbox_init` is public, but marked as outdated since macOS 10.8, and its header only promises ready-made rules. Chromium, and with
it the client's own web framework, sets up its sandbox with a close relative of it, because Apple offers nothing else for this. On a macOS without it the copy does not start, with or without Lyracord: code 117 and "this macOS does not let it be
kept away from the files of a regular Discord". The regular Discord is not affected. Tested on macOS 27.3 only.

**Who can use this way out.** Any program that the client starts: a program that *wants* to get out of our sandbox can ask the copy's program for a web
helper, which then runs without one until it sets up its own. That is no lock that somebody has broken: a program in the sandbox may also just ask macOS
to open another program, and that one is free as well.

**A limit.** The rules know names. They stop a client that goes to the wrong place, not one that wants to get around them, for example by moving a
folder first. macOS leaves out the arguments when somebody in a sandbox opens an application; the client passes some only for its own updates
and when it moves itself, and the copy does neither. And when the user has moved a regular folder elsewhere and left a link in its place, the files stay
reachable at their real place: no rule names it.

**Sounds of notifications.** A notification of the copy probably has the standard sound or none. The client puts its sounds into `Library/Sounds` of its `HOME`, which
is the copy's own, while macOS looks for them in the user's. Expected, not measured.

### The places of a regular Discord

Found by method, for 2.0.102170: every identifier, group, store, folder and updater name in all 17 programs and libraries of the official build and in its
property lists, compared with the names (only the names) in every folder directly in the library of a Mac with a regular Discord, except those for which macOS asks the user. Each name also stands for everything that begins with
it, so for PTB, Canary and Development too.

| Name | What it is | Where it comes from |
| --- | --- | --- |
| `com.hnc.Discord` | its programs, helpers and older updater | `Info.plist`, signature |
| `group.com.hnc.Discord` | the folder it shares with its extensions | `embedded.provisionprofile` |
| `53Q6R32WPB.` | every other group of its vendor | signature, `embedded.provisionprofile` |
| `com.discord.` | the sign-in store `libdiscord.storage.*`, the login item `launcher.*`, the updater `discord.ShipIt` | the main program |
| `discord`, `Discord` | its data, its logs, its notification sounds (`discord-phoenix-message1-*.m4a`), crash reports of macOS | the main program; the Mac |
| `libdiscord` | the new client's folders | the main program |

Each of them is refused in `~/Library` in: Application Scripts, Application Support, Application Support/CrashReporter,
Application%20Support, Caches, Containers, Cookies, Group Containers,
HTTPStorages, LaunchAgents, Logs, Logs/DiagnosticReports, Preferences, Preferences/ByHost, Saved Application State, Sounds, WebKit.
`Application%20Support` is a folder with that literal name, probably made by an older client; no text of this build names it. In the system's folders for caches and temporary files,
whatever has one of the first four in its name, such as `com.apple.WebKit.GPU+com.hnc.Discord`.

**The copy's own folders of the same names stay open.** The client looks for the store, its folders, the login item and the data of the old client in `HOME`
(read in its code: each of these places asks `getenv`), and there the guard answers. So they are in `home/Library/...` below Lyracord's folder, while the rules name only the
user's own `~/Library/...`. Only its updater and launcher ask for the real home, and the copy has neither.

**Not refused, because the copy makes the same names itself in the same folder:** `discord-ipc-*` (the local connection for games) and
`discord-krisp-host-check-*` (an empty check of noise suppression), both among the temporary files.

**Other programs.** A folder of somebody else that begins with one of these names is refused to the copy too, such as `discord-something` or `libdiscord-something`
in Application Support. That program itself notices nothing; the copy just cannot attach files from there. `com.discord.` belongs to Discord's own domain, and
on the Mac that was looked at nothing else had any of these names.

**After every new build of the client:** `cargo test -p lyracord-guard -- --ignored` on a Mac with a regular Discord. It looks at names, opens no file, and names
each one that no rule covers, also in a folder that the rules do not know. It leaves out what macOS asks the user for (address book, calendars, reminders, iCloud and
other cloud folders) and says what else it could not see.

### Hooks in the signed copy

The copy is hardened: macOS checks its code pages and limits memory for new code. Its entitlement `allow-unsigned-executable-memory`
makes hooks possible; the real client does not have it, and no other program of the copy gets it. Proven with a stand-in that has the real client's
entitlements: two functions of its program hooked before its start, each with a region of its own, the originals called, the signature
still valid to the kernel (`two_hooks_work_in_the_signed_copy`).

## Names

The copy's program is called `Lyracord Phoenix`, because macOS files crashes under the name of the program file, and the
regular client's are filed under `Discord`. Its helpers keep their names, such as `Discord Helper (GPU)`: the client
builds these names from texts that are written into it (read in 2.0.102170: `Discord` or the name of another channel, then
` Helper` and the kind), and the web framework runs in such a helper. So a crash of a helper still shows up under a
name that the regular client has too. The client finds its own folder by going up from its program, whatever that is
called; this was read in its code and is not proven by a start.

## While a client runs

Its copy is never replaced, whoever started it: a start is handed over to it. A launch that would have to make a new
copy does so once the client has ended.

The copy is made again when the build, the sources of the guard or the data folder change. Each start checks the signature.

## What a user sees

| When | What |
| --- | --- |
| First start | Discord asks for a sign-in. macOS asks for the microphone, the camera and so on when they are first used, in the name "Lyracord Phoenix". |
| New Discord build, so every two weeks at most | The sign-in stays. The permissions are asked for again, because the signature is new. |
| The keychain was locked during that start, or the hand-over failed | One more sign-in, and a notice that says so. |
| The copy was changed | `lyracord launch` refuses, with the words of `codesign`. Quit Discord, then delete the folder `client`: the next start makes a new one. A client whose folder was deleted under it is not seen by `launch`. |

No dialog for the password of the keychain belongs to this. macOS shows one when a program wants a record that another
program made; no copy does that.

### Who can read the sign-in

**Any program that you run can read the sign-in of this copy without a question from macOS. For your regular Discord macOS
would ask first.** Your regular Discord's sign-in stays out of reach of the copy and of Lyracord.

There are two ways. A program can lead `client/library` to a library of its own, which then runs inside the copy. Or it
starts the copy's program with `LYRACORD_TASK=give`, which is how a new copy gets the sign-in of the old one. Both were
measured with the copy's signature.

No small change closes that. Closing only one way leaves the other. Closing both takes a guard that loads only a library signed
by this project, and an old copy that recognises the new one. macOS tells such programs apart by a certificate from Apple, which
costs money every year and which Lyracord does not have. Without one, the new copy is to macOS just another program of the same
user. On Linux every program of the user can read the sign-in as well.

## What the copy leaves outside its folders

For the uninstaller. macOS names all of it after `dev.lyracord.phoenix`:

- `~/Library/Preferences/dev.lyracord.phoenix.plist`, to be removed with `defaults delete dev.lyracord.phoenix`
- `~/Library/HTTPStorages/dev.lyracord.phoenix*`; possibly folders of that name in `Caches`, `WebKit` and
  `Saved Application State`
- its record in Launch Services: `lsregister -u <the copy>`
- its records in the keychain: start the copy's program with `LYRACORD_TASK=forget` **before** the copy is deleted,
  because no other program may delete them
- its entries under System Settings, Privacy & Security, among them microphone, camera and input monitoring. The user
  is told their names. `tccutil reset All dev.lyracord.phoenix` should remove them too; this was not tried

## Tests

| Command | Proves |
| --- | --- |
| `cargo test -p lyracord-guard -p lyracord-macos` | the rules, the change of the program and an interruption at every step, on both systems |
| the same on a Mac | the guard with Apple's tools, a stand-in client and a keychain file of the test |
| `cargo test -p lyracord-cli --features qa --test launch-mac` on a Mac | `lyracord launch`, with starts by macOS that stay in the background |
| `cargo run -p lyracord-macos --example make-copy` on a Mac | makes the copy of a real build and never starts it |

`LYRACORD_BACKGROUND=1` keeps every window of a launch in the background and prints notices instead. The feature `qa` of
`lyracord-guard-library` uses a keychain file of the test; the one of `lyracord-cli` takes a stand-in for Discord's
build. Neither belongs into a release.

On a Mac no stand-in has the identifier of the real client or a program called `Discord`: macOS would file its crashes,
permissions and links with those of the user's regular Discord. `mac.ts` refuses to run anything while a test names
`com.hnc.`, and the copy refuses to be made while a part of it would keep such an identifier.

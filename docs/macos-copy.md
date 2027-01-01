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
- refuses to make the copy the program for Discord's links.

When it cannot keep the sign-in apart, the program ends with code 117 before any code of the client runs, and a small
window says why. Before each start, `lyracord launch` runs the program once just up to that point
(`LYRACORD_TASK=check`) and tells the user itself. A new copy takes the place of the old one only after that.

Only `getenv` is answered. `NSHomeDirectory`, `NSSearchPathForDirectoriesInDomains` and `~` in a path still give the
user's real home. The client imports the first, its web framework both, so open files have to be watched at the first
real start.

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

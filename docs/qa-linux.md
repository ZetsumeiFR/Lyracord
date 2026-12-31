# QA on Linux

`scripts/qa/linux.sh` runs the official client on a virtual display of this machine, apart from the
user's own session. It never patches the client.

## Commands

| Command | What it does |
| --- | --- |
| `start` | Starts the session. Cleans up first when an earlier one crashed; refuses when one is running. |
| `status` | Shows the session, the viewer's address, and the client's windows with their position and size. Exit code 0 running, 1 damaged, 3 none. |
| `run [--detach] [--leak-test] [NAME=value ...] <program> [arguments]` | Runs the client. Without `--detach` it returns the program's exit code. With it, it returns when a window shows, and names the log. |
| `quit` | Ends the client and keeps the session, for a restart. |
| `stop` | Ends the client, then everything else that `start` started. |
| `tool <name> [arguments]` | Runs `vulkaninfo`, `dunstify`, `dunstctl`, `pactl`, `paplay`, `parecord`, `sox` or `xclip` in the session. |
| `shot [--no-mask] [--crop x,y,w,h] <file.png> [x,y,w,h ...]` | Saves a picture of the display with the areas blacked out. |
| `input key <key>`, `input type <text>`, `input click <x> <y> [button]`, `input drag <x> <y> <x> <y>`, `input resize <w> <h>` | Acts on the client while it shows the test channel. Buttons 4 and 5 are the wheel. |
| `input --channel-not-checked ...` | The left button, the wheel, Escape and resizing outside a channel, such as in the settings. **Never over a conversation.** See below. |
| `channel` | Opens the test channel and waits until the client shows it. |
| `separation [--leak-test]` | Reports what the client changed in its home folder, and any data folder it used outside its private folders. |
| `webhook <text>` | Posts a fixed text to the test channel. |

Exit codes: 1 a step failed, 2 bad usage, 3 refused. `run` and `tool` return the program's own code.

A usual run:

```sh
export $(cargo run --release -p lyracord-phoenix --example phoenix-store -- paths)
scripts/qa/linux.sh start
scripts/qa/linux.sh run --detach "$LYRACORD_TEST_ELF"   # or: run --detach lyracord launch
scripts/qa/linux.sh stop
```

`start` takes `~/.cache/lyracord/live.lock` itself, and the display holds it until `stop`. **Do not
wrap these commands in `flock`**, they would refuse. Other live checks, such as those on the Mac, wait
for the lock with `flock ~/.cache/lyracord/live.lock <command>`.

`run` accepts only programs, not scripts, inside `~/.cache/lyracord/phoenix/linux-x64`,
`~/.cache/lyracord/target` and the QA profile. The bare name `lyracord` means
`$CARGO_TARGET_DIR/debug/lyracord`; give the path for another build.

A variable that decides where the client or Lyracord writes (`LIBDISCORD_*`, `DISCORD_*` or `LYRACORD_*`
that ends in `DIR`, `HOME`, `PATH` or `FILE`, or holds a path) must name a place inside
`profile/client`, or inside `leak-test` for a leak test. Links are followed first. `separation` reads
the data folder from the running client, because `lyracord launch` may choose one itself. `run`, `quit`
and `stop` write it to `data-folders` in the profile, so a wrong one is still reported afterwards, until
that file is deleted. Paths among the program's own arguments are not checked.

## Session

Everything is below `~/.cache/lyracord/qa-linux`, which only the user can open:

| Folder | Content |
| --- | --- |
| `profile/client` | The client's `home`, `config`, `data`, `cache` and `state`. Kept, because it holds the sign-in. |
| `profile/services` | The test keyring with its password, and the services' settings. Kept: the sign-in is in the keyring. |
| `leak-test` | A throwaway home, replaced by each `run --leak-test`. |
| `session`, `run` | Process list, viewer password, display key, runtime folder. Removed by `stop`. |
| `logs` | One log per service and client start. Replaced by `start`. They can hold private data: never copy them into evidence. |

The services are Xvfb `:99` (1600x1000x24, no network, access key), a D-Bus session, openbox without
decorations or shortcuts, gnome-keyring with an unlocked keyring, dunst, PipeWire with its PulseAudio
server, and x11vnc on 127.0.0.1. None of them can reach the user's own D-Bus session, keyring, sound or
login session: every program starts with a new environment. Sound goes to the null sink
`lyracord_output`. The microphone `lyracord_microphone` hears what is played into `lyracord_input`:
`linux.sh tool paplay --device=lyracord_input tone.wav`.

Ubuntu's AppArmor profile ties `notify-send` to the user's own D-Bus session, so use `dunstify`.
`dunstctl history` can show real messages once the client is signed in.

### Which processes it ends

Every program carries a random mark in its environment, and its process id, start time and path are
written down. `stop` ends processes with that mark, processes on that list whose start time and path
still match, and their children, and prints each one. A client that runs from the managed folders
without such proof is named and left alone, and `stop` fails; `start` refuses while one exists. This
can happen to a helper that erased its environment and outlived a crashed client.

## Pictures and input

`shot` needs the areas to black out, or `--no-mask` when nothing on the display is private. The
picture is masked before it is written; no unmasked file exists at any time. It does not know what is
private: that is the caller's decision. On the sign-in screen, the client's window is 1280x800 at
160,100 and the QR code is inside `900,340,340,380`:

```sh
scripts/qa/linux.sh shot signin.png 900,340,340,380
```

### The rule for input

Every input, clicks, wheel, keys, dragging and resizing included, is delivered only if all of this holds:

1. The active window belongs to the client that this session started.
2. The Lyracord library is loaded in it, and its `LYRACORD_QA_CHANNEL` is the id in
   `~/.config/lyracord-qa/channel`.
3. The window shows that channel, proven as described below.
4. Right before the delivery, the same window is still active and its title is unchanged. A title that
   cannot be read counts as changed.
5. For a click or a drag, the client is what the display shows at that point.

Otherwise nothing is delivered and the exit code is 3. Without Lyracord no input is possible at all; only
the `channel` command works, because it opens nothing but the test channel.

`input type` takes one line. A text with a line break or any other control character is refused as a whole.
Send the line with a separate `input key Return`, which checks everything again. A text goes out in
pieces of ten characters, and step 4 is repeated before each piece.

**`input --channel-not-checked`** leaves out step 3 and nothing else. It is for the settings pages of todo
16. It accepts only:

- `click <x> <y>`, the left button;
- `click <x> <y> 4` and `click <x> <y> 5`, the wheel;
- `key Escape`;
- `resize <w> <h>`.

Everything else is refused: the middle button pastes, the right one opens a menu, dragging can move a
channel or a server, Tab with Space or Return presses buttons, Up can open the last message for editing,
the other arrows can move a slider, and a letter can write or be a shortcut.

**Never use it over a conversation.** What is left can still do harm there: a click can send a reaction or
join a call, and Escape or scrolling can mark a channel as read. The script cannot see the difference; the
caller must know what is on the display. Todo 16 adds what its search field needs, together with a check
that proves that the settings page is open.

The script cannot see whether the library was built with the `qa` feature: **the caller must know that
the channel guard is in it**. A short moment remains between step 4 and the delivery, and an overlay may
leave the title unchanged. So the guard inside the client stays necessary. `LYRACORD_QA_CHANNEL` in the
caller's environment is passed on:

```sh
LYRACORD_QA_CHANNEL=$(<~/.config/lyracord-qa/channel) scripts/qa/linux.sh run --detach lyracord launch
```

### Proving that the test channel is open

The client starts on its friends page, so run `linux.sh channel` after every start. It hands
`discord://-/channels/<server>/<channel>` to the running client through a second start, which exits.
The second start gets the folders of the running client, but not its `LD_PRELOAD`.

The proof is the window title, which the client sets to `#<channel> | <server> - Discord`. The expected
title comes from the row of the test channel, found by its id in the client's own store
(`store/<account>/cache.sqlite`, opened read-only). The script compares every name that could give the
same title, prints none of them, and refuses when one of these is true:

- another channel has exactly the same title, or another server exactly the same name. Upper and lower case,
  accents and spaces count, as they do in the title that the client shows;
- a group chat, a person or a nickname contains `<channel> | <server>`, whatever the case and spaces. How the
  client builds the title of a private conversation is not known, so this is broader than needed;
- the test channel is missing from the ids of opened channels that the client keeps
  (`quick_switcher.channel_history`);
- that list is not a list, or holds an id that the store does not name, or a private conversation with a
  person that the store does not name.

An unexpected form of the store is refused with a fixed message, because the error could show an id.
`channel` makes the comparison of the names before it opens anything.

Checked with the real client on 2027-01-01: `channel` succeeds, so every comparison accepts the real store,
where a voice channel differs from the test channel only in case. That a private conversation or a person
with an imitating name is refused was tested with stand-ins, and by the reviewer on the real names in
memory. No nickname was in the real store, so its form is not known. Also not known: the
title while settings are open and with unread counts, and how soon a rename reaches the store.

## Signing in

Only the user signs in. No script and no agent types credentials, scans the code or clicks in the form.

The password and the QR code both end in a captcha that the client opens in a browser, because its own web
views are off here. An official Firefox is in `~/.cache/lyracord/qa-browser`, with a profile of its own
and a launcher, `open-link`, which opens it on the same display. The agent runs

```sh
scripts/qa/linux.sh start
scripts/qa/linux.sh run --detach BROWSER="$HOME/.cache/lyracord/qa-browser/open-link" "$LYRACORD_TEST_ELF"
```

checks with `status` that the client has a window and that the viewer's port is 5999, and then gives the
user these steps:

1. The VM's ssh server allows tunnels only to listed ports. Add `127.0.0.1:5999` to its `PermitOpen` list
   and reload it.
2. On the MacBook, open Terminal and run
   `ssh -N -L 5999:127.0.0.1:5999 <user>@<address of the VM>`. Leave it open; it prints nothing.
3. In a terminal **on the VM**, for example a Doriterm pane, run
   `cat ~/.cache/lyracord/qa-linux/session/viewer-password`. This is the viewer password. It changes
   with every `start`.
4. On the MacBook, in Finder, choose Go > Connect to Server, enter `vnc://127.0.0.1:5999` and type that
   password. Screen Sharing opens and shows Discord's sign-in screen.
5. Sign in with the QR code or by typing, and solve the captcha in the Firefox window that opens. Copy and
   paste from the Mac is off on purpose.
6. When your servers show, close Screen Sharing, press Ctrl+C in Terminal and say "signed in". Do not
   write a message. If a screen says that you have no access, stop there and say what it shows.
7. **Take port 5999 out of the ssh server's list again** and reload it.

The agent then closes that Firefox. It is not part of the client: end only processes whose program is in
`~/.cache/lyracord/qa-browser`. `BROWSER` is needed only when the client has to open a page.

## Test server

`~/.config/lyracord-qa` (mode 700) holds one line per file, mode 600: `webhook`, `channel` and
`voice-channel`. `linux.sh webhook <text>` reads the address at each use and hands it to curl through a
pipe, so it is never printed and never visible in the process list. Never print that file.

## Measured on 2026-12-31

Official build linux-x64 2.0.102204, unmodified. Ubuntu 26.04, 8 cores, no GPU.

| Question | Result |
| --- | --- |
| Driver | `vulkaninfo`: llvmpipe, Mesa 26.2.4, LLVM 22.1.2, a software driver. The client's log names the same adapter, type `Cpu`. No setting was needed. |
| Start | First frame and sign-in screen about 1.0 s after the start. The QR code takes 1 to 12 s more. |
| Start, signed in | Median of five: first frame 0.38 s, first screen 0.52 s, at a machine load of 7.8 on 8 cores. "Fully loaded" depends on Discord's servers: 1.1 s for the first two starts, 3.1 to 4.2 s for the next three, which followed quickly. So compare the first screen, and leave time between starts. |
| Idle, signed in | 1.7% of one core over two minutes at a load of 13 to 20, 596 MB resident memory, 552 MB proportional. The display server took another 1.1%. |
| Idle, signed out | About 1.6% of one core and 470 MB resident memory. Still running after two minutes; it redrew after a resize. |
| Expiry | The client shows "This build expires in 7 days" on its first screen. Its log dates the build 2026-12-24. |
| Updates | Off. The log says that this build "updates only inside an Electron install". `DISCORD_DESKTOP_UPDATER=0` changes nothing in this setup. So Lyracord has to update it. |
| Second start | With the same data folder it exits with code 0 at once and the first one stays. With another data folder both run. |
| Web views | Off: "no sandbox: no user namespaces or setuid chrome-sandbox". Ubuntu blocks user namespaces for programs without an AppArmor profile (`kernel.apparmor_restrict_unprivileged_userns=1`). A captcha goes to the browser instead. |
| Links | At the first start with a new data folder, the client opens `https://discord.com/handoff` through `xdg-open`, then `gio open`, then the desktop portal. |

### Keeping the data apart

| Start | The client's own data | What else lands in the home folder |
| --- | --- | --- |
| No variable | `~/.local/share/discord-phoenix`, logs in `~/.local/state/discord-phoenix` | `~/.cache/mesa_shader_cache`, `~/.config/pulse/cookie` |
| Private `XDG_*_HOME` | `$XDG_CONFIG_HOME/discord-phoenix`, logs included | nothing |
| `LIBDISCORD_DATA_DIR` alone | all in that folder, logs included | `~/.cache/mesa_shader_cache`, `~/.config/pulse/cookie` |
| Both | all in `LIBDISCORD_DATA_DIR`, which wins | nothing |

**The product should set `LIBDISCORD_DATA_DIR` for the client and leave the XDG variables alone.** The two
remaining entries belong to the graphics driver and the sound library, which every program of the user
shares. A private `XDG_CONFIG_HOME` would also reach a browser that the client opens. `linux.sh` sets
both, with the data in `$XDG_DATA_HOME/lyracord/discord`; `lyracord launch` has to use the same folder to
find the sign-in.

Still shared with a regular Discord, whatever the folder:

- The keyring. The sign-in is three entries with `service=com.discord.libdiscord.storage.integrated`,
  `target=default` and `username` `<account id>:token`, `multi:<account id>:token` and
  `multi:<account id>:grants`. Nothing names the data folder or Lyracord. So a regular Discord with this
  client build and **the same account** on the same desktop would use the same entries; another account has
  its own. The client writes entries again at a start, so one copy can replace or, probably, remove the
  sign-in of the other. That is a conclusion from the names, not a test: it would risk the sign-in. The
  test session has a keyring of its own. No `secrets.json` is written. **For todos 11 and 22:** the records
  are named by the account, so separate folders do not separate the sign-in on a desktop that also has a
  regular Discord. `lyracord launch` must not promise a separate sign-in there. `lyracord uninstall`, also
  with `--purge`, must never remove these records, and should warn that signing out in one copy may sign
  out the other.
- `$XDG_RUNTIME_DIR/discord-ipc-0` and port 6463 on 127.0.0.1. The second client takes `discord-ipc-1` and
  6464, so programs that talk to Discord reach whichever started first.

A trace of a whole start (`strace -f`, private XDG folders) shows no file created or changed outside the
managed folders, and no desktop entry, autostart item or URL handler written. The child programs are the
crash handler, `video-codec-probe` and `discord-openh264-helper`, all from the package. The crash handler
inherits the client's folder variables.

### With the user signed in

- The sign-in survives a restart of the client, and `stop` and `start` with the kept test keyring.
- No access screen: the client's log names `home` as the first screen and then "signed in: READY".
- A trace of a signed-in start again shows no file written outside the managed folders, and no desktop
  entry, autostart item or URL handler. Listening: `discord-ipc-0`, 127.0.0.1:6463 and one random port on
  127.0.0.1. The child programs are the same three.
- No module was downloaded (`modules/state.json` is empty). Fetched data is in the data folder: `media`,
  `store`, `games`, `blocked_domains.bin`, and the OpenH264 library in `openh264`.
- Updates stay off when signed in.

### Still open

- What a sign-out does to a second copy with the same account.
- The access and expiry screens were never seen. The build expires around 2027-01-07; fetch a newer one
  before. Whether the sign-in survives a change of build is not known.

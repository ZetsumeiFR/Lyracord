# QA on Linux

`scripts/qa/linux.sh` runs the official client on a virtual display of this machine, apart from the
user's own session. It never patches the client.

**Start the client with `lyracord launch`, never by its own path:** that finds another, older sign-in of the same
account, see "Which sign-in a start finds now" below.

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
| `profile keep`, `profile restore` | Makes a compared copy of the profile, and puts it back. Only while no session runs. Nothing is deleted. |
| `profile forget [--delete]` | Lists the copies of the profile, or deletes them for good. |

Exit codes: 1 a step failed, 2 bad usage, 3 refused. `run` and `tool` return the program's own code.

A usual run, after the build and the link of "With Lyracord":

```sh
scripts/qa/linux.sh start
scripts/qa/linux.sh run --detach lyracord launch   # with --vanilla at the end: the client without Lyracord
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

## With Lyracord

`lyracord launch` takes the client from `$XDG_DATA_HOME/lyracord/phoenix`, which in the session is
`profile/client/data/lyracord/phoenix`. Link the store of the tests there once:

```sh
ln -s ~/.cache/lyracord/phoenix ~/.cache/lyracord/qa-linux/profile/client/data/lyracord/phoenix
cargo build -p lyracord-cli -p lyracord-loader --features lyracord-loader/qa
scripts/qa/linux.sh run --detach lyracord launch
```

Beside it are `status.json` (what runs, and why something does not), `recovery.json` (the marker; its rules
are in `crates/lyracord-core/src/recovery/mod.rs`) and `logs/lyracord.log`. None of them holds private data.
For the compile helper of third-party plugins, and for a release build, copy `lyracord` to `bin`,
`liblyracord.so` to `lib` and `lyracord-wasm-compiler` to `libexec` of one folder below
`~/.cache/lyracord/target`, and run `bin/lyracord` from there by its path. Measure only a release build: the
debug library needs 1.8 s to read the client, the release one 0.1 s.

Always build both with one command. The launcher refuses a library from other sources, even with the same version,
and then starts the client without Lyracord.

The cargo feature `qa` adds switches, each given as `NAME=value` to `run`:

| Switch | Effect |
| --- | --- |
| `LYRACORD_QA_ABORT=marked` | Aborts right after the marker was written, without a named site. |
| `LYRACORD_QA_ABORT=<site>` | Aborts while this site is being installed, also when it is not ready. |
| `LYRACORD_QA_MISSING=<site>,...` | Treats these sites as missing. Also takes `allocator`, `interface-thread` and `frame`, which sites share. |
| `LYRACORD_QA_SELF_TEST=runtime` | Sends 10,000 blocks of memory through the client's allocator and 1,000 pieces of work through its interface thread, and asks for a frame. `self_test` in `status.json` has the result. It uses nothing of the user's. `=waiting` does the same, and then always leaves 20 pieces of work waiting, for a client that is ended with them. |

**Crash the real client only with `LYRACORD_QA_ABORT`.** It ends the client before its own code runs, so its
crash reporter does not exist yet and nothing is sent to Discord: checked on 2027-01-01, the client's
`crashes` folder did not change. Every other crash sends Discord a report; test it with the stand-in client
in `crates/lyracord-host/tests/stand_in`.

The client keeps `LD_PRELOAD` as it was started with, so its own reports tell about Lyracord. So do the programs
of its package, such as the crash handler, and whatever it uses to start itself again. Every other program that it
starts, such as `xdg-open` and through it a browser, gets the variable without Lyracord's library, and the user's
own session bus (see below). The library provides `posix_spawn`, `posix_spawnp` and `execvp` for that, the
functions with which the client and its media library start programs.

**A program that inherits the variable anyway** loads the library, which returns at once there: no file, thread,
output or changed setting. That holds only if the library fits:

- **A program with an older C library than the one the library was built for does not start** ("version
  `GLIBC_2.38' not found"). Bundles that bring their own C library are such programs.
- **A program with another C library, such as musl, does not start** ("Error loading shared library" or "symbol
  not found").
- A program that cannot open the library, such as one for another processor type, in a sandbox without Lyracord's
  folder or under an AppArmor profile, prints `ERROR: ld.so: object '...' from LD_PRELOAD cannot be preloaded
  (...): ignored.` and works.
- Programs with raised rights and static ones do not load it.

That is left for a program that the client starts through `pidfd_spawnp` or a direct `execve`, which was not seen,
and for programs that the client's own helpers start. A release built for an old glibc loads into every bundle with
that version or a newer one, and lets the client start with Lyracord on older systems. It does not help with musl.

`lyracord launch` holds `launch.lock` while its client runs, and follows a client that starts itself again. A
second start is handed to that client, or refused with exit code 125 during its first ten seconds. Every refusal,
and every start without Lyracord that the user did not ask for, is also shown as a notification.

The client ends with `_exit`, also after a proper quit, so no exit function of the C library runs in it.
`liblyracord.so` provides `_exit` itself for its last work.

### A sign-in of its own

`lyracord launch` gives the client a session bus address of its own, in `$XDG_RUNTIME_DIR/lyracord`. Behind it,
`crates/lyracord-secrets` passes everything on and keeps the client's keyring records apart from those of a
regular Discord: in the keyring they have `service=lyracord.libdiscord.storage.integrated`. It runs inside the
launcher on every start, `--vanilla` and recovery included, and ends with the client and its restarts. What happens
with which keyring is the table in `crates/lyracord-cli/src/launch/sign_in.rs`.

**No start gives the client a keyring without the proxy.** Only gnome-keyring is proven. With another one, such as
KWallet or KeePassXC, and without any, the client is cut off from the keyring and the user signs in at every start;
`launch` says so. When there can be no proxy, the client gets no session bus at all, so no notifications or file dialogs
of the desktop either. Beside a regular Discord it does not start with an unproven keyring. A regular Discord is looked for
in the folders that the variables name and in the usual ones, those of Flatpak and Snap included, and a folder that
cannot be looked at counts. It is not found when its data is elsewhere and no variable of this start says where, or
when `HOME` is not the real home folder. The keyring is then still safe, because the left column of the table is as
strict about it.

**Only a start through `lyracord launch` is protected.** The client started by its own path uses the regular
records.

**How a launcher ends.** Closing the terminal, Ctrl+C, a hang-up and a sign-out of the desktop end the client too; that
was proven with a stand-in. Only a kill by force or a crash of the launcher leaves the client running, without keyring,
notifications and file dialogs until its next start.

**Programs that the client opens** must not lose the bus when the client ends, and a browser needs its own
passwords. `LYRACORD_BUS` holds the user's own address for them:

| Start | `xdg-open`, `gio`, `gnome-open`, `kde-open*` | Other programs | Programs of the client's package |
| --- | --- | --- | --- |
| With the library | the user's bus | the user's bus | the client's bus |
| Without it: `--vanilla`, recovery | the user's bus | the client's bus, until it ends | the client's bus |

The openers also work without the library because links with their names, in the folder `lyracord-openers`, come
first in the client's `PATH`. They lead to `lyracord`, which starts the real program in the user's environment. That
does not need the proxy, only a folder that nobody else can change: `lyracord` in the runtime folder, else `run` or
`run.1` to `run.9` in Lyracord's data folder, else `lyracord-<user id>` in the folder for temporary files. If none of
them can be had, `launch` says so, and without the library an opened browser has no session bus: it starts, but without
its saved passwords and notifications. It does not get the user's bus through the client, because then the client could
reach the keyring too. What the desktop portal opens is started by the portal and not affected.

**What the desktop sees.** The bus tells other programs the process id of the launcher, not of the client. Compared on
a private bus with xdg-desktop-portal 1.21.1 and its GTK backend, dunst 1.12.2, and stand-ins for the tray and the
media keys: app id, settings, file chooser, notification with its button, media keys, player state and tray icon are
the same as without the proxy. The launcher is in the same control group, from which the portal takes the app id of a
client that does not register one. What can differ, from the sources of the desktops:

- GNOME Shell and KDE look at the process id only when a notification has no `desktop-entry`. The client sends one,
  but it only helps when a desktop file with that name is installed.
- GNOME's tray extension uses it for the spoken name of the icon.
- KDE compares it with the window for the player controls in the task bar. Media keys do not use it.

**Web views.** The client starts its Chromium with `--password-store=basic` (read from the program file of
2.0.102204), so they never ask a keyring, with or without Lyracord. Nothing is lost there.

**Steam's game mode.** There the client starts KWallet itself. That keyring is not proven, so no sign-in is kept there.

## Signing in

Only the user signs in. No script and no agent types credentials, scans the code or clicks in the form.

The password and the QR code both end in a captcha that the client opens in a browser, because its own web
views are off here. An official Firefox is in `~/.cache/lyracord/qa-browser`, with a profile of its own
and a launcher, `open-link`, which opens it on the same display. After the build and the link of "With Lyracord", the
agent runs

```sh
scripts/qa/linux.sh start
scripts/qa/linux.sh run --detach BROWSER="$HOME/.cache/lyracord/qa-browser/open-link" lyracord launch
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

### The first start with a sign-in of its own

The sign-in that the test session has is under the regular name. `lyracord launch` does not see it any more, so the
client shows its sign-in screen once, and the launcher says why. Nothing reads, changes or removes the old records.
Do it like this, **with the user present**, and tell everyone who uses the session that it is taken until the end:

1. `scripts/qa/linux.sh stop`, then `scripts/qa/linux.sh profile keep`. Go on only after `copy proven`, or when it says
   `there is a copy already`. That happens when these steps are begun again: the copy from the first time is the way
   back, so go on with it. **Never use `profile forget` to get past this.** It deletes what may be the only good copy. The
   command also refuses while a session, another live check or any program uses the profile. The copy is
   `~/.cache/lyracord/qa-linux/profile-kept`, for this user only. It holds the sign-in **and the password of its
   keyring**, so it never goes anywhere else.
2. Build both with one command, see "With Lyracord", and run `scripts/qa/linux.sh start`.
3. Note the old records. Only their paths and times are shown, no secret and no account id:

   ```sh
   keyring() { DBUS_SESSION_BUS_ADDRESS="unix:path=$HOME/.cache/lyracord/qa-linux/run/bus" gdbus call --session \
     --dest org.freedesktop.secrets --object-path "$1" --method "$2" "${@:3}"; }
   old_records() {
     keyring /org/freedesktop/secrets org.freedesktop.Secret.Service.SearchItems \
       "{'service': 'com.discord.libdiscord.storage.integrated'}" | grep -o "/org/[a-z/]*[0-9]*" | sort |
       while read -r item; do
         echo "$item $(keyring "$item" org.freedesktop.DBus.Properties.Get org.freedesktop.Secret.Item Modified)"
       done
   }
   before=$(old_records); echo "$before"   # three lines
   ```
4. `scripts/qa/linux.sh run --detach BROWSER="$HOME/.cache/lyracord/qa-browser/open-link" lyracord launch`
5. The user signs in as described above, from the SSH tunnel on.
6. Afterwards, in the same shell, `[[ $(old_records) == "$before" ]] && echo unchanged`.

**The way back**, whatever went wrong: `scripts/qa/linux.sh stop`, then `scripts/qa/linux.sh profile restore`. It
makes a new profile from the copy, compares it with what was kept, and changes the two in one step. The copy stays, and
the profile from before is set aside as `profile-aside.<number>`, so it can be repeated. Then start the client by its
own path, `scripts/qa/linux.sh run --detach "$LYRACORD_TEST_ELF"`, as before this change. **This is the only exception**
to the rule at the top, and it is meant: only this way the client finds the old sign-in. The variable comes from
`export $(cargo run --release -p lyracord-phoenix --example phoenix-store -- paths)`. An interrupted or failed
command leaves the profile whole; run it again. The sign-in itself can still have ended on Discord's side: **do not
sign out** in any copy to test something.

**Only when the user says so**, after todo 31: `profile forget` lists the copies, `profile forget --delete` deletes
them and everything set aside.

### What the real client did

Checked on 2027-01-01 with the official build 2.0.102204 and the user's sign-in. Nothing was typed, clicked or sent by
a script, and no picture was taken of the signed-in client.

| Question | Result |
| --- | --- |
| First start through `lyracord launch` | The account chooser with "Add an account", no old sign-in. The explanation came once in the terminal and once as a notification. After the user's sign-in three records exist with Lyracord's name. |
| Restarts | Signed in again at every one of ten starts, `--vanilla` among them, and after `stop` and `start`: first screen `home`, "signed in: READY", no captcha, no access screen. |
| The three old records | The same paths and times from before the first start until after the last one. |
| The bus | All nine connections of the client go through the proxy. Besides the client's own tray name nothing of it is on the bus. |
| Notification, file dialog | Work through the proxy of the running client, asked by a check and not by the client: `dunst` takes a notification and reports its end, and the portal shows its file dialog and closes it. |
| A browser opened with the client's environment | At the session's own bus, without `LYRACORD_BUS` and the links, and still there with a working bus after the client ended, with the library and with `--vanilla`. |
| Launcher killed | **The client goes on.** Its connections to the bus end and its log has one line about it. It shows no sign of it that a script can see. No record changes. The next start is signed in again. |

**The times** are those of todo 2. With `--vanilla`, so without the slow debug library, the first screen came after 468 ms
at a load of 4, and after 511 to 2152 ms in five starts at a load of 14 to 16. Todo 2 had 520 ms at a load of 8.

**Idle use differs, and not because of the launcher**, which used no processor time in two minutes. The client used 22 to
24% of one core while its window was visible, with and without the library, and about 0.5% while another window covered
it. Todo 2 measured 1.7% on the friends page. So the client draws something all the time that it did not draw then; what,
was not looked at. Resident memory was 530 MB.

**Not checked**, because it needs an action in the account or another desktop: a notification of a real message, the file
dialog from a conversation, media keys in a call (the client has no player name on the bus before), a link that is
clicked, the tray (this session has none), and a desktop without gnome-keyring.

**Which sign-in a start finds now.** The test keyring holds two for the same account:

| Started by | Records | Sign-in |
| --- | --- | --- |
| `lyracord launch` with this change | `lyracord.libdiscord.storage.integrated` | the new one; use this |
| `lyracord launch` from a branch without it, or the client by its own path | `com.discord.libdiscord.storage.integrated` | the old one |

The name of the records decides, not the data folder. Nobody has tried the old sign-in since, so it may have ended on
Discord's side, and a start with it writes its records again. Both use the same data folder. **So bring a branch up to
date with this change before its next live run.** A newer launcher with the library of an older branch does not help: it
refuses a library from other sources.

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
  test session has a keyring of its own. No `secrets.json` is written. `lyracord launch` keeps records of its own,
  see "A sign-in of its own". **For todo 22:** `lyracord uninstall`, also with `--purge`, must never remove the
  records with the regular name. Those with `service=lyracord.libdiscord.storage.integrated` are Lyracord's.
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

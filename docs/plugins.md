# Writing plugins

A Lyracord plugin is a small Rust program compiled to WebAssembly. It can change or stop what the
user sends: messages, edits, names of uploaded files and typing notices. It runs in a sandbox and
gets only what the user agreed to.

- [What you need](#what-you-need)
- [A first plugin](#a-first-plugin)
- [plugin.toml](#plugintoml)
- [Events](#events)
- [Settings, storage and the log](#settings-storage-and-the-log)
- [Limits](#limits)
- [When something goes wrong](#when-something-goes-wrong)
- [What is not possible](#what-is-not-possible)
- [Versions](#versions)
- [License](#license)

## What you need

- Linux on x86_64 or macOS on Apple Silicon.
- Rust, installed with [rustup](https://rustup.rs), and its WebAssembly target:

  ```sh
  rustup target add wasm32-unknown-unknown
  ```

- The `lyracord` command on your `PATH`. Until the first release, build it in a checkout of Lyracord
  with `cargo build --release --package lyracord-cli`; it is then `target/release/lyracord`. Keep the
  checkout where it is: new projects take the SDK from it.

The first build of a project downloads its dependencies. After that, no command here needs the
network.

## A first plugin

This plugin writes messages in capital letters. Create a project:

```sh
lyracord plugin new shout
cd shout
```

An id has 1 to 64 lowercase letters and digits, in words joined by hyphens, and starts with a letter.
The ids of Lyracord's own plugins, such as `clear-urls`, are taken.
`new` never overwrites anything.

Put this into `plugin.toml`:

```toml
api-version = "1.0.0"
id = "shout"
name = "Shout"
version = "0.1.0"
description = "Writes messages in capital letters."
authors = ["You"]
permissions = ["message-send"]

[[settings]]
key = "marks"
label = "Exclamation marks at the end"
default = 1
min = 0
max = 5
```

Put this into `src/lib.rs`:

```rust
use lyracord_sdk::{MessageSend, Plugin, Verdict, export, settings};

#[derive(Default)]
struct Shout {
    marks: usize,
}

#[export]
impl Plugin for Shout {
    fn enable(&mut self) {
        self.settings_changed();
    }

    fn settings_changed(&mut self) {
        let marks: i64 = settings::get("marks").unwrap_or(0);
        self.marks = marks.try_into().unwrap_or(0);
    }

    fn message_send(&mut self, message: &MessageSend) -> Verdict<String> {
        Verdict::Replace(message.text.to_uppercase() + &"!".repeat(self.marks))
    }
}
```

Compile it to `plugin.wasm`, then check it:

```sh
lyracord plugin build
lyracord plugin check
```

`check` runs the plugin in the sandbox that Discord gets. It sends made-up events, tries another value
of every setting and both ends of every range, turns the plugin off and on, and shows what became of
each event. It says `OK`, or the reason why the plugin would not run. It also compiles the source, to
notice when `plugin.wasm` is an old build.

The finished plugin is two files, `plugin.toml` and `plugin.wasm`. They go into a folder named like the
id, here `shout`, and nothing else is needed there:

- Linux: `~/.local/share/lyracord/plugins/shout/`, or below `$XDG_DATA_HOME` when that is set
- macOS: `~/Library/Application Support/Lyracord/plugins/shout/`

This version of Lyracord can check a plugin but not load it into Discord yet.

`check` also works on a finished plugin without its source. Then it cannot see an event method that
lacks its permission; Lyracord never calls such a method.

## plugin.toml

| Field | Meaning |
|---|---|
| `api-version` | The version of the plugin interface, `"1.0.0"` |
| `id` | The name of the plugin's folder and of its settings |
| `name`, `version` | Shown to the user; the version has three numbers |
| `description`, `authors` | Shown to the user; optional |
| `permissions` | What the user has to agree to; can be empty |
| `required-sites` | Optional, see below |
| `[[settings]]` | Optional, see [Settings](#settings-storage-and-the-log) |

Any other field is an error. The compiled plugin contains the file, so build again after each change.

| Permission | The plugin can |
|---|---|
| `message-send` | read, change and stop new messages |
| `message-edit` | read, change and stop edits of messages |
| `upload-name` | read and change names of uploaded files, and stop the upload |
| `typing` | see and stop typing notices |
| `storage` | keep data of its own |

Ask only for what you use. The user agrees to these permissions for one exact `plugin.wasm`; every new
build has to be agreed to again.

A Discord update can make Lyracord lose one of the places where events come from, its *sites*. The
plugin then runs without those events. If it makes no sense without one, name it, and the plugin stays
off with a reason until the site is back:

```toml
required-sites = ["message-send"]
```

The sites are `message-send` (also for edits), `upload-name` and `typing`. Each needs a permission
that uses it.

## Events

A plugin is a type with `Default` and the trait `Plugin`. Every method is optional. `#[export]` goes
above the `impl` and makes it the plugin of the crate; a crate can have only one.

`Verdict::Pass` leaves an event as it is, `Verdict::Replace` goes on with another value, and
`Verdict::Block` stops it. Other plugins may run before and after yours and see each other's changes.

**New messages and edits**, with `message-send` and `message-edit`:

```rust
use lyracord_sdk::{MessageKind, MessageSend, Plugin, Verdict, export};

#[derive(Default)]
struct NoEmptyEdits;

#[export]
impl Plugin for NoEmptyEdits {
    fn message_send(&mut self, message: &MessageSend) -> Verdict<String> {
        match message.kind {
            MessageKind::Edit if message.text.trim().is_empty() => Verdict::Block,
            MessageKind::Edit | MessageKind::New => Verdict::Pass,
        }
    }
}
```

`message.channel.0` is Discord's number of the channel.

**Names of uploaded files**, with `upload-name`:

```rust
use lyracord_sdk::{Plugin, UploadName, Verdict, export};

#[derive(Default)]
struct LowercaseNames;

#[export]
impl Plugin for LowercaseNames {
    fn upload_name(&mut self, upload: &UploadName) -> Verdict<String> {
        Verdict::Replace(upload.name.to_lowercase())
    }
}
```

**Typing notices**, with `typing`. They have no text, so they can only pass or be blocked:

```rust
use std::convert::Infallible;

use lyracord_sdk::{Plugin, Typing, Verdict, export};

#[derive(Default)]
struct Quiet;

#[export]
impl Plugin for Quiet {
    fn typing(&mut self, _typing: &Typing) -> Verdict<Infallible> {
        Verdict::Block
    }
}
```

**Start, stop and changed settings** need no permission. Lyracord creates the plugin with `Default`
each time the user turns it on, and calls `enable` before the first event:

```rust
use lyracord_sdk::{Plugin, export, log};

#[derive(Default)]
struct Diary;

#[export]
impl Plugin for Diary {
    fn enable(&mut self) {
        log("on");
    }

    fn settings_changed(&mut self) {
        log("a setting changed");
    }

    fn disable(&mut self) {
        log("off");
    }
}
```

## Settings, storage and the log

**Settings** are declared in `plugin.toml`, and the type of `default` is the type of the setting. A
whole number can have a `min` and a `max`. A text can have `options` to choose from:

```toml
[[settings]]
key = "style"
label = "Style"
description = "How the message ends"
default = "loud"
options = [
    { value = "loud", label = "Loud" },
    { value = "calm", label = "Calm" },
]

[[settings]]
key = "links"
label = "Also change links"
default = false
needs-restart = true
```

`needs-restart = true` tells the user that a change counts from the next start of Discord.
`settings::get` returns a `bool`, an `i64` or a `String`, and `None` when there is no usable value.

**Storage** needs the permission `storage` and keeps bytes under a name:

```rust
use lyracord_sdk::{MessageSend, Plugin, Verdict, export, log, storage};

#[derive(Default)]
struct Counter;

#[export]
impl Plugin for Counter {
    fn message_send(&mut self, _message: &MessageSend) -> Verdict<String> {
        let count = match storage::get("count") {
            Ok(Some(bytes)) => bytes.try_into().map_or(0, u32::from_le_bytes),
            Ok(None) => 0,
            Err(error) => {
                log(&error.to_string());
                return Verdict::Pass;
            }
        };
        if let Err(error) = storage::set("count", &count.wrapping_add(1).to_le_bytes()) {
            log(&error.to_string());
        }
        Verdict::Pass
    }
}
```

**The log** takes one line at a time with `log`. In Discord it never shows private data: once a plugin
got an event, a setting or stored data, a fixed text replaces its lines. `lyracord plugin check` shows
them all, because its events are made up. `println!` goes nowhere.

**Tests** with `cargo test` run without Lyracord. There, settings are `None`, storage refuses, and the
log goes to standard error. The project that `new` creates has an example.

## Limits

| What | Limit |
|---|---|
| `plugin.toml`, `plugin.wasm` | 16 KiB, 4 MiB |
| One compiled function | 16 KiB; the settings in the project's `Cargo.toml` help |
| Memory, stack | 16 MiB, 256 KiB |
| Start: `Default` and `enable` | 16 million steps of the interpreter and 1 second |
| Any other call | 8 million steps and 20 milliseconds |
| One text, or a key with its value | 64 KiB |
| Storage | 1 MiB in 1,024 keys |
| Log | 200 characters a line, 10 lines a second |
| Plugins of other authors that are on | 32 |

As a measure, putting 2,000 words into a sorted list, a hash map and a tree takes about half of the
steps for the start.

A value over 64 KiB is refused with an error, and a replacement over 64 KiB is left out. A panic, or a
call over the limit for time, memory or stack, stops the plugin until the user turns it off and on. The
event then goes on as if the plugin were not there.

A plugin whose file cannot be prepared, because it is not valid or needs too much memory or processor
time, is not tried again until the file changes or the user asks for it.

## When something goes wrong

| `lyracord plugin check` says | What to do |
|---|---|
| `missing permission` | Add the named permission, or remove the method or call that needs it |
| `plugin.wasm is not the build of this source` | Run `lyracord plugin build` |
| `ran longer than a plugin may` | Look for an endless loop; prepare slow things once, in `enable` |
| `crashed` | The log above it shows the panic and its line |
| `needed more than 16 MiB of memory` | Keep less, and build large texts in parts |
| `component compilation limit` | Split the named part, or use a smaller dependency |

## What is not possible

A plugin has no network, no files, no clock and no access to other programs. It does not get messages
of other people, and it cannot show an interface of its own apart from its settings. Libraries that
need any of these compile, but fail when they are used.

## Versions

`api-version` is the version of the interface. Within 1.x, Lyracord only adds to it, so a plugin for
1.0.0 keeps running in every later 1.x. A plugin that uses something newer names that version, and an
older Lyracord refuses it instead of running it half.

## License

Lyracord and its SDK are under GPL-3.0-or-later. A plugin contains the SDK, so whoever passes on a
`plugin.wasm` has to offer its source under a compatible license.

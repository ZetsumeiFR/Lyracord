# Sandboxed plugins

The ABI is `wit/lyracord-plugin.wit` at the workspace root. Only the three
outgoing event exports are delivered, and only through the engine. There is no
WASI linker. Component start and `manifest` are untrusted and metered; they run
without a host, **after** consent. `manifest` must return the exact `plugin.toml`
text (including its trailing newline). A change to that text must also change
the component, invalidating the old approval.

```toml
api-version = "1.0.0"
id = "example"
name = "Example"
version = "1.0.0"
permissions = ["message-send", "message-edit"]

[[settings]]
key = "enabled-here"
label = "Enable here"
default = false
```

`description`, `authors`, `required-sites` and `settings` are optional; unknown
fields are errors. Setting defaults may be booleans, integers or strings, with
`min` and `max` for integers and `options` for strings; `docs/plugins.md` has the
whole format, and `parse_manifest` is its only reader. The source of
`SandboxError::Manifest` tells what is wrong. It can repeat the file, so show it
to the author and not in the client. File and
component manifests must be identical and the ID must match the directory
name. Files must be regular files, not links. Supply a trusted parent for the
`plugins` directory and a separate, host-owned private storage directory.

## Embedding

Use **one `Sandbox` per running client**, cloned wherever necessary: it owns
the interpreter, shared epoch ticker and the 32-instance admission counter. The
ticker stands still while no plugin is called; `src/clock.rs` says why no call can
run without it.
Open it on a worker with `Sandbox::open_remembering(&absolute_compiler_path,
FailureMemory::new(&folder))`, with a private folder of the host's own. A file
that is refused, or that needs more memory or processor time than the helper
may use, is then recorded by its hash and faults at once at the next start,
without a helper process. Another file or another build of the compiler is tried
again, and so is everything that is not certainly the file's fault: a kill from
outside, the wall clock, a helper that cannot start, a system without memory.
At most 64 records are kept. When the **user** asks to turn
such a plugin on, call `FailureMemory::forget(&hash)` first; the engine cannot
tell this from an ordinary start. `Sandbox::open` remembers nothing. An unavailable
or mismatched companion disables **third-party plugins only**. Never select
the compiler from settings, the plugin tree, `$PATH` or a plugin manifest.
Skip discovery altogether in recovery. On a worker, use
`Sandbox::discover_others(plugins, known)` and consume its receiver one folder at
a time; `known` names the plugins that are registered already.
Do not wait for all folders before presenting a result. Discovery reads, bounds
and hashes files; it never compiles or invokes the guest. The candidate's
`manifest()` is the checked TOML, and `sha256()` identifies its retained bytes.
`PluginFiles` and `installed` read the same files without a sandbox, for a command
that asks for consent. `SandboxError::with_next_step` tells a user what to do.
Show every text of a plugin with `quoted`, on a line that starts with a label.

Approval uses `SettingsStore::update` and `SettingsEdit::consent_component`
with that ID, hash and displayed permissions. Set wanted separately. Refresh
the engine from the store. Register built-ins first, and pass approved
components to `ComponentPlugin::register(&engine)`, not to `Engine::register`
with a caller-chosen origin. Registration returns an independent worker handle;
do not join it on the interface thread or before processing the next discovery
result. Registration success means the engine accepted the ID; consult its
plugin state for enable or fault. The engine rechecks consent and permissions.
Only on approved enable does the adapter preflight and compile the retained
bytes and compare the guest manifest against TOML. Two compiler **processes**
can run concurrently across client handles. Approved work waits in FIFO order;
contention is not a guest fault. The parent kills and reaps a failed or late
helper before releasing its permit and publishing the result. At four active registrations, `register`
returns `WouldBlock` without consuming the candidate or faulting an engine slot.
Retry that same candidate as registration handles finish.
Activation must never run on the interface thread. Like registration,
`Engine::update_settings` and site updates that can enable plugins belong on
a worker. The 100 ms site budget is for event delivery, not startup.
Taking a compiler slot does not confer consent: the adapter rechecks the
specific enable attempt, wanted state, digest and grants before compiling,
after compilation and immediately before each guest startup phase. An off/on
cycle starts a new attempt; a cancelled attempt cannot be resumed or publish
a fault in its place.
An update that changes bytes needs fresh approval even for an empty permission
set. Recovery withdraws approval; turning a faulted component off and on
constructs a fresh store and instance.

Before registration, `PluginServices::open(storage_dir, ids)` preloads the
accounts. Keep one clone for host status/shutdown and pass another to the
engine, or route third-party calls to it from the host's `Services`
implementation. Drain `take_logs()` off the interface thread; inspect
`dropped_logs()` and `failed_saves()`. A corrupt account cannot read or
overwrite its disk state and does not stop other accounts from opening.

Storage success means **accepted in memory**, not durable. The writer holds
one snapshot while saving and at most one waiting ID per preloaded account;
subsequent mutations replace its pending state. Saves use a private temporary
file, file sync, atomic rename, then directory sync. `open` removes what a save that was cut off left behind, so
a folder must have one owner. On shutdown stop guest
calls first, then call `flush(timeout)` and inspect its result. A timeout does
not kill a filesystem operation in progress.

## Limits

| Resource | Limit |
|---|---|
| Folder manifest / component file | 16 KiB / 4 MiB |
| Structure | One top-level component; no nested executable component; up to 8 core modules, 32 encoded instances, 512 sections |
| Compilation accounting, including repeated core instantiations | 2,048 functions; 1,024 types; 128 imports; 512 exports; 16,384 locals; 1 MiB code; 128 KiB structural metadata. A definition covers its first instance; each subsequent instance adds its cost. |
| Per function / type | 16 KiB body; 256 locals; at most 1 result and 16 parameters + results |
| Preparation | 4 registration workers; 2 helper processes; 512 MiB, 10 s CPU, 15 s wall per helper; response at most 32 MiB |
| Linear memory | One memory, 16 MiB |
| Core instances / tables / elements per table | 16 / 2 / 1,024 |
| Component handles / Wasm stack | 128 / 256 KiB |
| Activation | 16,000,000 fuel and 1 s **in total** across core start, manifest and enable; compilation is separate |
| Ordinary guest call | 8,000,000 fuel; 20 ms deadline; monotonic time checked on each 2 ms epoch |
| Host transfer | 64 KiB per call. An import is given a reference into guest memory and copies nothing that is longer: storage answers with an error, `setting` with none, and `log` writes a fixed line. A longer replacement faults the plugin (the SDK leaves it out instead). Import fuel is charged for work and bytes. |
| Enabled components | 32 per client sandbox |
| Storage | 1 MiB per plugin, UTF-8 key bytes plus value bytes; at most 1,024 keys |
| Logging | 200 Unicode scalars, controls replaced; 10 lines per rolling second per plugin; shared queue of 64 lines |

The 10 s of CPU stay: the slowest ordinary plugin measured needs 1.7 s, a slow
laptop several times that, and a failure costs its time only once now.
A fault says in fixed words which limit it was; `RAN_TOO_LONG` covers fuel and
clock, because which comes first depends on the computer. Development builds
optimize the interpreter (root `Cargo.toml`) so that these clocks mean the same.

Fuel and epochs stop guest code, not a blocking Rust function. **Every
service added later must return promptly, do no I/O, and never wait for the
writer or log consumer.** Import handlers check elapsed time before and after
the service. The engine's 100 ms site deadline still applies to the whole
chain; a per-guest limit is not an allowance of 20 ms times 32. Neither
deadline is a real-time scheduling guarantee from the OS.

Tests use WAT and a checked-in Rust component; ordinary tests do not need a
Wasm target. To regenerate the latter, see `tests/rust-guest/README.md`. The
Linux syscall trace reports a skip when `strace` is not installed.

`cargo bench -p lyracord-wasm --bench usefulness` requires four ordinary
release-mode Rust fixtures to remain enabled and edit a 4,000-character message.
Their measured compilation costs are not a worst-case bound for all accepted
inputs. Compilation runs in a disposable process, not in the client.
`cargo bench -p lyracord-wasm --bench pipeline` measures a small message through
1 and 32 plugins, which all have to keep their real deadline.

## Shipping the compiler (todos 11, 12, 22)

The client uses runtime-only Wasmtime. `companion/Cargo.toml` is a separate
locked workspace: only that executable links Cranelift. Building the client
also builds the target's **release** `lyracord-wasm-compiler` and embeds its
SHA-256 in the client. `cargo build --message-format=json` exposes the matching
packaging copy as `LYRACORD_BUILT_HELPER` in the crate's `build-script-executed`
record. Ship **that file unchanged** with its client, and retain its execute
permission.

* **22 (installer/updater):** install both files as one version under the
  host's managed installation root, with the compiler in `libexec/`. Do not
  strip or re-sign it after the client was built: that changes its digest.
* **11 (host):** resolve `libexec/lyracord-wasm-compiler` from that trusted
  installation, use its canonical absolute path, and handle an open error by
  continuing without third-party plugins. Opening performs a pipe readiness
  handshake; it never compiles a plugin.
* **12 (Mac):** ship the target-native helper outside plugin/storage folders
  and separately from any Phoenix bundle re-sign step. Any required signing
  must precede digest pinning. Never consult the regular Discord installation.

The client hashes the entire named executable and pins the verified bytes:
a sealed executable fd on Linux, the code hash of the running process on Darwin.
The helper receives a length and the consented bytes on stdin, repeats preflight, and calls `precompile_component` without instantiating or
executing any guest. After the system loader runs it has only standard I/O
and a hard descriptor limit of three, with no free slot to open files/sockets.
The environment is empty. The parent accepts only a complete build-tagged
frame from this invocation's stdout, following a successful exit. The
opaque artifact cannot be constructed from a caller's bytes; authorization
is rechecked before deserialization. No serialized artifact cache exists.

Linux sets hard address-space/CPU limits before exec and uses a parent-death
signal. Darwin also samples the child’s physical footprint via `proc_pid_rusage`
and kills on excess; sampling can observe a transient overshoot. A lifetime
channel and Darwin parent-identity watchdog terminate compilation when the
client disappears. The parent independently enforces the wall deadline even
when either pipe would block. The soft processor limit lies one second below the
hard one, so an overrun is SIGXCPU and not a kill like any other. On Linux the
helper's allocator tells its address-space limit, exit code 66, from a system
without memory. On Darwin the measured footprint is the helper's own and is
remembered too.

Darwin cannot start a program from a descriptor. The client starts the installed
file, waits for the build line, the helper's first output, and compares the code
hash that the kernel enforces for the running process (`csops`) with that of the
pinned bytes. Only after that it sends the plugin: a program that took the place
of the helper gets no input. When an update has replaced the installed file, the
client starts a private copy of the pinned bytes instead. Darwin scans every new
path while the program starts and kills it when the file is gone before the
verdict, so the copy stays until the build line. The helper therefore needs a
signature with a SHA-256 code directory; the linker's ad-hoc one is enough. It
also closes descriptors that its own system libraries opened.

Weaker on Darwin than on Linux: the client looks at the memory every 5 ms at
the latest, and a program that does nothing else got to 578 MiB before it was
stopped (limit 512 MiB). A client killed while such a copy starts leaves a folder
`/private/tmp/lyracord-helper-<pid>-...`; the next client removes it. The helper
notices a killed client after up to 20 ms, not at once.

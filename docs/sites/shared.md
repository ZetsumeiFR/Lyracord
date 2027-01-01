# What the sites share

Every visible site needs some of three things of the running client: its memory, the thread of its
interface, and a new frame. `crates/lyracord-locate/src/shared` finds them in each build,
`crates/lyracord-host/src/runtime.rs` offers them as calls, and `lyracord check` lists them under `shared`.

They are not sites. `lyracord check` shows them but they decide nothing: its exit code counts sites only, and
`--require` refuses their names like any unknown site. A site that cannot work without one says so itself.

Checked on linux-x64 2.0.102204 and osx-arm64 2.0.102170. **Proven** means read in the machine code of that
build, or measured in the running client; **inferred** means a conclusion that neither showed directly.

## Memory

All Rust code of the client asks two functions for memory and gives it back there. Behind them are a limit
that can be set for the whole program, then a counter of the bytes in use, then the system's own allocator:
`malloc`, or `posix_memalign` for an alignment above 16. So a block is the system's, without anything in
front of it. Most C and C++ libraries in the client use the system's functions directly.

**`libcef.so`, the web views, has an allocator of its own.** It imports neither `malloc` nor `free`. An address from it must
never become a `Block` nor reach the system's `free`, and no `Block` may be given to it. No program of the client
links it. The client and a helper program next to it name it in a text, and the helper talks to the client as a process of its
own, so it is the helper that loads it (inferred; the signed-in client had not loaded it, in the test session, where web views are off). The rule holds wherever it is loaded. An address does not show whose it is, and asking the system's allocator about a
foreign one is itself a fault. So a site decides by **who handed it over**, never by looking at the address:

1. An argument or a field of a function of the client's own Rust code that it allocates or frees through `allocate` and
   `release`: it may become a `Block`. The locator of the site proves this by the call of `release` in the client that frees
   the same field. Without that proof the site copies the bytes and leaves the memory alone.
2. Anything that came through a function of `libcef.so` (`cef_...`), or that code of it will free: it is freed by the function that
   belongs to it, such as `cef_string_userfree_utf16_free`, and only its bytes are copied.
3. To find out in a test, look up the code that allocated it, by its return address in `/proc/self/maps`. The address of the
   memory itself proves nothing.

| | |
| --- | --- |
| `allocate(size, alignment) -> address` | Null when the limit or the system refuses. Never called with size 0. |
| `release(address, size, alignment)` | Needs the numbers of the request, because the counters go down by them. |
| Not offered | `reallocate(address, old size, alignment, new size)` and an allocation filled with zeros. Both exist next to these two, in the same order on both systems. |

- Threads: any, at any time. The counters are atomic, and the system's allocator takes care of itself.
- Ownership: whoever has the address frees it, once. Memory that the client will free must come from `allocate`.
  Freeing it with the system's `free` works as well, but leaves the client's counters wrong.
- Anchors: the only function that calls `malloc` and `posix_memalign` and nothing else; from there to the
  function that calls it, as long as there is only one; the end is `allocate`. The layer between calls the
  counter. The only function that calls `free` and this counter leads to `release`, the one function called from
  over a thousand places that does nothing but call it.
  The order of the arguments is then followed from the system's functions back through all layers.
- When it is taken into use, the library asks for three blocks and compares them with what the system's allocator says
  about their size. Arguments in another order, or memory that is not the system's, are noticed there.

Proven on both: signatures, the layers, the counters. Proven on Linux: the running client, see the end.

## The interface thread

It is the main thread of the process on both systems. GPUI hands it work through a dispatcher, an object with a table of methods.
The fifth entry behind the three that describe the object is the same on both systems: first "is this the
interface thread", then "work for the background", then "work for the interface".

**macOS.** That method gives the task to `dispatch_async_f` with the system's queue for the main thread. So
the library uses the same queue, without the client's code and without a hook. The anchor only proves
that the client does it this way: a text of the background method, the entry behind it, and its use of that queue.

**Linux.** The dispatcher has a queue and an `eventfd`. The method adds the task to the queue under a lock and
writes to the `eventfd`, which wakes the event loop (`calloop`). The loop takes everything that waits, in order, and
runs each task between two events, when nothing of the client is in the middle of anything.

| | |
| --- | --- |
| `post(dispatcher, task, urgency)` | Urgency 1 is high, 2 normal, 3 low; 0 ends the program. Takes the task. Each urgency has its own queue, and work of one urgency runs in the order it came. When the loop has ended, the task is forgotten and nobody is told. |
| A task | One address. In front is a table of methods, of which the client uses `cancel` at 0x10, `destroy` at 0x18 and `run` at 0x20. Then a word with flags and the number of owners, a place for somebody who waits, a flag, the place in the source, and the time it was made. The library writes the same start and has its own methods. |

Only the client has the dispatcher. The platform code makes it once and gives a share of it to the constructor of the
background executor first. That constructor is hooked: it takes three addresses, runs once at the start, and the client
does not catch a panic in it. The library keeps a share and compares the table of methods with the one it located. All
work then goes through the client's own method, which is not hooked.

- Anchors: the text that the background method ends the program with leads to the method, the table that lists it to
  the entry behind, the use of the table to the platform's constructor, and the first call that gets this table to the
  function that is hooked. Both methods must add to the queue through the same function. What that one drops a task with
  leads to the handler of the event loop: the only function that runs a task, drops one with the same step, and is known by its
  address alone. On macOS the handler is what the method gives to the system's queue.
- Proven on both, in every build anew: how a task is run, read and dropped. See the table of facts.
- Inferred: that the client never looks at other parts of a task of this kind. Every place that handles the queue was
  read, and the running client showed nothing else.

## A new frame

The app keeps a list of effects. "Refresh all windows" is one of them: it marks every window as changed, cached
parts included, and the client draws it with its next frame.

| | |
| --- | --- |
| `refresh_windows(app)` | Adds that effect, and does nothing else. When the list is carried out, each window is marked as to be refreshed as a whole and as changed. |
| `queue_effect(app, effect)` | Adds any effect. Called for every change that the interface is told about, always while the client itself is changing its app. |

The client's app is an object that only the interface thread may change, and only while nobody else does. The client guards it with a
flag and a counter whose places differ from build to build, so the library never takes the app by itself. It hooks
`queue_effect`, and when a frame was asked for, it adds the refresh there first. The client carries out the list at the
end of the same change. `queue_effect` runs no code of the interface, so no panic of the interface passes the hook.

**It is not for animations.** Each request marks every window to be drawn as a whole, cached parts included, and it comes with the
client's next change, which took up to 1.0 s in an idle client. It is for a change that happens once, such as new colors or
a setting. Something that moves has to use the client's own way to animate, inside a hook that gets a window.

So a request waits for the client's next change. Without the anchor there is no request, and a change shows with
the next frame that the client draws by itself.

- Anchors: the text that the client logs for a redraw of the whole app leads to one function. It calls `refresh_windows`
  and, through a second function, `queue_effect`. The two are recognized because both call the code that makes the list
  longer, and only `queue_effect` is called from over a thousand places.
- Proven on both: both signatures and the list. Proven on Linux: what the effect does to each window, and the
  running client, see the end.
- Inferred: that the effect does the same on macOS, and that the frame then shows. Todo 17 sees it first, when colors change.

**The function that carries out the list is not hooked on purpose.** It would be the simplest place, but all code of the
interface runs inside it, the client catches panics there and shows a crash screen, and a hook would turn each into the end of
the process.

## The facts that the library relies on

`crates/lyracord-host/src/runtime` uses the client only in the ways of this table. The locator follows the values through the
client's code (`src/trace.rs`) and proves each fact in each build. If one is different, its anchor is `Incompatible`.

**That something is not done is only known when the value was followed to its end on every path.** So each value keeps the names
of all that it was made from, also where the tracer cannot tell how. Once such a value is used as an address, goes to memory, is
handed on, or can be seen on the stack by code that is not followed, the trail is lost. The same holds for an instruction that is not
known, a jump whose target is not, calls that are too deep, and too much work. An answer about everything that a value does is a
`Followed`: either `Whole` or `Lost`. It has no shortcut to a yes or no, so the compiler makes each proof decide, and here `Lost`
always means `Incompatible`. What was merely seen can be asked without it, but only to show that something *is* done.

**The answer about a value covers whatever holds it**: each address that leads to it, such as the place of a task, or a closure
with the task inside. Whoever gets a holder can read the value there. So a call that gets one is followed with that holder, and if it does
anything to the value, gives the holder back, or is not followed, the value is lost. The same goes for a holder that is stored in
memory, and for a variable of the program, which every called function can reach. This is part of `Trace::uses_of` and
`uses_after`, so no proof can leave it out. A proof that knows what a call does with a holder names that call in `Trace::uses_besides`; only the
methods of a task are such calls, because those are the library's own. A function that does nothing with a value but give it back
counts as well when its result is used, because the value has another name from there on.

The tests are in `crates/lyracord-locate/tests/locate/shared_facts.rs`: each changes this one thing in a program for both
processors, or for the one that has it. Those of the tracer itself are in `crates/lyracord-locate/src/trace/tests.rs`.

| Fact | Code of the client that proves it | Test that fails without the proof |
| --- | --- | --- |
| **Allocator** | | |
| `allocate(size, alignment)`, in this order | What `malloc` and `posix_memalign` get, back through the counting layer | "`allocate` gets the size first" |
| `release(address, size, alignment)`, in this order | What `free` and the counter get, back through the counting layer | "`release` gets the address first", "... the size behind the address" |
| They use 2 and 3 arguments, none of them a fraction, on the stack, or the address for a large result | Both functions and what they call, or a caller that leaves the register as it found it | `a_function_with_another_argument_is_incompatible` |
| `release` is the one that everything uses | Over a thousand callers | `finds_the_functions_that_everything_uses`, beside one with few callers |
| The memory is the system's, and null means none | Also tried out when it is taken into use | `memory_goes_both_ways_and_nothing_is_lost` (host) |
| **Interface thread** | | |
| The run step is the method at 0x20 of a task's table, and gets the task | The step that the event loop's handler calls | "the run step uses the fifth method", `a_loop_without_the_run_step_is_incompatible` |
| Place at 0x28, seconds at 0x30, nanoseconds at 0x38, and nothing else is read | The handler, which hands the three to one function before it runs the task | "the loop reads where and when the task was made", "the loop reads no other place, with the task taken back from the stack", "... with an address that it calculates", "an address that is lost is not taken for no address" |
| After its run a task is not touched, because the library has freed it | All code of the handler behind the run step | "the loop leaves a task alone once it has run", "..., on the stack too", "the loop hands the task to nobody once it has run", "the loop keeps the task nowhere" |
| `cancel` at 0x10, then `destroy` at 0x18, both with the task, and no other method | The drop step that the queue and the handler use | "the drop step cancels with the third method and frees with the fourth", "the drop step cancels before it frees", "the drop step calls no other method", "the drop step leaves a task alone once it is freed" |
| The methods have six entries, 0x00 to 0x28. The last one is a number that goes to `cancel` and nowhere else; the library has 0 there | The same drop step, and the run step, which reads only its own entry | "the methods have six entries", "the number in the methods goes to `cancel` alone" |
| Nobody else gets what leads to the task: its place in the drop step, its closure in the handler | The same two functions, and each call that gets one of these | `a_drop_step_that_shows_the_place_of_a_task_is_incompatible`, `a_loop_that_shows_its_closure_is_incompatible`; holders inside holders: `a_call_that_gets_what_holds_a_value_is_followed_with_that` (tracer) |
| State at 0x08, who waits at 0x10, and nothing else is used | The same drop step | "the drop step notes it in the second word" |
| The queue takes the task as an address, does not look into it, and puts it into its memory | `post`, the function that adds to the queue, and every function that these hand it to | "the queue does not look into a task", "the queue does not look into a task that it takes back from the stack", "nobody looks into a task that the queue gives back", "the queue keeps the task" |
| `post(dispatcher, task, urgency)`, 3 arguments | `post`, and where the queue's function gets them from | "`post` only hands on what it gets" |
| Urgency 2 is taken | The way through the queue's function with this number | `a_queue_that_refuses_the_urgency_of_lyracord_is_incompatible` |
| The dispatcher has an alignment of at most 16, so it lies 16 bytes behind its counts | Size and alignment in its table | `a_dispatcher_with_a_gap_in_front_is_incompatible` |
| What is handed over is the start of this shared object, as large as 16 bytes and the dispatcher | The platform's constructor, where it asks for the memory | "the dispatcher is as large as its table says, behind two counts" |
| The number of owners is its first word | The hooked constructor, which adds one there | "the dispatcher has its counts in front" |
| `hand-over(result, shared, methods)`, 3 arguments, with the methods in the third | The constructor, and the call with the table | `a_function_with_another_argument_is_incompatible`; that only these methods count: `memory_work_and_frames_reach_the_client` (host) |
| macOS: interface work goes to `dispatch_async_f` with the main queue | `post` | `finds_the_functions_that_everything_uses`, with the file that does not name its imports |
| **Frame** | | |
| `queue_effect(app, effect)` and `refresh_windows(app)`, 2 and 1 arguments | Both functions and what they call | `a_function_with_another_argument_is_incompatible` |
| Both get the same app and add to the same list | The same part of the first argument goes to the function that makes the list longer | "both functions add to one list of the same app" |
| The original has to run exactly once | Ours, not the client's | `memory_work_and_frames_reach_the_client` (host) |

On macOS the library gives the system's queue its own work and makes no task and no dispatcher. The facts about tasks and the
alignment are checked there all the same. A build that changes them loses the interface thread on macOS until the locator was looked
at, although the library might still work. This is on purpose: it means that the client handles its work differently.

### Where else something holds what a fact is about

| Fact about | What holds it | Why it is covered |
| --- | --- | --- |
| A task in the handler | On Linux the closure, on macOS nothing: the handler gets the task itself | The rule above |
| A task in the drop step | Its place | The rule above |
| A task in `post` and the queue's functions | Nothing, each gets the task itself. Then the queue's memory | Each function that gets the task is followed. The queue's memory is a risk, see below |
| The methods, and the number in them | The task | The rule above. Only `cancel`, `destroy` and the run step get the task, and nobody gets the address of the methods |
| The dispatcher | The shared object, and whoever has a share | The facts say only what *is* there: size, alignment, counts in front, methods. None says that nobody else uses it. The client does, and the counts are made for that |
| The list of effects | The app | The fact is that both functions add to the same part of the same app. The refresh gives its app to that one call only, and a holder of the app inside the refresh could only be on its stack, which is followed |
| The app | Whoever called | It is the client's. The library passes it on within the same call and keeps nothing |
| The numbers of the allocator | Nothing, they are in registers | What is given on the stack makes the function one with "arguments of another kind" |

### What is not proven

| Risk | Why it stays, and what would happen |
| --- | --- |
| What becomes of a task in the queue's own memory, until the handler gets it | Memory is not followed once something lies there. On macOS that memory is the system's. On Linux the functions that take a task out and make the closure for the handler were read by hand in the pinned build, and only hand it on. If one looked into the task at a new place, the client would take the library's data for its own: a crash at the first posted work, which the self-test shows. |
| Two names for one address, such as two fields with the same pointer | The code does not show it. What is stored in memory counts as a use, so only a second name that was there before could hide one. |
| Registers that a called function leaves as they were against the convention | That an argument does not exist is also concluded from a caller that leaves the register as another call left it. The one exception on macOS, a thread's own variables, is known. Rust has a convention for rare functions that keeps more registers; a wrong conclusion would take two such rarities at once. |
| An argument whose content is undefined | A caller may leave any register as it is for an argument that it has no value for, such as the second half of an `Option<u64>` that is `None`. Then that argument is taken for one that does not exist. Its first half is always set and is counted, so a new argument of this kind is still noticed. |
| Who else has the address of something already | The question covers what a function does with what it gets, and all that it calls. Whoever gave it a value, or returned one, may still have it: for the task in the queue that is the row above. |
| A jump table with a gap | It is read up to the first word that is no entry. Compilers make none with a gap. |
| A result that `queue_effect` might return one day | Callers do not tell reliably whether they use one. Today it returns nothing. |
| Landing pads, the code after a panic of the client | No instruction leads there. They drop the task with the step that is proven, and that step is followed. |
| The bits in the state of a task: queued, one owner | Only their place is proven. With other bits the client would not free a task that never ran: some lost memory while it ends. |
| The form of a place in the source: text, its length, line, column | It is the Rust compiler's, and the client hands it on unread. With another one a timing report of the client could read a wrong length. `lyracord-image` reads the same form, and its tests on the real files fail then. |
| The clock of the time in a task | The handler only hands it on. With another clock the client's own timings would be wrong. |
| That the handler found is the one of this queue | It is the only one that is recognized; with a second one the anchor is `Ambiguous`. If the real one changed and another one looked like it in the same build, the client would crash at the first posted work. |
| That the dispatcher is made on the interface thread, and that work runs in order | Seen in the running client by the self-test, not in the code. |
| That the client may change its app whenever it calls `queue_effect` | The function itself changes the app, so its caller must be allowed to. |
| That the effect of `refresh_windows` draws everything | The client's function for a redraw of the whole app uses it. Pixels were not compared. |

## Rules for the sites

1. Work on the interface thread has to be short. Nothing is drawn meanwhile.
2. A hook that runs inside the client's own code has the app or a window among its arguments. Work that was posted has
   neither, and must not take them from a place where an earlier call left them.
3. `run` waits with a limit. On the interface thread it runs at once, because waiting there would never end. Never call
   `request_frame` for each step of an animation.
4. After a late answer the work does not run any more. After `Unfinished` it still runs to its end.
5. When the process ends, `post` and `run` say `Ending`, on the interface thread too, and what waits is dropped without having run.
6. A panic in posted work is caught and counted in `status.json`. It never reaches the client.

## When shared work crashes the client

Today a crash in posted work or in the frame hook names nobody. In the first 30 seconds two of them lead to a start without hooks. Later
it takes three crashes in a row, and every clean end sets the counter back. So a crash at one certain click can come back for days.

**Proposal, not built:** the smallest rule that fits `lyracord_core::recovery` is that shared work has a name while it runs, like a
site during its first call.

1. The constructor maps one page of a file `work.mark` next to `recovery.json`. It holds the process id and one byte for each
   shared anchor. The library sets the byte before its own code runs on the interface thread, and clears it behind. That costs two
   writes to memory, and the system keeps the page when the process dies.
2. Before the last run is settled, a byte that is still set for this process id names that anchor in the run.
3. The table of ends stays as it is: whatever counts against a named site counts against the anchor. It is off from the next
   start on, both counters go back to 0, and the sites that need it say why they are off. A new version or `--normal` gives
   it a new chance.

It is described and not built because it is not small: the names in `recovery.json` are sites today, and an unknown name makes an older
version take the file for damaged. So it needs a new kind of name in the file, in the plan, in `status.json` and in `lyracord doctor`, next
to the mapped page. Writing the marker file for each piece of work instead would be simple, but costs up to a millisecond of
the interface thread each time.

## How the client starts programs

Checked for the library's stand-ins for `posix_spawn`, `posix_spawnp` and `execvp` on Linux:

| File | Ways |
| --- | --- |
| The client, `discord_media` | `posix_spawnp`, and `fork` with `execvp` where the standard library needs it. `pidfd_spawnp` is in the standard library, but no code that starts a program asks for it (inferred from the code; not seen in the running client). |
| `libdiscord_media_core.so` | The same, and `posix_spawn`. |
| `libcef.so`, the web views | Also `execv`, `execlp`, `system` and `clone`. |
| The crash handler, the codec helpers | None. |

No file imports `vfork`, and the client has no `vfork`, `clone` or `execve` system call of its own.
**A program that the web views start through `execv`, `execlp` or `system` inherits the library.** Rule 1 of the host
crate then holds in it: it does nothing there.

On macOS the client imports `posix_spawnp`, `fork` and `execvp`.

## Measured in the running client on Linux, 2027-01-01

Official linux-x64 2.0.102204, release build of the library with its test switches,
`LYRACORD_QA_SELF_TEST=runtime`:

| | Signed in | Signed out |
| --- | --- | --- |
| 10,000 blocks from four threads, of 1 to 9000 bytes and alignments of 1 to 128, each freed on another thread | all whole | all whole |
| 1,000 pieces of work on the interface thread | in order, 1 to 89 ms in five starts | in order, 1 to 12 ms in two |
| From the request for a frame to the client's next change, nobody touching it | 0 to 1.0 s | 0.6 s |
| The same without the frame anchor | not run | reports `next` and passes |

The constructor searched nothing, because the launcher had filled the cache; taking everything into use took it
0.8 ms. Idle, the client used 0.2% of a core with the library and without it. The launcher's search takes
2 to 5 s on a busy machine, once for each build of the client and of Lyracord.

Still open for macOS: everything in this section.

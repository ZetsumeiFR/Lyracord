// The body of a visit's watcher. It looks at the copy from before its start, without a pause, and ends it at the first
// sign of a missing separation. A watchdog of its own ends the copy when the watcher dies, and the other way round.
import { existsSync, readdirSync, statSync, utimesSync } from "node:fs";
import { join } from "node:path";
import { lock, unlock } from "./mac-copy-bundle.ts";
import { inCopy, leaveRunning, type Process, processes, responsibleFor, startedAt, stop, strangers } from "./mac-copy-processes.ts";
import { passwordDialogs, readLogs, realRoots, regularMains, type Roots, summarize, surroundings, verdict } from "./mac-copy-watch.ts";
import { endWatchdog, runs, startWatchdog } from "./mac-copy-watchdog.ts";
import { unexpected, unseen } from "./mac-visit-look.ts";
import { environment, everything, launchLog, launchSaid, type Place, replace, type Watch, watchFile } from "./mac-visit-place.ts";

/** A visit in which nobody does anything any more ends by itself. */
const LONGEST_MS = 60 * 60_000;
/** For a click in the Dock, or for a copy that is made first. */
export const PATIENCE_MS = 5 * 60_000;
/** The client ends before it starts itself again. */
const RESTART_MS = 5_000;
/** By then the client has written into its data folder. */
const SETTLED_MS = 20_000;
const LOOK_MS = 5_000;
/** Longer than any look takes, also one that waits for `lsof` in vain. */
const FROZEN_MS = 15_000;
/** One look can fail because a program is just ending. */
const MOST_MISSES = 2;

/** The client and its helpers, without what the launcher runs for a moment to check the copy. */
export function clients(list: readonly Process[], place: Place): Process[] {
  const copy = inCopy(list, place.app);
  const launchers = new Set(inCopy(list, place.root).filter((each) => !copy.includes(each)).map(({ pid }) => pid));
  return copy.filter(({ parent }) => !launchers.has(parent));
}
/** Its program also starts the helpers of the web framework, and is one of them a moment later. */
export function mains(list: readonly Process[], place: Place): number[] {
  const own = clients(list, place);
  return own.filter(({ path, parent }) => path === place.main && !own.some(({ pid }) => pid === parent)).map(({ pid }) => pid);
}

const openFiles = (pids: readonly number[]) =>
  Bun.spawnSync(["/usr/sbin/lsof", "-n", "-P", "-p", pids.join(","), "-Fn"], { stdin: "ignore", timeout: LOOK_MS }).stdout.toString();

/** What the running programs say about the separation. `first` ran before the copy, `responsible` answers for the copy to macOS. */
export function separation(first: readonly Process[], list: readonly Process[], place: Place, roots: Roots, responsible: readonly number[]) {
  const own = clients(list, place).map(({ pid }) => pid);
  return {
    // One that has ended, as the client before its last helper, is nobody else.
    otherResponsible: responsible.some((pid) => !own.includes(pid) && list.some((each) => each.pid === pid)),
    passwordDialogs: passwordDialogs(list),
    foreignPrograms: strangers(list, place.app).length,
    regularRestarted: regularMains(list, roots) !== regularMains(first, roots),
  };
}

const isEmpty = (folder: string) => !existsSync(folder) || !readdirSync(folder).length;

/** From here on the copy can be started. Returns when the launcher is there, so that it is ended with everything else. */
async function open(place: Place, launch: readonly string[]): Promise<void> {
  unlock(place);
  if (!launch.length) return;
  leaveRunning(launchLog(place), ["/bin/sh", "-c", '"$@"; echo "launcher ended with $?"', "sh", ...launch], environment(place));
  for (const end = Date.now() + LOOK_MS; Date.now() < end; await Bun.sleep(20)) {
    if (inCopy(processes(), place.root).length || hasEnded(place)) return;
  }
  throw new Error("the launcher did not start");
}
const hasEnded = (place: Place) => /^launcher ended/m.test(launchSaid(place));

/** For the watchdog: whether the watcher has looked lately. It writes the file first when it has let the copy start. */
export function looksLately(place: Place): () => boolean {
  const begun = Date.now();
  return () => {
    const seen = statSync(watchFile(place), { throwIfNoEntry: false })?.mtimeMs ?? begun;
    return Date.now() - Math.max(seen, begun) < FROZEN_MS;
  };
}

/** `launch` is the command of the launcher, or nothing for a start from the Dock. */
export async function watch(place: Place, launch: readonly string[], log: (line: string) => void): Promise<number> {
  let signal = "";
  for (const name of ["SIGTERM", "SIGINT", "SIGHUP"] as const) process.on(name, () => (signal = name));
  const copy = { ...place, ...everything(place) };
  const watchdog = await startWatchdog(copy, LONGEST_MS / 1000, "mac-visit.ts");
  const me = { pid: process.pid, started: startedAt(process.pid) };
  const begun = Date.now();
  let [since, lastSeen, looks, misses] = [0, 0, 0, 0];
  const say = (state: Watch["state"], reason = "") => replace(watchFile(place), JSON.stringify({ ...me, state, reason, looks, since }));
  let state: Watch["state"] = "stopped";
  let reason = "the watcher failed";
  try {
    const roots = realRoots();
    const first = processes();
    const around = surroundings();
    let isOpen = false;
    for (;;) {
      if (isOpen) utimesSync(watchFile(place), new Date(), new Date());
      const list = processes();
      const own = clients(list, place);
      const all = inCopy(list, place.root).filter(({ path }) => path.startsWith(`${place.root}/client`)).map(({ pid }) => pid);
      const files = all.length ? openFiles(all) : "";
      // One that has ended meanwhile need not be named.
      const missed = unseen(files, all);
      const hasMissed = missed.length > 0 && processes().some(({ pid }) => missed.includes(pid));
      misses = hasMissed ? misses + 1 : 0;
      const now = Date.now();
      reason =
        unexpected(files, place.root, roots) ||
        (misses >= MOST_MISSES ? "the open files of the copy cannot be seen" : "") ||
        (now - begun > LONGEST_MS ? "the visit took too long" : "") ||
        verdict({
          signal: "",
          watchdogRuns: runs(watchdog),
          ended: "",
          ...separation(first, list, place, roots, responsibleFor(own.map(({ pid }) => pid))),
          updaterAtWork: summarize(readLogs(join(place.run, "logs")), "").updaterAtWork,
          forbiddenFiles: 0,
          surroundingsChanged: surroundings() !== around,
          dataFolderUnused: since > 0 && now - since > SETTLED_MS && isEmpty(place.run),
        });
      if (reason) return 1;
      if (mains(list, place).length) {
        lastSeen = now;
        since ||= now;
        if (!hasMissed) looks += 1;
        say("running");
      }
      const gaveUp = !since && (now - begun > PATIENCE_MS || (hasEnded(place) && !all.length));
      if (signal || gaveUp) break;
      if (!isOpen) {
        await open(place, launch);
        isOpen = true;
        say("waiting");
      }
      if (lastSeen && now - lastSeen > RESTART_MS) {
        // Lock first and look again, so that no start can slip in between.
        lock(place);
        if (!mains(processes(), place).length) break;
        unlock(place);
      }
      await Bun.sleep(100);
    }
    state = "ended";
    return 0;
  } finally {
    // At once, because ending takes a moment.
    if (reason) say("running", reason);
    lock(place);
    if (await stop(copy, log)) [state, reason] = ["stopped", `${reason || "it was asked to end"}; A PROGRAM OF THE COPY STILL RUNS`];
    try {
      await endWatchdog(copy, watchdog);
    } finally {
      // Last: the next step waits for it, and would meet this watchdog otherwise.
      say(state, reason);
    }
  }
}

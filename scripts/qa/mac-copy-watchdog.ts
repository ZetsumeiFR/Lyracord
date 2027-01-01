// A process of its own that stops and locks the copy when the session script ends, however it ends. Runs on the Mac.
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type Folders, lock } from "./mac-copy-bundle.ts";
import { leaveRunning, startedAt, stop } from "./mac-copy-processes.ts";
import { Refusal } from "./mac-lib.ts";
import { qaPath } from "./mac-output.ts";

export type Known = { readonly pid: number; readonly started: string };
type Record = Known & { readonly script: number };

/** Time after the end of a session in which the script itself stops the copy. */
const GRACE_SECONDS = 40;

const fileOf = ({ root }: Folders) => join(root, "watchdog.json");
export const runs = ({ pid, started }: Known) => started !== "" && startedAt(pid) === started;

/** A record is damaged while its watchdog writes it, and stays so when that was interrupted. */
function recorded(copy: Folders): Record | "damaged" | undefined {
  if (!existsSync(fileOf(copy))) return undefined;
  const text = readFileSync(qaPath(`${copy.name}/watchdog.json`, "file"), "utf8");
  const [, pid, started, script] = /^\{"pid":(\d+),"started":"([^"]+)","script":(\d+)\}$/.exec(text) ?? [];
  return started ? { pid: Number(pid), started, script: Number(script) } : "damaged";
}

/** Whether one runs, or may run. */
export function hasWatchdog(copy: Folders): boolean {
  const known = recorded(copy);
  return known === "damaged" || (known !== undefined && runs(known));
}

/**
 * Returns only when the watchdog runs for this script. Its record also keeps a second session out. `command` is the script
 * that has the command `watchdog`.
 */
export async function startWatchdog(copy: Folders, seconds: number, command = "mac-copy.ts"): Promise<Known> {
  const earlier = recorded(copy);
  if (earlier === "damaged") {
    throw new Refusal(`${copy.name}/watchdog.json is damaged, so it is not known whether a watchdog runs: run stop, then delete that file`);
  }
  if (earlier && runs(earlier)) throw new Refusal("another session is being watched");
  if (earlier) rmSync(fileOf(copy));
  const argv = [join(import.meta.dir, command), "watchdog", copy.name, String(process.pid), startedAt(process.pid), String(seconds)];
  leaveRunning(join(copy.root, "watchdog.log"), [process.execPath, ...argv]);
  for (const end = Date.now() + 10_000; Date.now() < end; await Bun.sleep(100)) {
    const now = recorded(copy);
    if (now && now !== "damaged" && now.script === process.pid && runs(now)) return now;
  }
  throw new Refusal("the watchdog did not start; the copy stays locked");
}

/** Ends the watchdog after the script stopped and locked the copy, so that it cannot touch a later session. */
export async function endWatchdog(copy: Folders, watchdog: Known): Promise<void> {
  if (runs(watchdog)) process.kill(watchdog.pid, "SIGTERM");
  for (const end = Date.now() + 30_000; runs(watchdog); await Bun.sleep(100)) {
    if (Date.now() > end) throw new Error("the watchdog does not end");
  }
  rmSync(fileOf(copy), { force: true });
}

/**
 * The body of the watchdog. Asked to end, it also stops and locks the copy: it never leaves one unwatched. `isAwake` says whether
 * the script still does its work: one that stands still is as good as gone, and is ended too.
 */
export async function watch(copy: Folders, script: Known, seconds: number, log: (line: string) => void, isAwake = () => true): Promise<number> {
  let asked = false;
  for (const signal of ["SIGTERM", "SIGINT", "SIGHUP"] as const) process.on(signal, () => (asked = true));
  const record: Record = { pid: process.pid, started: startedAt(process.pid), script: script.pid };
  writeFileSync(qaPath(`${copy.name}/watchdog.json`, "absent"), JSON.stringify(record), { flag: "wx", mode: 0o600 });
  const end = Date.now() + (seconds + GRACE_SECONDS) * 1000;
  while (!asked && Date.now() < end && runs(script) && isAwake()) await Bun.sleep(300);
  // Lock first: a program that is about to start then fails, and one that runs is not affected.
  lock(copy);
  if (!isAwake() && runs(script)) process.kill(script.pid, "SIGKILL");
  const code = await stop(copy, log);
  rmSync(fileOf(copy), { force: true });
  return code;
}

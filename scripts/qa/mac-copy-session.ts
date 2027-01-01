// Starts the managed Phoenix copy, watches it and stops it. Runs on the Mac.
import { existsSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { environment, type Folders, lock, makeRunFolders, readPlist, tool, unlock } from "./mac-copy-bundle.ts";
import { checkGoAhead, identityOf, useGoAhead } from "./mac-copy-consent.ts";
import { inCopy, processes, responsibleFor, stop, strangers } from "./mac-copy-processes.ts";
import { leaks, passwordDialogs, readLogs, realRoots, regularMains, type Roots, summarize, surroundings, verdict } from "./mac-copy-watch.ts";
import { endWatchdog, runs, startWatchdog } from "./mac-copy-watchdog.ts";
import { Refusal, UsageError } from "./mac-lib.ts";
import { qaPath } from "./mac-output.ts";

export const PROFILE = join(import.meta.dir, "mac-copy.sb");

/** A: no network. B: blank sign-in screen. C: the user signs in and answers permissions. D: what survives resign. */
export const STARTS = {
  A: { network: "off", permissions: "off", seconds: 60 },
  B: { network: "on", permissions: "off", seconds: 120 },
  C: { network: "on", permissions: "on", seconds: 480 },
  D: { network: "off", permissions: "on", seconds: 45 },
} as const;
export type Letter = keyof typeof STARTS;

export function parseLetter(value: string | undefined): Letter {
  if (value === "A" || value === "B" || value === "C" || value === "D") return value;
  throw new UsageError("start is one of A, B, C, D");
}

export function sandboxed(copy: Pick<Folders, "app" | "run">, roots: Roots, network: string, permissions: string, argv: readonly string[]) {
  const values = { APP: copy.app, RUN: copy.run, REGULAR: roots.regular, HOME: roots.home, NETWORK: network, PERMISSIONS: permissions };
  return ["/usr/bin/sandbox-exec", "-f", PROFILE, ...Object.entries(values).flatMap(([key, value]) => ["-D", `${key}=${value}`]), ...argv];
}

export function startCommand(letter: Letter, copy: Folders, roots: Roots) {
  const { network, permissions } = STARTS[letter];
  return sandboxed(copy, roots, network, permissions, [copy.main, "--secrets", "file"]);
}

/** Forgets everything the copy stored, so that no account data stays behind. */
export function wipe(copy: Folders): void {
  if (inCopy(processes(), copy.app).length) throw new Refusal("the copy is running");
  clearForStart("A", copy);
}

/**
 * Every start begins empty, except D. It keeps what C stored, so a sign-in screen proves that the sign-in
 * was not stored. Only the log and the permission states go, because D has to write its own.
 */
export function clearForStart(letter: Letter, copy: Folders): void {
  const old = letter === "D" ? ["run/data/logs", "run/data/device_prefs.json"] : ["run"];
  for (const path of old) {
    const kind = path.endsWith(".json") ? "optional-file" : "optional-directory";
    if (existsSync(join(copy.root, path))) rmSync(qaPath(`${copy.name}/${path}`, kind), { recursive: true });
  }
  makeRunFolders(copy);
}

export function buildStarter(output: string): string {
  tool(["/usr/bin/clang", "-Wall", "-Werror", "-o", output, join(import.meta.dir, "mac-starter.c")]);
  return output;
}

const SIGNALS = ["SIGTERM", "SIGINT", "SIGHUP"] as const;

/** Runs the copy for a bounded time and stops it on the first sign of a missing separation. */
export async function session(letter: Letter, copy: Folders, roots: Roots, seconds: number, log: (line: string) => void): Promise<number> {
  if (inCopy(processes(), copy.app).length) throw new Refusal("the copy is already running");
  const watchdog = await startWatchdog(copy, seconds);
  let signal = "";
  const note = (name: string) => (signal = name);
  for (const name of SIGNALS) process.on(name, note);
  let problem = "";
  try {
    clearForStart(letter, copy);
    const starter = buildStarter(join(copy.root, "starter"));
    const regular = regularMains(processes(), roots);
    const before = surroundings();
    const plist = Object(readPlist(join(copy.app, "Contents/Info.plist"))["LSEnvironment"]);
    const env = { ...plist, ...environment(copy), PATH: "/usr/bin:/bin", USER: process.env["USER"], LANG: "en_US.UTF-8" };
    unlock(copy);
    const child = Bun.spawn([starter, ...startCommand(letter, copy, roots)], { env, cwd: copy.run, stdin: "ignore", stdout: "ignore", stderr: "ignore" });
    const started = Date.now();
    while (!problem && Date.now() - started < seconds * 1000) {
      await Promise.race([child.exited, Bun.sleep(1000)]);
      const list = processes();
      const pids = inCopy(list, copy.app).map(({ pid }) => pid);
      const open = pids.length ? tool(["/usr/sbin/lsof", "-n", "-P", "-p", pids.join(","), "-Fn"], [0, 1]).out : "";
      problem = verdict({
        signal,
        watchdogRuns: runs(watchdog),
        ended: String(child.signalCode ?? child.exitCode ?? ""),
        otherResponsible: responsibleFor(pids).some((pid) => !pids.includes(pid)),
        passwordDialogs: passwordDialogs(list),
        updaterAtWork: summarize(readLogs(join(copy.run, "data/logs")), "").updaterAtWork,
        forbiddenFiles: leaks(open, roots).length,
        foreignPrograms: strangers(list, copy.app).length,
        regularRestarted: regularMains(list, roots) !== regular,
        surroundingsChanged: surroundings() !== before,
        dataFolderUnused: Date.now() - started > 20_000 && !readdirSync(join(copy.run, "data")).length,
      });
    }
  } finally {
    try {
      // Lock first: a program that is about to start then fails, and one that runs is not affected.
      lock(copy);
      if (await stop(copy, log)) problem ||= "the copy could not be stopped";
    } finally {
      await endWatchdog(copy, watchdog);
      for (const name of SIGNALS) process.off(name, note);
    }
  }
  const preferences = join(copy.run, "data/device_prefs.json");
  for (const fact of summarize(readLogs(join(copy.run, "data/logs")), existsSync(preferences) ? readFileSync(preferences, "utf8") : "").facts) log(fact);
  log(problem ? `STOPPED: ${problem}` : `ran ${seconds} s without a finding`);
  return problem ? 1 : 0;
}

/** The only way to the real copy: checks the go-ahead value and the signature, uses the value up, then runs the session. */
export async function start(letter: Letter, value: string, copy: Folders, seconds: number, log: (line: string) => void): Promise<number> {
  checkGoAhead(value, letter, () => identityOf(copy, PROFILE));
  useGoAhead(value, copy);
  return session(letter, copy, realRoots(), seconds, log);
}

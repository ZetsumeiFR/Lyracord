#!/usr/bin/env bun
// A visit: starts of the product's copy while the user is there. Runs on the Mac: bun scripts/qa/mac.ts exec bun
// scripts/qa/mac-visit.ts <command>. See docs/qa-mac.md, "A visit".
import { chmodSync, copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { lock, tool } from "./mac-copy-bundle.ts";
import { checkGoAhead, goAhead, useGoAhead } from "./mac-copy-consent.ts";
import { inCopy, leaveRunning, processes, stop } from "./mac-copy-processes.ts";
import { readLogs, summarize } from "./mac-copy-watch.ts";
import { hasWatchdog, watch as watchTheWatcher } from "./mac-copy-watchdog.ts";
import { Refusal, UsageError } from "./mac-lib.ts";
import { changes, countCrashes, describeStatus, ownCrashes, recordNames, type Surroundings } from "./mac-visit-look.ts";
import { environment, everything, isLooking, launchLog, launchSaid, lyracord, type Place, readWatch, replace, visitIdentity, visitPlace, watchFile } from "./mac-visit-place.ts";
import { looksLately, mains, PATIENCE_MS, watch } from "./mac-visit-watch.ts";

const USAGE = `usage: mac-visit.ts <command>
  prepare <debug|release>     put the built program, libraries and helper into ~/lyracord-qa/visit; starts nothing
  before                      note the crash reports and what is around the copy
  plan <step> [arguments]     print the go-ahead value of a step: ask the user, then do the step; starts nothing
  status                      what runs, who watches, what the client logged, how many sites there are
  records                     names of Lyracord's and Discord's keychain records, without accounts
  stop                        end everything of the visit; needs no value
  after                       what is new since before, which is then forgotten
steps, each as <step> --go-ahead <value> [arguments]:
  launch [lyracord arguments] start the copy and its watcher; both go on when this command has ended
  dock                        start only the watcher, then wait for the user's click in the Dock
  handover                    launch once more: the running copy has to take it, and no window may say otherwise
  resign                      as an update does: the next launch makes a copy with another signature`;

const STEPS = ["launch", "dock", "handover", "resign"];
/** `lyracord launch` refuses a second start before the client is ten seconds old, with a window. */
const READY_MS = 12_000;
/** A program that ends at once can be there for one look. */
const STEADY = 4;

const log = (line: string) => console.log(line);

async function until(condition: () => boolean, milliseconds: number): Promise<boolean> {
  for (const end = Date.now() + milliseconds; Date.now() < end; await Bun.sleep(50)) if (condition()) return true;
  return condition();
}

/** The launcher and the watcher stay for a few seconds after the copy. */
async function refuseWhileRunning(place: Place): Promise<void> {
  if (inCopy(processes(), place.app).length) throw new Refusal("the copy is running");
  const isOver = () => !inCopy(processes(), place.root).length && !isBeingWatched(place);
  if (!(await until(isOver, 20_000))) throw new Refusal("the last start does not end: run stop");
}

const isBeingWatched = (place: Place) => isLooking(readWatch(place)) || hasWatchdog(place);

/** The watcher alone lets the copy start, and starts it itself when there are words for the launcher. */
async function startWatcher(place: Place, launch: readonly string[] = []): Promise<number> {
  for (const file of [watchFile(place), launchLog(place)]) rmSync(file, { force: true });
  leaveRunning(join(place.root, "visit-watch.log"), [process.execPath, process.argv[1] ?? "", "watch", ...launch]);
  if (!(await until(() => readWatch(place) !== undefined, 20_000))) throw new Refusal("the watcher did not start, so nothing was started");
  return waitForCopy(place);
}

/** Until the copy runs and is watched, or one of the two has ended. */
async function waitForCopy(place: Place): Promise<number> {
  const runs = () => (readWatch(place)?.looks ?? 0) >= STEADY;
  if (isLooking(readWatch(place)) && !launchSaid(place)) log("the copy can be started now");
  await until(() => runs() || !isLooking(readWatch(place)), PATIENCE_MS + 30_000);
  if (runs() && isLooking(readWatch(place))) {
    log("the copy runs and is watched");
    return 0;
  }
  log("the copy does not run");
  return report(place) || 1;
}

/** Names of the helpers in the bundle, and whether each runs. */
function helpers(place: Place): string[] {
  const own = inCopy(processes(), place.app);
  return ["Contents/Helpers", "Contents/Frameworks"].flatMap((folder) => {
    const path = join(place.app, folder);
    const apps = existsSync(path) ? readdirSync(path).filter((name) => name.endsWith(".app")) : [];
    return apps.sort().map((name) => {
      const runs = own.some((each) => each.path.startsWith(`${join(path, name)}/`));
      return `${name.slice(0, -4)}: ${runs ? "runs" : "does not run"}`;
    });
  });
}

function report(place: Place): number {
  const now = readWatch(place);
  const running = inCopy(processes(), place.app).length;
  const isWatched = isLooking(now);
  const hasDied = now !== undefined && !isWatched && (now.state === "waiting" || now.state === "running");
  log(`the copy: ${running ? "runs" : "does not run"}`);
  for (const line of running ? helpers(place) : []) log(line);
  log(`the watcher: ${now ? `${now.state}, ${now.looks} looks` : "never ran"}${now?.reason ? `, STOPPED BECAUSE ${now.reason}` : ""}`);
  if (hasDied) log("THE WATCHER DIED, which ends the copy");
  if (running && !isWatched) log("NOBODY WATCHES THE COPY");
  for (const fact of summarize(readLogs(join(place.run, "logs")), "").facts.slice(0, 2)) log(fact);
  for (const line of launchSaid(place).split("\n")) if (/^(note|error|notice|launcher)\b/.test(line)) log(line);
  const status = join(place.root, "status.json");
  if (existsSync(status)) for (const line of describeStatus(JSON.parse(readFileSync(status, "utf8")))) log(line);
  return now?.reason || hasDied || (running && !isWatched) ? 1 : 0;
}

async function handover(place: Place): Promise<number> {
  const before = mains(processes(), place);
  const since = readWatch(place)?.since;
  if (!before.length || !since) throw new Refusal("the copy does not run");
  if (!isLooking(readWatch(place))) throw new Refusal("nobody watches the copy");
  await Bun.sleep(Math.max(0, since + READY_MS - Date.now()));
  const result = Bun.spawnSync(lyracord(place, []), { env: environment(place), stdin: "ignore", timeout: 60_000 });
  const said = result.stderr.toString();
  const same = JSON.stringify(mains(processes(), place)) === JSON.stringify(before);
  const accepted = result.exitCode === 0 && /gets this start/.test(said) && !/was not started/.test(said);
  log(`the same copy runs: ${same ? "yes" : "NO"}; the start was ${accepted ? "handed over" : `NOT handed over (exit ${result.exitCode})`}`);
  return same && accepted ? 0 : 1;
}

function resign(place: Place): number {
  const path = join(place.root, "lib/liblyracordguard.dylib");
  const bytes = readFileSync(path);
  const mark = bytes.indexOf("lyracord-guard:") + "lyracord-guard:".length;
  if (!/^[\da-f]$/.test(String.fromCharCode(bytes[mark] ?? 0))) throw new Error("the guard has no mark");
  bytes[mark] = bytes[mark] === 0x30 ? 0x31 : 0x30;
  writeFileSync(path, bytes);
  log("the next launch makes a copy with another signature");
  return 0;
}

/** Ends the copy first and asks nobody for it. Then those who watch, who would otherwise wait for another start. */
async function end(place: Place): Promise<number> {
  lock(place);
  const code = await stop(everything(place), log);
  const watcher = readWatch(place);
  if (watcher && isLooking(watcher)) process.kill(watcher.pid, "SIGTERM");
  if (await until(() => !isBeingWatched(place), 20_000)) return code;
  log("PROBLEM a watcher does not end, or watchdog.json is damaged: delete that file");
  return 1;
}

const AROUND = ["Preferences", "HTTPStorages", "Caches", "WebKit", "Saved Application State", "Application Support", "LaunchAgents"];
const LINKS = `ObjC.import("AppKit"); const app = $.NSWorkspace.sharedWorkspace.URLForApplicationToOpenURL($.NSURL.URLWithString("discord://lyracord")); app.isNil() ? "" : ObjC.unwrap(app.path)`;
function surroundings(): Surroundings {
  const names = (folder: string) => (existsSync(folder) ? readdirSync(folder) : []);
  const library = join(homedir(), "Library");
  return {
    crashes: countCrashes(names(join(library, "Logs/DiagnosticReports"))),
    entries: { Applications: names("/Applications"), ...Object.fromEntries(AROUND.map((name) => [name, names(join(library, name))])) },
    links: tool(["/usr/bin/osascript", "-l", "JavaScript", "-e", LINKS]).out.trim(),
  };
}

function prepare(place: Place, profile = ""): number {
  if (profile !== "debug" && profile !== "release") throw new UsageError("prepare needs debug or release");
  const built = join(process.env["CARGO_TARGET_DIR"] ?? "", profile);
  // The library starts only the helper whose hash is in it, and several builds can lie here.
  const library = readFileSync(join(built, "liblyracord.dylib"));
  if (readFileSync(join(built, "liblyracordguard.dylib")).includes("qa.keychain-db")) throw new Refusal("the guard was built for tests and would not use the user's keychain");
  const sha256 = (path: string) => new Bun.CryptoHasher("sha256").update(readFileSync(join(built, path))).digest();
  const compilers = new Bun.Glob("build/lyracord-wasm/*/out/lyracord-wasm-compiler").scanSync({ cwd: built });
  // A release build takes the hash apart. There only a single helper is known to belong to the library.
  const [only, ...others] = [...compilers];
  const compiler = others.length || !only ? [only, ...others].find((path) => path && library.includes(sha256(path))) : only;
  if (!compiler) throw new Refusal("it is not known which compile helper belongs to the library: remove the build folder and build once");
  const files = { "bin/lyracord": "lyracord", "lib/liblyracord.dylib": "liblyracord.dylib", "lib/liblyracordguard.dylib": "liblyracordguard.dylib", "libexec/lyracord-wasm-compiler": compiler };
  for (const [to, from] of Object.entries(files)) {
    mkdirSync(join(place.root, to, ".."), { recursive: true });
    copyFileSync(join(built, from), join(place.root, to));
    chmodSync(join(place.root, to), 0o700);
  }
  log("prepared; the store is filled with phoenix-store");
  return 0;
}

/** The only way to a step: refuses before anything else is looked at, and uses the value up right before the step. */
async function agreed(place: Place, step: string, [flag, value, ...words]: readonly string[]): Promise<number> {
  if (flag !== "--go-ahead" || !value) throw new Refusal(`${step} needs --go-ahead <value>: run plan ${step}, ask the user, then pass it`);
  checkGoAhead(value, step, () => visitIdentity(place, words));
  if (step !== "handover") await refuseWhileRunning(place);
  useGoAhead(value, place);
  switch (step) {
    case "launch":
      return startWatcher(place, lyracord(place, words));
    case "dock":
      log("when the command says so, the user clicks the icon in the Dock");
      return startWatcher(place);
    case "handover":
      return handover(place);
    default:
      return resign(place);
  }
}

async function main([command = "", ...args]: readonly string[]): Promise<number> {
  const place = visitPlace();
  const before = join(place.root, "visit-before.json");
  if (STEPS.includes(command)) return agreed(place, command, args);
  switch (command) {
    case "prepare":
      return prepare(place, args[0]);
    case "before": {
      const now = surroundings();
      replace(before, JSON.stringify(now));
      log(`crash reports: ${JSON.stringify(ownCrashes(now.crashes))}`);
      return 0;
    }
    case "plan": {
      const [step = "", ...words] = args;
      if (!STEPS.includes(step)) throw new UsageError(`plan needs one of ${STEPS.join(", ")}`);
      log(`${[step, ...words].join(" ")}: ask the user first. Valid for 30 minutes and once, and not a consent:`);
      log(goAhead(step, visitIdentity(place, words)));
      return 0;
    }
    case "status":
      return report(place);
    case "records":
      for (const name of recordNames(tool(["/usr/bin/security", "dump-keychain"]).out)) log(name);
      return 0;
    case "stop":
      return end(place);
    case "after": {
      const lines = changes(JSON.parse(readFileSync(before, "utf8")), surroundings());
      for (const line of lines.length ? lines : ["nothing is new"]) log(line);
      // It holds the names of the user's files.
      rmSync(before);
      return 0;
    }
    // Started by a step only.
    case "watch":
      return watch(place, args, log);
    // Started by the watcher only.
    case "watchdog": {
      const [name, pid = "", started = "", seconds = ""] = args;
      if (name !== place.name || !Number(pid) || !started || !Number(seconds)) throw new UsageError("watchdog is started by the watcher");
      return watchTheWatcher({ ...place, ...everything(place) }, { pid: Number(pid), started }, Number(seconds), log, looksLately(place));
    }
    default:
      throw new UsageError(`unknown command ${JSON.stringify(command)}`);
  }
}

try {
  process.exitCode = await main(process.argv.slice(2));
} catch (error) {
  // no-excuse-ok: catch - the process boundary turns expected errors into exit codes.
  if (error instanceof UsageError) {
    console.error(`mac-visit.ts: ${error.message}\n${USAGE}`);
    process.exitCode = 2;
  } else if (error instanceof Refusal) {
    console.error(`mac-visit.ts: ${error.message}`);
    process.exitCode = 3;
  } else {
    throw error;
  }
}

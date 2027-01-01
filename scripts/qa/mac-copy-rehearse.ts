// Rehearses start, watch and stop on the Mac with a harmless program in place of the copy.
import { existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { folders } from "./mac-copy-bundle.ts";
import { goAhead, identityOf } from "./mac-copy-consent.ts";
import { buildStandIn, STAND_IN_RESOURCE } from "./mac-copy-sandbox.ts";
import { inCopy, processes, startedAt } from "./mac-copy-processes.ts";
import { PROFILE, session, start } from "./mac-copy-session.ts";
import { realRoots } from "./mac-copy-watch.ts";
import { Refusal } from "./mac-lib.ts";
import { qaPath } from "./mac-output.ts";

const STAND_IN = "phoenix-rehearsal";
const COMMAND = join(import.meta.dir, "mac-copy.ts");

/** One long session in a process of its own, so that the rehearsal can kill it. */
export const rehearsedSession = (log: (line: string) => void) => session("A", folders(STAND_IN), realRoots(), 60, log);

async function until(condition: () => boolean, seconds: number): Promise<boolean> {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await Bun.sleep(200)) if (condition()) return true;
  return condition();
}

export async function rehearse(log: (line: string) => void): Promise<number> {
  const copy = folders(STAND_IN);
  let failures = 0;
  const check = (what: string, pass: boolean) => {
    if (!pass) failures += 1;
    log(`${pass ? "PASS" : "FAIL"} ${what}`);
  };
  const running = () => inCopy(processes(), copy.app).length;
  const locked = () => (statSync(copy.main).mode & 0o111) === 0;
  const quiet = () => {};
  const background = () =>
    Bun.spawn([process.execPath, COMMAND, "rehearse-session"], { stdin: "ignore", stdout: "ignore", stderr: "ignore" });
  const clean = async () => {
    for (const { pid } of inCopy(processes(), copy.app)) process.kill(pid, "SIGKILL");
    await until(() => !running(), 5);
  };

  mkdirSync(qaPath(copy.name, "absent"), { mode: 0o700 });
  try {
    buildStandIn(copy);
    // A second program with a copied name but another path must survive the stop.
    const outsider = Bun.spawn(["/bin/bash", "-c", 'exec -a "$1" /bin/sleep 120', "x", copy.main]);
    check("a quiet session ends without a finding", (await session("A", copy, realRoots(), 5, quiet)) === 0);
    check("afterwards nothing runs and the program is locked", !running() && locked());
    check("a program outside with the same shown name survived", outsider.exitCode === null && outsider.signalCode === null);
    outsider.kill();
    check("a forbidden open file ends the session", (await session("A", copy, { ...realRoots(), regular: copy.run }, 5, quiet)) === 1);

    const crashing = session("A", copy, realRoots(), 10, quiet);
    await until(() => running() > 0, 10);
    const victim = inCopy(processes(), copy.app).find(({ parent }) => parent === process.pid);
    if (victim) process.kill(victim.pid, "SIGKILL");
    check("a crash is reported", victim !== undefined && (await crashing) === 1);

    const first = background();
    check("a session in another process starts", await until(() => running() > 0, 15));
    const second = await session("A", copy, realRoots(), 3, quiet).catch((error: unknown) => error);
    check("a second session is refused", second instanceof Refusal && running() > 0);
    first.kill("SIGKILL");
    await until(() => !running(), 15);
    await clean();

    for (const signal of ["SIGTERM", "SIGINT", "SIGHUP", "SIGKILL"] as const) {
      const script = background();
      const started = await until(() => running() > 0, 15);
      script.kill(signal);
      await script.exited;
      const ended = await until(() => !running() && locked(), 15);
      check(`after ${signal} to the script nothing runs and the program is locked`, started && ended);
      await clean();
    }

    // A record of a watchdog that runs for another session: this one cannot get its own.
    writeFileSync(join(copy.root, "watchdog.json"), JSON.stringify({ pid: process.pid, started: startedAt(process.pid), script: 1 }), { mode: 0o600 });
    const unwatched = await session("A", copy, realRoots(), 3, quiet).catch((error: unknown) => error);
    check("without a watchdog the program is never started or unlocked", unwatched instanceof Refusal && !running() && locked());
    rmSync(join(copy.root, "watchdog.json"));

    writeFileSync(join(copy.root, "watchdog.json"), "", { mode: 0o600 });
    const damaged = await session("A", copy, realRoots(), 3, quiet).catch((error: unknown) => error);
    check("a damaged watchdog record is refused by name", damaged instanceof Refusal && damaged.message.includes("watchdog.json") && !running() && locked());
    rmSync(join(copy.root, "watchdog.json"));

    // The real start path, as for the copy itself.
    const attempt = (value: string) => start("A", value, copy, 3, quiet).catch((error: unknown) => error);
    const value = goAhead("A", identityOf(copy, PROFILE));
    check("the first use of a go-ahead value runs", (await attempt(value)) === 0);
    check("the same value is refused", (await attempt(value)) instanceof Refusal && !running() && locked());
    const unused = goAhead("A", identityOf(copy, PROFILE));
    writeFileSync(join(copy.app, STAND_IN_RESOURCE), "b");
    check("an unused value is refused after one resource byte changed", (await attempt(unused)) instanceof Refusal && !running() && locked());

    const watched = background();
    const started = await until(() => running() > 0, 15);
    const file = join(copy.root, "watchdog.json");
    if (existsSync(file)) process.kill(JSON.parse(readFileSync(file, "utf8")).pid, "SIGKILL");
    const ended = existsSync(file) && (await until(() => !running() && locked(), 15));
    check("when the watchdog is killed the script stops the copy", started && ended);
    watched.kill("SIGKILL");
    await until(() => !running(), 15);
    await clean();
    log(`${failures} failures`);
    return failures === 0 ? 0 : 1;
  } finally {
    await clean();
    rmSync(qaPath(copy.name, "directory"), { recursive: true });
  }
}

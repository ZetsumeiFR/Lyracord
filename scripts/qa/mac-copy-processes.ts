// Finds and stops the programs of the managed copy by what the kernel says about them. Runs on the Mac.
import { dlopen, ptr } from "bun:ffi";
import { type Folders, tool } from "./mac-copy-bundle.ts";

/** Whoever watches a copy must not wait for a tool that hangs: it then fails, and the copy is ended. */
const QUICK_MS = 10_000;

export type Process = { readonly pid: number; readonly parent: number; readonly path: string };

/** The process whose name and permissions macOS uses when `pid` needs one. This function is not public: tests only. */
export function responsibleFor(pids: readonly number[]): number[] {
  const { symbols, close } = dlopen("/usr/lib/libSystem.B.dylib", {
    responsibility_get_pid_responsible_for_pid: { args: ["i32"], returns: "i32" },
  });
  try {
    return pids.map((pid) => symbols.responsibility_get_pid_responsible_for_pid(pid));
  } finally {
    close();
  }
}

/** Asks the kernel for each program's real path: the name shown by ps can be chosen by the program. */
export function processes(): Process[] {
  const { symbols, close } = dlopen("/usr/lib/libSystem.B.dylib", {
    proc_pidpath: { args: ["i32", "ptr", "u32"], returns: "i32" },
  });
  try {
    const buffer = Buffer.alloc(4096);
    return tool(["/bin/ps", "-axo", "pid=,ppid="], [0], QUICK_MS).out.trim().split("\n").flatMap((line) => {
      const [pid = 0, parent = 0] = line.trim().split(/\s+/).map(Number);
      const length = symbols.proc_pidpath(pid, ptr(buffer), buffer.length);
      return length > 0 ? [{ pid, parent, path: buffer.toString("utf8", 0, length) }] : [];
    });
  } finally {
    close();
  }
}

export const inCopy = (list: readonly Process[], app: string) => list.filter(({ path }) => path.startsWith(`${app}/`));

/** Children of the copy that run a program from anywhere else. */
export function strangers(list: readonly Process[], app: string): Process[] {
  const own = new Set(inCopy(list, app).map(({ pid }) => pid));
  return list.filter(({ parent, path }) => own.has(parent) && !path.startsWith(`${app}/`));
}

/**
 * Starts a program that outlives this one. The shell ends at once. What it leaves behind has a session of its own and is
 * nobody's child, so a signal to this script, its group or its process tree does not reach it.
 */
export function leaveRunning(log: string, argv: readonly string[], env: NodeJS.ProcessEnv = process.env): void {
  Bun.spawn(["/bin/sh", "-c", '"$@" </dev/null >>"$0" 2>&1 &', log, ...argv], { detached: true, env, stdio: ["ignore", "ignore", "ignore"] });
}

/** When a process started, or nothing when it has ended. Tells a process from a later one with the same number. */
export const startedAt = (pid: number) => tool(["/usr/bin/env", "LC_ALL=C", "/bin/ps", "-o", "lstart=", "-p", String(pid)], [0, 1], QUICK_MS).out.trim();

/** TERM, then KILL for what is left after ten seconds. Only programs inside the copy, checked right before each signal. */
export async function stop({ app }: Pick<Folders, "app">, log: (line: string) => void): Promise<number> {
  for (const signal of ["SIGTERM", "SIGKILL"] as const) {
    const targets = inCopy(processes(), app);
    for (const { pid, path } of targets) {
      if (!inCopy(processes(), app).some((each) => each.pid === pid)) continue;
      log(`${signal} ${pid} ${path.slice(app.length + 1)}`);
      try {
        process.kill(pid, signal);
      } catch (error) {
        // It ended between the check and the signal, which is what was wanted.
        if (!(error instanceof Error && "code" in error && error.code === "ESRCH")) throw error;
      }
    }
    for (const end = Date.now() + 10_000; Date.now() < end && inCopy(processes(), app).length; ) await Bun.sleep(200);
    if (!inCopy(processes(), app).length) {
      log("no process of the copy is left");
      return 0;
    }
  }
  log("PROBLEM a process of the copy is still running");
  return 1;
}

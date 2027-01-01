// Pure parts of the MacBook QA script: parsing, path checks and result rules.

export class UsageError extends Error {
  override readonly name = "UsageError";
}

export class Refusal extends Error {
  override readonly name = "Refusal";
}

export const USAGE = `usage: bun scripts/qa/mac.ts <command>
  sync <todo>                 send the tracked files to ~/lyracord-qa/<todo> (digits, or F and digits)
  test <cargo test args>      sync again, then run cargo test there
  exec <program> [args]       run a program in the synced folder, without a shell
  identify                    show the frontmost managed copy's pid:start-ms
  shot --go-ahead <pid:start-ms> <local file.png> x,y,width,height|sign-in [more masks ...]
  input --go-ahead <pid:start-ms> text <string>
  input --go-ahead <pid:start-ms> key <code> [command|shift|option|control ...]
  input --go-ahead <pid:start-ms> click <x> <y>
  baseline [name]             record the regular Discord, or compare with the recorded one
Ask for permission before each session; identify does not grant consent.`;
export type Mask = readonly [number, number, number, number];

export type InputAction =
  | { readonly kind: "text"; readonly text: string }
  | { readonly kind: "key"; readonly code: number; readonly modifiers: readonly string[] }
  | { readonly kind: "click"; readonly x: number; readonly y: number };

export type Command =
  | { readonly kind: "sync"; readonly todo: string }
  | { readonly kind: "test"; readonly args: readonly string[] }
  | { readonly kind: "exec"; readonly args: readonly string[] }
  | { readonly kind: "identify" }
  | { readonly kind: "shot"; readonly session: string; readonly file: string; readonly masks: readonly Mask[]; readonly signIn: boolean }
  | { readonly kind: "input"; readonly session: string; readonly action: InputAction }
  | { readonly kind: "baseline"; readonly name: string };

const MODIFIERS = ["command", "shift", "option", "control"];

export function parseTodo(value: string | undefined): string {
  if (value === undefined || !/^F?[1-9]\d?$/.test(value)) {
    throw new UsageError(`not a todo folder: ${JSON.stringify(value ?? "")}`);
  }
  return value;
}

function integer(value: string | undefined, what: string): number {
  if (value === undefined || !/^\d{1,7}$/.test(value)) {
    throw new UsageError(`${what} must be a whole number, got ${JSON.stringify(value ?? "")}`);
  }
  return Number(value);
}

function parseInput([kind, ...args]: readonly string[]): InputAction {
  switch (kind) {
    case "text": {
      const [text] = args;
      if (args.length !== 1 || text === undefined) throw new UsageError("input text takes one string");
      return { kind, text };
    }
    case "key": {
      const [code, ...modifiers] = args;
      const unknown = modifiers.find((name) => !MODIFIERS.includes(name));
      if (unknown !== undefined) throw new UsageError(`unknown modifier ${JSON.stringify(unknown)}`);
      return { kind, code: integer(code, "key code"), modifiers };
    }
    case "click": {
      const [x, y] = args;
      if (args.length !== 2) throw new UsageError("input click takes x and y");
      return { kind, x: integer(x, "x"), y: integer(y, "y") };
    }
    default:
      throw new UsageError(`unknown input kind ${JSON.stringify(kind ?? "")}`);
  }
}

export function parseCommand([kind, ...args]: readonly string[]): Command {
  switch (kind) {
    case "sync":
      if (args.length !== 1) throw new UsageError("sync takes one todo number");
      return { kind, todo: parseTodo(args[0]) };
    case "test":
      return { kind, args };
    case "exec":
      if (args.length === 0) throw new UsageError("exec needs a program");
      return { kind, args };
    case "identify":
      if (args.length) throw new UsageError("identify takes no arguments");
      return { kind };
    case "shot":
    case "input": {
      const [approval, session, ...action] = args;
      if (approval !== "--go-ahead" || !session || !/^[1-9]\d{0,6}:[1-9]\d{12}$/.test(session)) {
        throw new UsageError("explicit --go-ahead pid:start-ms required");
      }
      if (kind === "input") return { kind, session, action: parseInput(action) };
      const [file, ...rectangles] = action;
      if (!file?.endsWith(".png") || !rectangles.length) throw new UsageError("shot needs a .png file and masks");
      const masks = rectangles.filter((value) => value !== "sign-in").map((value): Mask => {
        const [x, y, width, height, ...extra] = value.split(",");
        if (extra.length || !Number(width) || !Number(height)) throw new UsageError("expected x,y,width,height");
        return [integer(x, "x"), integer(y, "y"), integer(width, "width"), integer(height, "height")];
      });
      return { kind, session, file, masks, signIn: rectangles.includes("sign-in") };
    }
    case "baseline": {
      const [name = "default"] = args;
      if (args.length > 1 || !/^[A-Za-z0-9][A-Za-z0-9_-]*$/.test(name)) {
        throw new UsageError("baseline takes one name made of letters, digits, - and _");
      }
      return { kind, name };
    }
    default:
      throw new UsageError(`unknown command ${JSON.stringify(kind ?? "")}`);
  }
}

/** argv for a bash script whose values arrive as positional parameters, so none is ever parsed as code. */
export function remoteBash(script: string, args: readonly string[]): string[] {
  return ["/bin/bash", "-c", script, "mac.ts", ...args];
}

export type ExecResult = {
  readonly exitCode: number | undefined;
  readonly signal?: unknown;
  readonly timedOut: boolean;
  readonly stdout: string;
  readonly stderr: string;
  readonly truncated?: boolean;
};

export function exitStatus(result: ExecResult): number {
  if (result.timedOut) return 124;
  if (result.signal !== undefined) return 1;
  return result.exitCode ?? 1;
}

export type Health = { readonly loadPerCore: number; readonly freeMemoryPercent: number; readonly freeDiskGiB: number };

/** Reads `sysctl -n vm.loadavg hw.ncpu; memory_pressure -Q | tail -1; df -Pk | tail -1`. */
export function parseHealth(text: string): Health {
  const [load = "", cores = "", memory = "", disk = ""] = text.trim().split("\n");
  const health = {
    loadPerCore: Number(load.split(/\s+/)[1]) / Number(cores),
    freeMemoryPercent: Number(/(\d+)%/.exec(memory)?.[1]),
    freeDiskGiB: Number(disk.trim().split(/\s+/)[3]) / 1024 / 1024,
  };
  if (!Object.values(health).every(Number.isFinite)) throw new Error(`unreadable health report: ${text}`);
  return health;
}

export function healthProblem({ loadPerCore, freeMemoryPercent, freeDiskGiB }: Health): string | null {
  if (loadPerCore > 1) return `load per core is ${loadPerCore.toFixed(2)}`;
  if (freeMemoryPercent < 15) return `only ${freeMemoryPercent}% of memory is free`;
  if (freeDiskGiB < 10) return `only ${freeDiskGiB.toFixed(1)} GiB of disk is free`;
  return null;
}

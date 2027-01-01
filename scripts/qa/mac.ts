#!/usr/bin/env bun
// QA on the MacBook through Doriterm. Usage notes: docs/qa-mac.md.
import { mkdirSync, realpathSync } from "node:fs";
import { homedir, hostname } from "node:os";
import { join, resolve } from "node:path";
import {
  baseline,
  type ExecOptions,
  type Folder,
  identify,
  type Remote,
  runInFolder,
  sendInput,
  syncFolder,
  type Target,
  takeShot,
  trackedArchive,
} from "./mac-actions.ts";
import {
  type Command,
  type ExecResult,
  exitStatus,
  healthProblem,
  parseCommand,
  parseHealth,
  parseTodo,
  Refusal,
  remoteBash,
  USAGE,
  UsageError,
} from "./mac-lib.ts";
import { HEALTH } from "./mac-scripts.ts";

const REPO = realpathSync(resolve(import.meta.dir, "../.."));
/** This checkout on this machine: it owns the folders it syncs, and remembers which one. */
const CHECKOUT = new Bun.CryptoHasher("sha256").update(`${hostname()}\n${REPO}`).digest("hex").slice(0, 32);
const TODO_FILE = join(homedir(), ".cache/lyracord/qa-mac", CHECKOUT);
const DESIGNATED = "~/lyracord-qa/phoenix/Discord.app/Contents/MacOS/Discord";
const REGULAR_DISCORD = "/Applications/Discord.app";

/** The part of the Doriterm SDK used here; it is loaded from the user's skill folder, outside this repository. */
type Doriterm = AsyncDisposable & {
  readonly machines: {
    get(name: string): Promise<{
      exec(argv: string[], options: ExecOptions): Promise<ExecResult>;
      readonly files: { readBytes(path: string): Promise<Uint8Array> };
    }>;
  };
};

async function bounded<T>(work: Promise<T>, seconds: number, what: string): Promise<T> {
  let timer: Timer | undefined;
  const limit = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error(`${what} did not answer within ${seconds} s`)), seconds * 1000);
  });
  try {
    return await Promise.race([work, limit]);
  } finally {
    clearTimeout(timer);
  }
}

async function syncedFolder(): Promise<Folder> {
  const file = Bun.file(TODO_FILE);
  if (!(await file.exists())) throw new UsageError("nothing synced from this checkout yet: run sync <todo> first");
  return { todo: parseTodo((await file.text()).trim()), checkout: CHECKOUT };
}

function target(session: string): Target {
  return { session, designated: process.env["LYRACORD_COPY"] ?? DESIGNATED };
}

// Reject unsafe local inputs before connecting to Doriterm, including on an automatic test sync.
async function prepare(command: Command) {
  if (command.kind === "sync" || command.kind === "test") return { ...command, archive: await trackedArchive(REPO) };
  return command;
}

async function perform(command: Awaited<ReturnType<typeof prepare>>, remote: Remote): Promise<number> {
  switch (command.kind) {
    case "sync": {
      console.log(await syncFolder(remote, command.archive, { todo: command.todo, checkout: CHECKOUT }));
      await Bun.write(TODO_FILE, command.todo);
      return 0;
    }
    case "test":
    case "exec": {
      const folder = await syncedFolder();
      // test syncs again so that it can never pass on older files.
      if (command.kind === "test") console.error(await syncFolder(remote, command.archive, folder));
      const argv = command.kind === "test" ? ["cargo", "test", ...command.args] : command.args;
      const result = await runInFolder(remote, folder, argv);
      process.stdout.write(result.stdout);
      process.stderr.write(result.stderr);
      if (result.truncated) console.error("mac.ts: the output was cut at the SDK's limit");
      if (result.timedOut) console.error("mac.ts: the remote command timed out and was ended");
      return exitStatus(result);
    }
    case "identify":
      console.log(await identify(remote, target("")));
      return 0;
    case "shot": {
      const bytes = await takeShot(remote, target(command.session), command.masks, command.signIn);
      mkdirSync(resolve(command.file, ".."), { recursive: true });
      await Bun.write(command.file, bytes);
      console.log(`saved ${command.file}`);
      return 0;
    }
    case "input":
      await sendInput(remote, target(command.session), command.action);
      console.log("sent");
      return 0;
    case "baseline": {
      const { code, lines } = await baseline(remote, command.name, { regular: REGULAR_DISCORD });
      console.log(lines.join("\n"));
      return code;
    }
    default: {
      const unreachable: never = command;
      throw new Error(`unhandled command ${JSON.stringify(unreachable)}`);
    }
  }
}

async function main(argv: readonly string[]): Promise<number> {
  const command = await prepare(parseCommand(argv));
  const { connect }: { connect: () => Doriterm } = await import(`${homedir()}/.agents/skills/doriterm/scripts/sdk.ts`);
  await using client = connect();
  const machine = process.env["LYRACORD_MAC"] ?? "macbook-air";
  const box = await bounded(client.machines.get(machine), 30, `looking up ${machine}`);
  const remote: Remote = {
    exec: (args, options) => bounded(box.exec([...args], options), options.timeoutSeconds + 30, machine),
    read: (path) => bounded(box.files.readBytes(path), 120, `reading from ${machine}`),
  };
  // This is someone's own Mac: look before adding work to it.
  const health = await remote.exec(remoteBash(HEALTH, []), { timeoutSeconds: 60 });
  if (health.exitCode !== 0) throw new Error(`cannot read the load of ${machine}: ${health.stderr.trim()}`);
  const problem = healthProblem(parseHealth(health.stdout));
  if (problem !== null) {
    console.error(`mac.ts: ${machine} is busy (${problem}); wait and run again`);
    return 75;
  }
  return perform(command, remote);
}

try {
  process.exitCode = await main(process.argv.slice(2));
} catch (error) {
  // no-excuse-ok: catch - the process boundary turns expected errors into exit codes.
  if (error instanceof UsageError) {
    console.error(`mac.ts: ${error.message}\n${USAGE}`);
    process.exitCode = 2;
  } else if (error instanceof Refusal) {
    console.error(`mac.ts: ${error.message}`);
    process.exitCode = 3;
  } else {
    throw error;
  }
}

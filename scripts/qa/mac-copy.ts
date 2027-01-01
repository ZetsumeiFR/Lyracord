#!/usr/bin/env bun
// The managed Phoenix copy on the Mac. Run it there: bun scripts/qa/mac.ts exec bun scripts/qa/mac-copy.ts <command>.
import { join } from "node:path";
import { environment, folders, inspect, lock, prepare, resign } from "./mac-copy-bundle.ts";
import { goAhead, identityOf } from "./mac-copy-consent.ts";
import { inCopy, processes, stop } from "./mac-copy-processes.ts";
import { rehearse, rehearsedSession } from "./mac-copy-rehearse.ts";
import { testSandbox } from "./mac-copy-sandbox.ts";
import { parseLetter, PROFILE, start, STARTS, startCommand, wipe } from "./mac-copy-session.ts";
import { realRoots } from "./mac-copy-watch.ts";
import { watch } from "./mac-copy-watchdog.ts";
import { Refusal, UsageError } from "./mac-lib.ts";

const USAGE = `usage: mac-copy.ts <command>
  prepare <package sha256>   download, verify, rename and sign the copy in ~/lyracord-qa/phoenix
  inspect                    prove that nothing of Discord's identity is left in it
  sandbox-test [--open-app]  test the sandbox with own programs and stand-in folders
  rehearse                   start, watch and stop a harmless program in place of the copy
  resign                     change one byte of the copy and sign it again, for start D
  wipe                       delete everything the copy stored
  plan <A-D>                 print the start command and its go-ahead value; starts nothing
  start <A-D> --go-ahead <value>
  stop                       stop the copy, by the real path of its programs`;

const log = (line: string) => console.log(line);
const quote = (word: string) => (/^[\w@%+=:,./-]+$/.test(word) ? word : `'${word.replaceAll("'", "'\\''")}'`);

async function main([command, ...args]: string[]): Promise<number> {
  const copy = folders("phoenix");
  switch (command) {
    case "prepare": {
      const [hash = ""] = args;
      if (!/^[\da-f]{64}$/.test(hash)) throw new UsageError("prepare needs the package hash that the store verified");
      await prepare(hash, copy, log);
      return inspect(copy, log);
    }
    case "inspect":
      return inspect(copy, log);
    case "resign":
      if (inCopy(processes(), copy.app).length) throw new Refusal("the copy is running");
      resign(copy);
      lock(copy);
      return inspect(copy, log);
    case "wipe":
      wipe(copy);
      return 0;
    case "sandbox-test":
      return testSandbox(join(process.env["TMPDIR"] ?? "", "sandbox-test"), args[0] === "--open-app", log);
    case "rehearse":
      return rehearse(log);
    case "rehearse-session":
      return rehearsedSession(log);
    case "plan": {
      const letter = parseLetter(args[0]);
      const env = Object.entries(environment(copy)).map(([key, value]) => `${key}=${quote(value)}`);
      log([...env, join(copy.root, "starter"), ...startCommand(letter, copy, realRoots()).map(quote)].join(" "));
      log(`ends after ${STARTS[letter].seconds} s; go-ahead value, valid for 30 minutes, not a consent: ${goAhead(letter, identityOf(copy, PROFILE))}`);
      return 0;
    }
    case "start": {
      const letter = parseLetter(args[0]);
      const value = args[2];
      if (args[1] !== "--go-ahead" || args.length !== 3 || !value) throw new Refusal(`start ${letter} needs --go-ahead <value>`);
      return start(letter, value, copy, STARTS[letter].seconds, log);
    }
    case "stop": {
      lock(copy);
      return stop(copy, log);
    }
    // Started by a session only: watches that session's process and stops and locks the copy after it.
    case "watchdog": {
      const [name = "", pid = "", started = "", seconds = ""] = args;
      if (!/^phoenix(-rehearsal)?$/.test(name) || !Number(pid) || !started || !Number(seconds)) throw new UsageError("watchdog is started by a session");
      return watch(folders(name), { pid: Number(pid), started }, Number(seconds), log);
    }
    default:
      throw new UsageError(`unknown command ${JSON.stringify(command ?? "")}`);
  }
}

try {
  process.exitCode = await main(process.argv.slice(2));
} catch (error) {
  // no-excuse-ok: catch - the process boundary turns expected errors into exit codes.
  if (error instanceof UsageError) {
    console.error(`mac-copy.ts: ${error.message}\n${USAGE}`);
    process.exitCode = 2;
  } else if (error instanceof Refusal) {
    console.error(`mac-copy.ts: ${error.message}`);
    process.exitCode = 3;
  } else {
    throw error;
  }
}

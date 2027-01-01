import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { folders } from "./mac-copy-bundle.ts";
import { checkGoAhead, goAhead, type Identity } from "./mac-copy-consent.ts";
import { type Letter, parseLetter, startCommand } from "./mac-copy-session.ts";
import { type Observation, verdict } from "./mac-copy-watch.ts";
import { Refusal, UsageError } from "./mac-lib.ts";

const ROOTS = { regular: "/Users/x/Library/Application Support/discord", home: "/Users/x" };

describe("start", () => {
  const now = 1_800_000_000_000;
  const copy: Identity = { signature: "signature", program: "program", sandbox: "sandbox" };
  const value = goAhead("A", copy, now);
  const check = (given: string | undefined, letter: Letter = "A", changed: Partial<Identity> = {}, at = now) => () =>
    checkGoAhead(given, letter, () => ({ ...copy, ...changed }), at);

  test("accepts this session's value for this start and copy", () => {
    expect(check(value, "A", {}, now + 30 * 60_000)).not.toThrow();
  });

  test.each([
    ["no value", check(undefined)],
    ["an invented value", check(`A-${now}-0123456789abcdef`)],
    ["another start", check(value, "B")],
    ["another start with its letter changed", check(value.replace("A", "B"), "B")],
    ["another signature", check(value, "A", { signature: "other" })],
    ["a changed program file", check(value, "A", { program: "other" })],
    ["a changed sandbox", check(value, "A", { sandbox: "other" })],
    ["an old session", check(value, "A", {}, now + 30 * 60_000 + 1)],
    ["a value from the future", check(value, "A", {}, now - 1)],
  ])("refuses %s", (_, attempt) => {
    expect(attempt).toThrow(Refusal);
  });

  test("a value is used once, also when two starts try at the same moment", async () => {
    const home = mkdtempSync(join(tmpdir(), "mac-copy-"));
    try {
      mkdirSync(join(home, "lyracord-qa/phoenix"), { recursive: true });
      const code = `import { useGoAhead } from "${join(import.meta.dir, "mac-copy-consent.ts")}";
        import { folders } from "${join(import.meta.dir, "mac-copy-bundle.ts")}";
        import { Refusal } from "${join(import.meta.dir, "mac-lib.ts")}";
        try { useGoAhead(process.argv[1], folders("phoenix")); } catch (error) { process.exit(error instanceof Refusal ? 3 : 1); }`;
      const use = (given: string) => Bun.spawn([process.execPath, "-e", code, given], { env: { ...process.env, HOME: home } }).exited;
      expect((await Promise.all([use(value), use(value)])).sort()).toEqual([0, 3]);
      expect(await use(value)).toBe(3);
      expect(await use(goAhead("A", copy, now + 1))).toBe(0);
    } finally {
      rmSync(home, { recursive: true });
    }
  });

  test.each([[[]], [["--go-ahead"]], [["--go-ahead", "yes"]], [["--force", value]]])("the command refuses %j before it looks at the copy", (args) => {
    const result = Bun.spawnSync([process.execPath, join(import.meta.dir, "mac-copy.ts"), "start", "A", ...args], { env: { ...process.env, HOME: "/nonexistent" } });
    expect(result.exitCode).toBe(3);
  });

  test("network and permissions open only in the starts that need them", () => {
    const switches = (letter: Letter) => startCommand(letter, folders("phoenix"), ROOTS).filter((word) => /^(NETWORK|PERMISSIONS)=/.test(word)).join(" ");
    expect(switches("A")).toBe("NETWORK=off PERMISSIONS=off");
    expect(switches("B")).toBe("NETWORK=on PERMISSIONS=off");
    expect(switches("C")).toBe("NETWORK=on PERMISSIONS=on");
    expect(switches("D")).toBe("NETWORK=off PERMISSIONS=on");
  });

  test("always runs in the sandbox, without the keychain and never with a second instance allowed", () => {
    const command = startCommand("C", folders("phoenix"), ROOTS);
    expect(command[0]).toBe("/usr/bin/sandbox-exec");
    expect(command).toContain(`REGULAR=${ROOTS.regular}`);
    expect(command.slice(-3)).toEqual([folders("phoenix").main, "--secrets", "file"]);
    expect(() => parseLetter("E")).toThrow(UsageError);
  });
});

describe("what a start keeps", () => {
  const kept = (letter: Letter) => {
    const home = mkdtempSync(join(tmpdir(), "mac-copy-"));
    try {
      const run = join(home, "lyracord-qa/phoenix/run");
      mkdirSync(join(run, "data/logs"), { recursive: true });
      for (const file of ["data/store", "data/device_prefs.json", "data/logs/discord-desktop.log"]) writeFileSync(join(run, file), "old");
      const code = `import { clearForStart } from "${join(import.meta.dir, "mac-copy-session.ts")}";
        import { folders } from "${join(import.meta.dir, "mac-copy-bundle.ts")}"; clearForStart("${letter}", folders("phoenix"));`;
      const result = Bun.spawnSync([process.execPath, "-e", code], { env: { ...process.env, HOME: home } });
      expect(result.exitCode).toBe(0);
      return [...new Bun.Glob("**/*").scanSync(run)];
    } finally {
      rmSync(home, { recursive: true });
    }
  };

  test.each(["A", "B", "C"] as const)("start %s begins empty", (letter) => {
    expect(kept(letter)).toEqual([]);
  });

  test("start D keeps what C stored, but not its log and permission states", () => {
    expect(kept("D")).toEqual(["data/store"]);
  });
});

describe("verdict", () => {
  const quiet: Observation = {
    signal: "",
    watchdogRuns: true,
    ended: "",
    otherResponsible: false,
    passwordDialogs: 0,
    updaterAtWork: false,
    forbiddenFiles: 0,
    foreignPrograms: 0,
    regularRestarted: false,
    surroundingsChanged: false,
    dataFolderUnused: false,
  };

  test("a quiet copy goes on", () => {
    expect(verdict(quiet)).toBe("");
  });

  test.each([
    [{ signal: "SIGTERM" }, "SIGTERM"],
    [{ watchdogRuns: false }, "watchdog"],
    [{ ended: "0" }, "ended by itself"],
    [{ otherResponsible: true }, "part of another program"],
    [{ passwordDialogs: 1 }, "dialog"],
    [{ updaterAtWork: true }, "updater"],
    [{ forbiddenFiles: 2 }, "2 forbidden files"],
    [{ foreignPrograms: 1 }, "outside its folder"],
    [{ regularRestarted: true }, "regular Discord"],
    [{ surroundingsChanged: true }, "/Applications"],
    [{ dataFolderUnused: true }, "data folder"],
  ] satisfies [Partial<Observation>, string][])("%j stops the copy", (seen, reason) => {
    expect(verdict({ ...quiet, ...seen })).toContain(reason);
  });
});

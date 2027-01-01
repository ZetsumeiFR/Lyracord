import { describe, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { type Remote, syncFolder, trackedArchive } from "./mac-actions.ts";
import { exitStatus, healthProblem, parseCommand, parseHealth, remoteBash, UsageError } from "./mac-lib.ts";
import { fakeMac, keychainRecord } from "./mac-fixture.ts";
import { BASELINE, GUARD, HEALTH, KEPT, RUN_IN_FOLDER, SHOT_FILE, SYNC_FOLDER } from "./mac-scripts.ts";

const HOSTILE = ["a b", "it's", '"quoted"', "x; rm -rf /", "$(id)", "`id`", "", "*", "~", "-n", "line\nbreak"];

async function sandbox(run: (dir: string) => Promise<void>): Promise<void> {
  const dir = mkdtempSync(join(tmpdir(), "mac-test-"));
  try {
    await run(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

async function bash(argv: readonly string[], env: Record<string, string>, stdin?: Uint8Array) {
  const child = Bun.spawn([...argv], {
    env: { ...process.env, ...env },
    stdin: stdin ?? "ignore",
    stdout: "pipe",
    stderr: "pipe",
  });
  const [stdout, stderr, exitCode] = await Promise.all([
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
    child.exited,
  ]);
  return { stdout, stderr, exitCode };
}

function fakeTool(dir: string, name: string, body: string): void {
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, name), `#!/bin/bash\n${body}\n`);
  chmodSync(join(dir, name), 0o755);
}

describe("remote arguments", () => {
  test("reach the program verbatim, never interpreted by a shell", async () => {
    const argv = remoteBash('printf "%s\\0" "$@"', HOSTILE);
    const result = await bash(argv, {});
    expect(result.stdout.split("\0").slice(0, -1)).toEqual(HOSTILE);
  });
});

describe("command line", () => {
  test("keeps cargo and exec arguments as separate values", () => {
    expect(parseCommand(["test", "--workspace", "--", "a b"])).toEqual({
      kind: "test",
      args: ["--workspace", "--", "a b"],
    });
    expect(parseCommand(["exec", "ls", "$(id)"])).toEqual({ kind: "exec", args: ["ls", "$(id)"] });
  });

  test.each(["..", "3/../4", "phoenix", "baseline", "target", "-rf", ""])("refuses %p as a todo folder", (todo) => {
    expect(() => parseCommand(["sync", todo])).toThrow(UsageError);
  });

  test.each([
    [["input", "--go-ahead", "7:1700000000000", "key", "a;b"]],
    [["input", "--go-ahead", "7:1700000000000", "click", "1", "$(id)"]],
    [["input", "--go-ahead", "7:1700000000000", "run", "x"]],
    [["input", "42", "text", "x"]],
    [["shot", "42", "x.png"]],
    [["shot", "--go-ahead", "7:1700000000000", "x.png"]],
    [["input", "text", "x"]],
    [["shot", "x.png"]],
    [["baseline", "../x"]],
    [["exec"]],
  ])("refuses %p", (argv) => {
    expect(() => parseCommand(argv)).toThrow(UsageError);
  });
});

describe("remote result", () => {
  test("passes the exit code on and never reports a timeout or signal as success", () => {
    const base = { stdout: "", stderr: "", timedOut: false };
    expect(exitStatus({ ...base, exitCode: 101 })).toBe(101);
    expect(exitStatus({ ...base, exitCode: 0, timedOut: true })).toBe(124);
    expect(exitStatus({ ...base, exitCode: 0, signal: 9 })).toBe(1);
    expect(exitStatus({ ...base, exitCode: undefined })).toBe(1);
  });

  test("a failing cargo run keeps its code through the folder script", () =>
    sandbox(async (home) => {
      mkdirSync(join(home, "lyracord-qa/3"), { recursive: true });
      fakeTool(join(home, ".cargo/bin"), "cargo", 'echo "$CARGO_HOME|$CARGO_TARGET_DIR|$*"; exit 101');
      mkdirSync(join(home, "lyracord-qa/owners"));
      writeFileSync(join(home, "lyracord-qa/owners/3"), "me\n");
      const result = await bash(remoteBash(RUN_IN_FOLDER, ["3", "me", "cargo", "test", "a b"]), { HOME: home });
      expect(result.exitCode).toBe(101);
      expect(result.stdout.trim()).toBe(`${home}/lyracord-qa/cargo-home|${home}/lyracord-qa/target/3|test a b`);
    }));
});

describe("environment", () => {
  const SECRETS = { INVENTED_API_KEY: "invented-secret", INVENTED_OAUTH_TOKEN: "invented-secret", LYRACORD_HOME: "/invented-secret" };
  /** What bash itself adds, and what every script sets. */
  const OWN = ["LC_ALL", "OLDPWD", "PATH", "PWD", "SHLVL", "_"];

  /** The host's environment is only what is given here, never that of whoever runs the tests. */
  async function onHost(argv: readonly string[], home: string, more: Record<string, string>) {
    const env = { HOME: home, USER: "user", PATH: process.env["PATH"] ?? "", TMPDIR: home, ...SECRETS, ...more };
    const child = Bun.spawn([...argv], { env, stdin: "ignore", stdout: "pipe", stderr: "ignore" });
    const [stdout, exitCode] = await Promise.all([new Response(child.stdout).text(), child.exited]);
    return { stdout, exitCode };
  }

  const WAYS = { sync: SYNC_FOLDER, run: RUN_IN_FOLDER, shot: SHOT_FILE, baseline: BASELINE, health: HEALTH, guard: GUARD };
  test.each(Object.keys(WAYS))("no secret of the host reaches the script %p, and everything kept does", (way) =>
    sandbox(async (home) => {
      // Takes the place of the first program that each script starts. Only names are written down, and a mark for a secret.
      const spy = `compgen -e > "$HOME/names"; if env | grep -q invented-secret; then echo leak >> "$HOME/names"; fi`;
      for (const name of ["bun", "sysctl", "osascript"]) fakeTool(join(home, ".bun/bin"), name, spy);
      const script = WAYS[way as keyof typeof WAYS].replaceAll("/usr/bin/osascript", join(home, ".bun/bin/osascript"));
      const kept = Object.fromEntries(KEPT.filter((name) => name !== "HOME").map((name) => [name, "kept"]));
      await onHost(remoteBash(script, []), home, { ...kept, PATH: `${join(home, ".bun/bin")}:${process.env["PATH"]}` });
      const names = readFileSync(join(home, "names"), "utf8").split("\n").filter((name) => name && !OWN.includes(name));
      expect(names.sort()).toEqual([...KEPT].sort());
    }));

  /** A command of `exec`, with a folder that belongs to it. */
  const command = (script: string, more: Record<string, string> = {}) => {
    let result = { stdout: "", exitCode: 0 };
    return sandbox(async (home) => {
      mkdirSync(join(home, "lyracord-qa/3"), { recursive: true });
      mkdirSync(join(home, "lyracord-qa/owners"));
      writeFileSync(join(home, "lyracord-qa/owners/3"), "me\n");
      result = await onHost(remoteBash(RUN_IN_FOLDER, ["3", "me", "bash", "-c", script]), home, more);
    }).then(() => result);
  };

  test("a command gets what is kept and the folders of cargo, and nothing else", async () => {
    const names = await command("compgen -e");
    expect(names.exitCode).toBe(0);
    const added = ["CARGO_HOME", "CARGO_TARGET_DIR", "RUSTUP_AUTO_INSTALL"];
    const allowed = [...KEPT, ...OWN, ...added];
    expect(names.stdout.split("\n").filter((name) => name && !allowed.includes(name))).toEqual([]);
    expect((await command("env | grep -c invented-secret")).stdout.trim()).toBe("0");
  });

  test("the variables of cargo and of the tests arrive", async () => {
    const result = await command('echo "$CARGO_BUILD_JOBS|$LYRACORD_TEST_MACHO"', { CARGO_BUILD_JOBS: "4", LYRACORD_TEST_MACHO: "/a b" });
    expect(result.stdout.trim()).toBe("4|/a b");
  });
});

describe("the regular client's names", () => {
  const attempt = async (argv: string[], file = "", content = "") => {
    let result = { stdout: "", stderr: "", exitCode: 0 };
    await sandbox(async (home) => {
      const folder = join(home, "lyracord-qa/3");
      mkdirSync(join(folder, dirname(file)), { recursive: true });
      if (file) writeFileSync(join(folder, file), content);
      mkdirSync(join(home, "lyracord-qa/owners"));
      writeFileSync(join(home, "lyracord-qa/owners/3"), "me\n");
      result = await bash(remoteBash(RUN_IN_FOLDER, ["3", "me", ...argv]), { HOME: home });
    });
    return result;
  };

  test("no command may use them, and none runs beside tests that do", async () => {
    for (const refused of [
      await attempt(["echo", "codesign -i com.hnc.Discord x"]),
      await attempt(["echo", "ran"], "crates/a/tests/mac/main.rs", '"com.hnc.Discord.helper"'),
      await attempt(["echo", "ran"], "crates/a/examples/b.rs", '"COM.HNC.x"'),
      // macOS files a crash under the name of the program alone.
      await attempt(["/tmp/x/Discord"]),
      await attempt(["cp", "a", "MacOS/Discord"]),
      await attempt(["echo", "ran"], "crates/a/tests/mac/main.rs", "<key>CFBundleExecutable</key><string>Discord</string>"),
      await attempt(["echo", "ran"], "crates/a/tests/mac/main.rs", 'join("MacOS/Discord")'),
    ]) {
      expect(refused.exitCode).toBe(3);
      expect(refused.stdout).toBe("");
      expect(refused.stderr).toContain("name of the regular Discord");
    }
    // The text file that the store needs, and words for people.
    const words = 'join("files/Discord.app/Contents/MacOS/Discord"); // Discord\nsay("It starts with Discord"); label("Discord");';
    expect((await attempt(["echo", "ran"], "crates/a/tests/store.rs", words)).stdout.trim()).toBe("ran");
    // The product has to know the identifier that it replaces.
    const product = await attempt(["echo", "ran"], "crates/a/src/identity.rs", '"com.hnc.Discord"');
    expect(product.stdout.trim()).toBe("ran");
  });
});

describe("health", () => {
  const sample = (load: string, free: number, kib: number) =>
    `{ ${load} 1.00 1.00 }\n10\nSystem-wide memory free percentage: ${free}%\n/dev/d 9 9 ${kib} 1% /\n`;

  test("accepts an idle machine and names what is short otherwise", () => {
    expect(healthProblem(parseHealth(sample("2.20", 72, 400_000_000)))).toBeNull();
    expect(healthProblem(parseHealth(sample("14.00", 72, 400_000_000)))).toContain("load");
    expect(healthProblem(parseHealth(sample("2.20", 5, 400_000_000)))).toContain("memory");
    expect(healthProblem(parseHealth(sample("2.20", 72, 1_000_000)))).toContain("disk");
  });
});

describe("sync", () => {
  test("archives tracked files only, without locally deleted ones", () =>
    sandbox(async (repo) => {
      for (const name of ["kept.txt", "gone.txt", "with space;$(x).txt"]) writeFileSync(join(repo, name), name);
      await Bun.$`git -C ${repo} init -q && git -C ${repo} add -A`.quiet();
      rmSync(join(repo, "gone.txt"));
      writeFileSync(join(repo, "untracked.txt"), "no");
      const archive = await trackedArchive(repo);
      const names = await new Bun.Archive(archive.bytes).files();
      expect([...names.keys()].sort()).toEqual(["kept.txt", "with space;$(x).txt"]);
      expect(archive.untracked).toBe(1);
    }));

  test("a second sync drops deleted files and touches only its own folder", () =>
    sandbox(async (home) => {
      const repo = join(home, "repo");
      mkdirSync(repo);
      writeFileSync(join(repo, "a"), "a");
      writeFileSync(join(repo, "b"), "b");
      await Bun.$`git -C ${repo} init -q && git -C ${repo} add -A`.quiet();
      mkdirSync(join(home, "lyracord-qa/4"), { recursive: true });
      writeFileSync(join(home, "lyracord-qa/4/other"), "other");
      const remote: Remote = {
        exec: async (argv, options) => ({
          ...(await bash(argv, { HOME: home }, options.stdin)),
          timedOut: false,
        }),
        read: async () => new Uint8Array(),
      };
      await syncFolder(remote, await trackedArchive(repo), { todo: "3", checkout: "me" });
      rmSync(join(repo, "b"));
      await syncFolder(remote, await trackedArchive(repo), { todo: "3", checkout: "me" });
      expect(existsSync(join(home, "lyracord-qa/3/a"))).toBe(true);
      expect(existsSync(join(home, "lyracord-qa/3/b"))).toBe(false);
      expect(existsSync(join(home, "lyracord-qa/4/other"))).toBe(true);
    }));
});

describe("keychain listing", () => {
  test("keeps only the exact Discord services and their dates, and never asks for secrets", async () => {
    const mac = fakeMac();
    try {
      const repo = await mac.checkout("metadata");
      mac.regularDiscord();
      const record = (kind: string, service: string) =>
        keychainRecord(service).replace('class: "genp"', `class: "${kind}"`);
      mac.file(
        "keychain",
        [
          record("genp", "discord Safe Storage backup"),
          record("genp", "NotDiscord_Tool"),
          record("genp", "discord Safe Storage"),
          record("genp", "com.discord.libdiscord.storage.integrated"),
          record("inet", "discord Safe Storage"),
        ].join("\n"),
      );
      const result = await mac.run(repo, "baseline");
      expect(result.exitCode).toBe(0);
      const capture = mac.read("lyracord-qa/baseline/default.ref");
      expect(capture.match(/discord Safe Storage/g)).toHaveLength(1);
      expect(capture.match(/20260101000000Z/g)).toHaveLength(2);
      for (const secret of ["account-canary", "NotDiscord", "backup", "label of"]) expect(capture).not.toContain(secret);
    } finally {
      mac.dispose();
    }
  });
});

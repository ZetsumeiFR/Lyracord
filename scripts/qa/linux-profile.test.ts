// The copy of the profile as a way back. Every profile here is invented.
import { afterEach, beforeEach, expect, setDefaultTimeout, test } from "bun:test";
import { chmodSync, existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, readlinkSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type FakeLinux, fakeLinux } from "./linux-fixture.ts";

setDefaultTimeout(120_000);
let qa: FakeLinux;
beforeEach(() => {
  qa = withProfile();
});
afterEach(() => qa.dispose());

const KEYRING = "services/data/keyrings/login.keyring";

function withProfile(): FakeLinux {
  const made = fakeLinux();
  const base = ".cache/lyracord/qa-linux/profile";
  made.file(`${base}/${KEYRING}`, "invented sign-in");
  made.file(`${base}/services/keyring-password`, "invented password");
  made.file(`${base}/client/data/lyracord/discord/store/a name\nin two lines`, "x".repeat(300_000), 0o640);
  made.file(`${base}/client/home/tool`, "#!/bin/sh\n", 0o750);
  mkdirSync(join(made.qa, "profile/client/empty"), { mode: 0o700 });
  symlinkSync("home/tool", join(made.qa, "profile/client/link"));
  const own = ["", "profile", "profile/services", "profile/services/data", "profile/client", "profile/client/data", "profile/client/home"];
  for (const folder of own) chmodSync(join(made.qa, folder), 0o700);
  return made;
}

/** Everything below a folder: kind, mode, time and content. */
function tree(folder: string): string {
  const lines: string[] = [];
  const walk = (path: string) => {
    const found = lstatSync(join(folder, path));
    const kind = found.isSymbolicLink() ? `link ${readlinkSync(join(folder, path))}`
      : found.isDirectory() ? "folder" : `file ${readFileSync(join(folder, path), "latin1")}`;
    lines.push(JSON.stringify([path, kind, found.mode, found.mtimeMs]));
    if (found.isDirectory()) for (const name of readdirSync(join(folder, path)).sort()) walk(join(path, name));
  };
  walk(".");
  return lines.join("\n");
}

const at = (of: FakeLinux, name: string) => join(of.qa, name);
const asides = (of: FakeLinux) => readdirSync(of.qa).filter((name) => name.startsWith("profile-aside."));
const damage = (of: FakeLinux) => writeFileSync(at(of, `profile/${KEYRING}`), "damaged");

/** Puts a program in front of a tool of the system. `$real` is the tool. */
function instead(of: FakeLinux, tool: string, code: string) {
  of.file(`bin/${tool}`, `#!/bin/bash\nreal=/usr/bin/${tool}\nstate='${join(of.home, "state")}'\n${code}\n`, 0o755);
}

test("a copy is complete, private and stays after the way back, and the old profile is set aside", async () => {
  const before = tree(at(qa, "profile"));
  expect(await qa.run("profile", "keep")).toMatchObject({ exitCode: 0, output: expect.stringContaining("copy proven") });
  expect(tree(at(qa, "profile-kept/profile"))).toBe(before);
  expect(lstatSync(at(qa, "profile-kept")).mode & 0o777).toBe(0o700);
  expect(tree(at(qa, "profile"))).toBe(before);

  damage(qa);
  const damaged = tree(at(qa, "profile"));
  for (const _ of ["once", "again"]) expect((await qa.run("profile", "restore")).exitCode).toBe(0);
  expect(tree(at(qa, "profile"))).toBe(before);
  expect(tree(at(qa, "profile-kept/profile"))).toBe(before);
  expect(asides(qa).map((name) => tree(at(qa, name))).sort()).toEqual([before, damaged].sort());
});

test("a second copy never replaces or enters the first one", async () => {
  await qa.run("profile", "keep");
  const kept = tree(at(qa, "profile-kept"));
  damage(qa);
  expect((await qa.run("profile", "keep")).exitCode).toBe(3);
  expect(tree(at(qa, "profile-kept"))).toBe(kept);
});

test("nothing is done without a copy or without a profile", async () => {
  const before = tree(at(qa, "profile"));
  expect((await qa.run("profile", "restore")).exitCode).toBe(3);
  expect(tree(at(qa, "profile"))).toBe(before);
  rmSync(at(qa, "profile"), { recursive: true });
  expect((await qa.run("profile", "keep")).exitCode).toBe(3);
  expect(existsSync(at(qa, "profile-kept"))).toBe(false);
});

test.each([
  ["a file is missing", 'rm "${@: -1}/services/keyring-password" "${@: -1}/profile/services/keyring-password" 2>/dev/null'],
  ["a mode differs", 'chmod 644 $(find "${@: -1}" -name keyring-password)'],
  ["a content differs", 'file=$(find "${@: -1}" -name login.keyring); time=$(stat -c %y "$file"); printf X | dd of="$file" conv=notrunc status=none; touch -d "$time" "$file"'],
  ["a link differs", 'ln -sfn elsewhere "$(find "${@: -1}" -name link)"'],
])("a copy is not trusted when cp says it is fine but %s", async (_, code) => {
  const before = tree(at(qa, "profile"));
  instead(qa, "cp", `$real "$@"; ${code}; exit 0`);
  expect((await qa.run("profile", "keep")).exitCode).toBe(1);
  expect(existsSync(at(qa, "profile-kept"))).toBe(false);
  rmSync(join(qa.home, "bin/cp"));
  expect((await qa.run("profile", "keep")).exitCode).toBe(0);

  instead(qa, "cp", `$real "$@"; ${code}; exit 0`);
  expect((await qa.run("profile", "restore")).exitCode).toBe(1);
  expect(tree(at(qa, "profile"))).toBe(before);
});

test("a full disk leaves the profile and the copy as they were", async () => {
  const before = tree(at(qa, "profile"));
  // A limit on the size of a file stops cp in the middle, as a full disk does.
  const full = 'ulimit -f 100; trap "" XFSZ; exec $real "$@"';
  instead(qa, "cp", full);
  const kept = await qa.run("profile", "keep");
  expect(kept.exitCode).toBe(1);
  expect(kept.output).toContain("File too large");
  expect([existsSync(at(qa, "profile-kept")), tree(at(qa, "profile"))]).toEqual([false, before]);
  rmSync(join(qa.home, "bin/cp"));
  expect((await qa.run("profile", "keep")).exitCode).toBe(0);
  instead(qa, "cp", full);
  expect((await qa.run("profile", "restore")).exitCode).toBe(1);
  expect([tree(at(qa, "profile")), tree(at(qa, "profile-kept/profile"))]).toEqual([before, before]);
});

test("a copy that was damaged later is not put back", async () => {
  await qa.run("profile", "keep");
  const before = tree(at(qa, "profile"));
  writeFileSync(at(qa, `profile-kept/profile/${KEYRING}`), "invented sign-iX");
  expect((await qa.run("profile", "restore")).exitCode).toBe(1);
  expect(tree(at(qa, "profile"))).toBe(before);
});

test("a running session, a damaged one, another live check and a program in the profile are refused", async () => {
  await qa.run("profile", "keep");
  const refused = async () => {
    for (const what of [["keep"], ["restore"], ["forget", "--delete"]]) {
      expect((await qa.run("profile", ...what)).exitCode).toBe(3);
    }
    expect([existsSync(at(qa, "profile")), existsSync(at(qa, "profile-kept")), asides(qa)]).toEqual([true, true, []]);
  };
  const waiting = async (command: string[], options: { cwd?: string; env?: Record<string, string> } = {}) => {
    const child = Bun.spawn([...command, "/usr/bin/bash", "-c", "echo up; read _"], { stdin: "pipe", stdout: "pipe", ...options });
    await child.stdout.getReader().read();
    await refused();
    child.kill();
    await child.exited;
  };
  await qa.run("start");
  await refused();
  process.kill(qa.recorded()[0] ?? 0, "SIGKILL");
  await refused();
  await qa.run("stop");
  // What a restart of the computer leaves behind: the folder of a session, and none of its processes.
  mkdirSync(at(qa, "session"));
  await refused();
  rmSync(at(qa, "session"), { recursive: true });
  await waiting(["flock", "--no-fork", join(qa.home, ".cache/lyracord/live.lock")]);
  await waiting([], { cwd: at(qa, "profile/client") });
  await waiting([], { env: { XDG_DATA_HOME: at(qa, "profile/services/data") } });
  expect((await qa.run("profile", "restore")).exitCode).toBe(0);
});

test("a start does not make an empty profile while only the copy is there", async () => {
  await qa.run("profile", "keep");
  rmSync(at(qa, "profile"), { recursive: true });
  expect((await qa.run("start")).exitCode).toBe(3);
  expect(existsSync(at(qa, "profile"))).toBe(false);
  expect((await qa.run("profile", "restore")).exitCode).toBe(0);
  expect(readFileSync(at(qa, `profile/${KEYRING}`), "utf8")).toBe("invented sign-in");
});

test("what stands in the place of the profile is not taken for it", async () => {
  await qa.run("profile", "keep");
  rmSync(at(qa, "profile"), { recursive: true });
  const place = [() => qa.file(".cache/lyracord/qa-linux/profile"), () => symlinkSync(qa.home, at(qa, "profile"))];
  for (const put of place) {
    put();
    const result = await qa.run("profile", "restore");
    expect([result.exitCode, result.output.includes("the copy again")]).toEqual([3, false]);
    rmSync(at(qa, "profile"));
  }
  expect((await qa.run("profile", "restore")).exitCode).toBe(0);
});

test("copies are deleted only on request, and never without a profile", async () => {
  await qa.run("profile", "keep");
  await qa.run("profile", "restore");
  const shown = await qa.run("profile", "forget");
  expect(shown.exitCode).toBe(0);
  expect(shown.output).toContain("profile-kept");
  expect([existsSync(at(qa, "profile-kept")), asides(qa).length]).toEqual([true, 1]);
  const before = tree(at(qa, "profile"));
  rmSync(at(qa, "profile"), { recursive: true });
  expect((await qa.run("profile", "forget", "--delete")).exitCode).toBe(3);
  expect(existsSync(at(qa, "profile-kept"))).toBe(true);
  await qa.run("profile", "restore");
  expect((await qa.run("profile", "forget", "--delete")).exitCode).toBe(0);
  expect([existsSync(at(qa, "profile-kept")), asides(qa), tree(at(qa, "profile"))]).toEqual([false, [], before]);
});

test.each([[[]], [["drop"]], [["keep", "now"]], [["forget", "--force"]]])("explains the usage for profile %p", async (args) => {
  expect((await qa.run("profile", ...args)).exitCode).toBe(2);
});

/** Kills the whole command at one call of a tool that writes: before it, when half of it is done, or after it. */
function killAt(of: FakeLinux, call: number, when: string) {
  for (const tool of ["cp", "mv", "sync", "mkdir", "cmp"]) {
    instead(of, tool, `echo ${tool} >>"$state/calls"
[[ $(wc -l <"$state/calls") == ${call} ]] || exec $real "$@"
if [[ ${when} == half ]]; then
  $real "$@"
  [[ ${tool} != cp ]] || find "\${@: -1}" -name login.keyring -delete
elif [[ ${when} == after ]]; then
  $real "$@"
fi
touch "$state/killed"
kill -KILL 0`);
  }
}

test.each(["keep", "restore"])("after an interruption at any step of %s nothing is lost and it can be repeated", async (command) => {
  let calls = 0;
  for (let call = 1; ; call += 1) {
    for (const when of ["before", "half", "after"]) {
      const one = withProfile();
      try {
        const before = tree(at(one, "profile"));
        if (command === "restore") {
          await one.run("profile", "keep");
          damage(one);
        }
        const then = tree(at(one, "profile"));
        killAt(one, call, when);
        await Bun.spawn(["setsid", "--wait", join(import.meta.dir, "linux.sh"), "profile", command], { cwd: one.home, env: one.env, stdout: "ignore", stderr: "ignore" }).exited;
        for (const tool of ["cp", "mv", "sync", "mkdir", "cmp"]) rmSync(join(one.home, "bin", tool));
        if (!existsSync(join(one.home, "state/killed"))) {
          expect(calls).toBeGreaterThan(5);
          return;
        }
        calls = call;
        const step = `${command}, ${when} call ${call}`;
        const now = tree(at(one, "profile"));
        if (command === "keep") expect([step, now]).toEqual([step, before]);
        else {
          expect([step, [then, before].includes(now)]).toEqual([step, true]);
          expect([step, tree(at(one, "profile-kept/profile"))]).toEqual([step, before]);
          expect([step, now === then || asides(one).some((name) => tree(at(one, name)) === then)]).toEqual([step, true]);
        }
        const again = await one.run("profile", command);
        const isDone = command === "keep" && when !== "before" && again.exitCode === 3;
        expect([step, again.exitCode === 0 || isDone, again.output]).toEqual([step, true, again.output]);
        expect([step, tree(at(one, "profile-kept/profile")), tree(at(one, "profile"))]).toEqual([step, before, before]);
      } finally {
        await one.dispose();
      }
    }
  }
});

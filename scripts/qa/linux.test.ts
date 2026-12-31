// The session of linux.sh: starting, ending, and which processes it may touch.
import { afterEach, beforeEach, expect, setDefaultTimeout, test } from "bun:test";
import { appendFileSync, chmodSync, existsSync, statSync, symlinkSync } from "node:fs";
import { join } from "node:path";
import { alive, type FakeLinux, fakeLinux } from "./linux-fixture.ts";

setDefaultTimeout(60_000);
let qa: FakeLinux;
beforeEach(() => {
  qa = fakeLinux();
});
afterEach(() => qa.dispose());

const LEDGER = ".cache/lyracord/qa-linux/session/processes";
const liveLockIsFree = () =>
  Bun.spawnSync(["flock", "-n", join(qa.home, ".cache/lyracord/live.lock"), "true"]).exitCode === 0;

test.each([[[]], [["reboot"]], [["start", "now"]], [["run"]], [["run", "--fast"]], [["tool", "secret-tool"]], [["shot", "a.jpg"]], [["input", "wave"]]])(
  "explains the usage for %p",
  async (args) => {
    expect((await qa.run(...args)).exitCode).toBe(2);
  },
);

test("holds the live lock from start to stop and leaves nothing behind", async () => {
  expect((await qa.run("start")).exitCode).toBe(0);
  const processes = qa.recorded();
  expect(processes.map(alive)).not.toContain(false);
  expect(liveLockIsFree()).toBe(false);
  expect((await qa.run("stop")).exitCode).toBe(0);
  expect(processes.map(alive)).not.toContain(true);
  expect(liveLockIsFree()).toBe(true);
  expect([existsSync(join(qa.qa, "session")), existsSync(join(qa.qa, "run"))]).toEqual([false, false]);
});

test("keeps the passwords and the display key to the user", async () => {
  await qa.run("start");
  const files = ["session/viewer-password", "session/xauthority", "profile/services/keyring-password"];
  expect(files.map((file) => [file, statSync(join(qa.qa, file)).mode & 0o777])).toEqual(files.map((file) => [file, 0o600]));
});

test("a second start is refused and the running session stays", async () => {
  await qa.run("start");
  const processes = qa.recorded();
  expect((await qa.run("start")).exitCode).toBe(3);
  expect(qa.recorded()).toEqual(processes);
  expect((await qa.run("status")).exitCode).toBe(0);
});

test("start is refused while another live check holds the lock", async () => {
  qa.file(".cache/lyracord/live.lock");
  const holder = Bun.spawn(["flock", join(qa.home, ".cache/lyracord/live.lock"), "sh", "-c", "echo held; read _"], { stdin: "pipe", stdout: "pipe" });
  await holder.stdout.getReader().read();
  const result = await qa.run("start");
  holder.kill();
  expect(result.exitCode).toBe(3);
  expect(result.output).toContain("live.lock");
});

test("a start replaces a session whose display was killed", async () => {
  await qa.run("start");
  const processes = qa.recorded();
  process.kill(processes[0] ?? 0, "SIGKILL");
  expect((await qa.run("status")).exitCode).toBe(1);
  expect((await qa.run("start")).exitCode).toBe(0);
  expect(processes.map(alive)).not.toContain(true);
  expect(qa.recorded().map(alive)).not.toContain(false);
});

test("stop ends what a killed start had started", async () => {
  qa.file("state/x11vnc.hangs");
  const start = qa.spawn("start");
  await qa.appears("state/x11vnc.hung");
  start.kill("SIGKILL");
  await start.exited;
  const processes = qa.recorded();
  expect((await qa.run("stop")).exitCode).toBe(0);
  expect(processes.map(alive)).not.toContain(true);
  expect(liveLockIsFree()).toBe(true);
});

test.each(["x11vnc.fails", "x11vnc.open"])("a start that cannot finish cleans up after itself: %s", async (problem) => {
  qa.file(`state/${problem}`);
  expect((await qa.run("start")).exitCode).toBe(1);
  expect(existsSync(join(qa.qa, "session"))).toBe(false);
  expect(liveLockIsFree()).toBe(true);
});

test("a client that this script did not start is named and left alone", async () => {
  const stranger = Bun.spawn([qa.client, "-c", "echo up; read _"], { stdin: "pipe", stdout: "pipe" });
  await stranger.stdout.getReader().read();
  const start = await qa.run("start");
  const stop = await qa.run("stop");
  expect([start.exitCode, stop.exitCode, alive(stranger.pid)]).toEqual([3, 1, true]);
  expect(start.output).toContain(String(stranger.pid));
  stranger.kill();
  await stranger.exited;
});

test("a recorded process id that now belongs to another process is left alone", async () => {
  await qa.run("start");
  const other = Bun.spawn(["/usr/bin/bash", "-c", "echo up; read _"], { stdin: "pipe", stdout: "pipe" });
  await other.stdout.getReader().read();
  appendFileSync(join(qa.home, LEDGER), `client program ${other.pid} 1 /usr/bin/bash\n`);
  expect((await qa.run("stop")).exitCode).toBe(0);
  expect(alive(other.pid)).toBe(true);
  other.kill();
  await other.exited;
});

test("quit ends the client and a child that dropped its environment, and keeps the session", async () => {
  await qa.run("start");
  const child = join(qa.home, "state/child");
  const client = await qa.window(`env -i "$0" -c 'echo $$ >"${child}"; read <>"${qa.home}/state/never"' & while [[ ! -s "${child}" ]]; do :; done`);
  const helper = Number(qa.read("state/child"));
  expect([client.process, helper].map(alive)).toEqual([true, true]);
  expect((await qa.run("quit")).exitCode).toBe(0);
  await client.ended;
  expect([client.process, helper].map(alive)).toEqual([false, false]);
  expect((await qa.run("status")).exitCode).toBe(0);
});

test("a folder that others can open, or a link, is refused", async () => {
  qa.file(".cache/lyracord/qa-linux/x");
  chmodSync(qa.qa, 0o755);
  expect((await qa.run("start")).exitCode).toBe(3);
  chmodSync(qa.qa, 0o700);
  symlinkSync(qa.home, join(qa.qa, "profile"));
  expect((await qa.run("start")).exitCode).toBe(3);
  expect(existsSync(join(qa.home, "client"))).toBe(false);
});

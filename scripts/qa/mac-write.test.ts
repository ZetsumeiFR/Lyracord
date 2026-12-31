import { afterEach, beforeEach, expect, test } from "bun:test";
import { existsSync, linkSync, mkdirSync, readdirSync, renameSync, statSync, symlinkSync } from "node:fs";
import { dirname, join } from "node:path";
import { type FakeMac, fakeMac } from "./mac-fixture.ts";

let mac: FakeMac;
let repo: string;
let qa: string;
beforeEach(async () => {
  mac = fakeMac();
  repo = await mac.checkout("guard");
  qa = join(mac.home, "lyracord-qa");
});
afterEach(() => mac.dispose());

test("the checked archive keeps executable files and literal arguments", async () => {
  const file = mac.file(join(repo, "run-me"), '#!/bin/sh\nprintf "<%s>" "$@"\n', 0o755);
  await Bun.$`git -C ${repo} add ${file}`.quiet();
  expect((await mac.run(repo, "sync", "3")).exitCode).toBe(0);
  const result = await mac.run(repo, "exec", "./run-me", "a b", "$(id)", "--help", "");
  expect(result).toEqual({ exitCode: 0, output: "<a b><$(id)><--help><>" });
});

test("resync cannot remove a linked nested entry from the old checkout", async () => {
  expect((await mac.run(repo, "sync", "3")).exitCode).toBe(0);
  const outside = mac.file("witness", "kept");
  linkSync(outside, join(qa, "3/scripts/witness"));
  expect((await mac.run(repo, "sync", "3")).exitCode).toBe(3);
  expect(statSync(outside).nlink).toBe(2);
  expect(readdirSync(qa).filter((entry) => entry.startsWith(".sync-"))).toEqual([]);
});

function redirect(relative: string, target: string) {
  const path = join(qa, relative);
  mkdirSync(dirname(path), { recursive: true });
  if (existsSync(path)) renameSync(path, `${path}.saved`);
  symlinkSync(target, path);
}

test.each([
  ["", "sync", "3"],
  ["", "baseline", "fresh"],
  ["baseline", "baseline", "fresh"],
  ["owners", "sync", "3"],
] as const)("refuses redirected %s before %s changes a bundle", async (dir, cmd, arg) => {
  const { phoenix, regular } = mac.regularDiscord();
  const bundle = dir ? regular : phoenix;
  const before = [statSync(bundle).mode, readdirSync(bundle)];
  redirect(dir, bundle);
  const result = await mac.run(repo, cmd, arg);
  expect([statSync(bundle).mode, readdirSync(bundle)]).toEqual(before);
  expect(result.exitCode).not.toBe(0);
});

test.each(["", "owners", "owners/3", "3", "cargo-home", "target", "target/3", "tmp", "tmp/3"])(
  "exec never runs after redirecting %s between commands", async (component) => {
    expect((await mac.run(repo, "sync", "3")).exitCode).toBe(0);
    expect((await mac.run(repo, "exec", "true")).exitCode).toBe(0);
    const saved = `${join(qa, component)}.saved`;
    redirect(component, saved);
    const result = await mac.run(repo, "exec", "touch", "ran");
    expect(result.exitCode).not.toBe(0);
    expect(existsSync(join(qa, "3/ran"))).toBe(false);
  },
);

test.each(["3", "owners/3"])("resync refuses even an in-root alias at %s", async (component) => {
  expect((await mac.run(repo, "sync", "3")).exitCode).toBe(0);
  mac.file("lyracord-qa/3/witness", "kept");
  redirect(component, `${join(qa, component)}.saved`);
  expect((await mac.run(repo, "test")).exitCode).toBe(3);
  expect(mac.read("lyracord-qa/3/witness")).toBe("kept");
});

test.each(["owners/3", "3", "baseline/default.ref"])("refuses a dangling output at %s", async (path) => {
  mac.regularDiscord();
  const absent = join(mac.home, "never-create");
  redirect(path, absent);
  const command = path.startsWith("baseline") ? ["baseline"] : ["sync", "3"];
  expect((await mac.run(repo, ...command)).exitCode).not.toBe(0);
  expect(existsSync(absent)).toBe(false);
});

test.each(["hard", "symbolic"])("refuses a valid reference behind a %s link", async (kind) => {
  mac.regularDiscord();
  expect((await mac.run(repo, "baseline")).exitCode).toBe(0);
  const ref = join(qa, "baseline/default.ref");
  if (kind === "hard") linkSync(ref, `${ref}.other`);
  else redirect("baseline/default.ref", `${ref}.saved`);
  expect((await mac.run(repo, "baseline")).exitCode).toBe(4);
});

test("rechecks the output directory after both passes before reference publication", async () => {
  mac.regularDiscord();
  const dest = join(mac.home, "elsewhere");
  mkdirSync(dest);
  mac.file("bin/security", `${mac.read("bin/security")}
if [ ! -L "$HOME/lyracord-qa/baseline" ]; then
  mv "$HOME/lyracord-qa/baseline" "$HOME/original"
  ln -s "$HOME/elsewhere" "$HOME/lyracord-qa/baseline"
fi`, 0o755);
  const result = await mac.run(repo, "baseline");
  expect(readdirSync(dest)).toEqual([]);
  expect(result.exitCode).toBe(4);
});

test("shot cleanup refuses a replaced file rather than deleting an alias", async () => {
  mac.frontIsCopy();
  mac.file("replace-after-read", "");
  const output = join(mac.home, "out.png");
  const result = await mac.run(repo, "shot", "--go-ahead", "42:1700000000000", output, "0,0,10,10");
  expect(result.exitCode).not.toBe(0);
  expect(readdirSync(qa).filter((entry) => entry.endsWith(".png"))).toHaveLength(1);
  expect(existsSync(output)).toBe(false);
});

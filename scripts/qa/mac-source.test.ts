import { afterEach, beforeEach, expect, test } from "bun:test";
import { existsSync, renameSync, rmSync, symlinkSync } from "node:fs";
import { join } from "node:path";
import { fakeMac, type FakeMac } from "./mac-fixture.ts";

const name = "docs/guides/mac/qa-mac.md";
const remote = `lyracord-qa/3/${name}`;
let mac: FakeMac;
let repo: string;
let leaf: string;

beforeEach(async () => {
  mac = fakeMac();
  repo = await mac.checkout("source");
  leaf = mac.file(join(repo, name), "initial");
  await Bun.$`git -C ${repo} add ${name}`.quiet();
  expect((await mac.run(repo, "sync", "3")).exitCode).toBe(0);
  expect(mac.read(remote)).toBe("initial");
  mac.file("lyracord-qa/3/witness", "retained");
  mac.file(`outside/${name}`, "outside-stand-in");
  mac.file("transport.log", "");
});
afterEach(() => mac.dispose());

for (const command of [["sync", "3"], ["test", "--workspace"]] as const) {
  const operation = command[0];
  async function refused() {
    const result = await mac.run(repo, ...command);
    expect(result.exitCode).toBe(3);
    expect(mac.read("transport.log")).toBe("");
    expect(mac.read(remote)).toBe("initial");
    expect(mac.read("lyracord-qa/3/witness")).toBe("retained");
  }

  test.each(["docs", "docs/guides", "docs/guides/mac", name])(
    `${operation} refuses an external link at %s before contacting the Mac`, async (component) => {
      const path = join(repo, component);
      renameSync(path, `${path}.saved`);
      symlinkSync(join(mac.home, "outside", component), path);
      await refused();
    },
  );

  test.each(["docs/guides", name])(`${operation} refuses a dangling link at %s`, async (component) => {
    const path = join(repo, component);
    renameSync(path, `${path}.saved`);
    symlinkSync(join(mac.home, "absent"), path);
    await refused();
  });

  test(`${operation} refuses a FIFO instead of opening it for a blocking read`, async () => {
    rmSync(leaf);
    await Bun.$`mkfifo ${leaf}`.quiet();
    await refused();
  });

  test(`${operation} refuses an indexed symlink even when replaced by a regular file`, async () => {
    rmSync(leaf);
    symlinkSync(join(mac.home, "outside", name), leaf);
    await Bun.$`git -C ${repo} add ${name}`.quiet();
    rmSync(leaf);
    mac.file(leaf, "regular again");
    await refused();
  });

  test(`${operation} refuses a parent exchanged after Git listed the files`, async () => {
    // Let Git finish the real index listing, then swap the parent before returning to the caller.
    mac.file("bin/git", `#!/bin/bash
set -eu
/usr/bin/git "$@"
case " $* " in
  *" -o "*|*" --others "*|*" -d "*) ;;
  *" ls-files "*)
    mv "$2/docs" "$2/saved"
    ln -s "$HOME/outside/docs" "$2/docs"
    ;;
esac`, 0o755);
    await refused();
    expect(existsSync(join(repo, "saved/guides/mac/qa-mac.md"))).toBe(true);
  });

  test(`${operation} sends working-tree edits and omits deleted and untracked files`, async () => {
    mac.file(leaf, "modified locally, not staged");
    rmSync(join(repo, "source.txt"));
    mac.file(join(repo, "untracked"), "not tracked");
    expect((await mac.run(repo, ...command)).exitCode).toBe(0);
    expect(mac.read(remote)).toBe("modified locally, not staged");
    for (const absent of ["source.txt", "untracked", "witness"]) {
      expect(existsSync(join(mac.home, "lyracord-qa/3", absent))).toBe(false);
    }
  });
}

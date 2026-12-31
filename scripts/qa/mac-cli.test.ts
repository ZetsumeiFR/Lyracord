// The whole CLI against the fake MacBook.
import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { chmodSync, existsSync, rmSync, symlinkSync, utimesSync } from "node:fs";
import { join } from "node:path";
import { type FakeMac, fakeMac, keychainRecord } from "./mac-fixture.ts";

let mac: FakeMac;
let repo: string;

beforeEach(async () => {
  mac = fakeMac();
  repo = await mac.checkout("one");
});
afterEach(() => mac.dispose());

const session = ["--go-ahead", "42:1700000000000"];
const INPUT = ["input", ...session, "text", "hello"];

describe("action guard", () => {
  test("refuses an unrelated application inside the QA folder", async () => {
    mac.frontIsCopy();
    mac.file("exe.42", mac.file("lyracord-qa/F83/Editor.app/Contents/MacOS/Editor", "editor", 0o755));
    const result = await mac.run(repo, ...INPUT);
    expect(result.exitCode).toBe(3);
    expect(mac.delivered()).toEqual([]);
  });

  test("a focus change after the last check cannot redirect the input", async () => {
    mac.frontIsCopy();
    mac.file("late", "43");
    expect((await mac.run(repo, ...INPUT)).exitCode).toBe(3);
    expect(mac.delivered()).toEqual([]);
  });

  test.each([
    [["text", "hi"], 4],
    [["key", "36", "command"], 2],
    [["click", "10", "20"], 2],
  ])("sends %p to the designated process only", async (action, events) => {
    mac.frontIsCopy();
    const result = await mac.run(repo, "input", ...session, ...action);
    expect(result.exitCode).toBe(0);
    expect(mac.delivered()).toEqual(Array(events).fill("pid 42"));
  });

  test("captures only the window of the designated process", async () => {
    mac.frontIsCopy();
    const file = join(mac.home, "out.png");
    expect((await mac.run(repo, "shot", ...session, file, "10,20,30,40", "0,0,100,10")).exitCode).toBe(0);
    expect(mac.delivered()).toEqual(["window 42"]);
    expect(existsSync(file)).toBe(true);
    expect(mac.read("out.png")).toBe("[[20,1080,60,80],[0,1180,200,20]]");
  });

  test.each([
    ["another process id is expected", ["input", "--go-ahead", "41:1700000000000", "text", "x"]],
    ["the point is outside the window", ["input", ...session, "click", "900", "20"]],
  ])("refuses when %s", async (_, args) => {
    mac.frontIsCopy();
    expect((await mac.run(repo, ...args)).exitCode).toBe(3);
    expect(mac.delivered()).toEqual([]);
  });

  test("refuses a designated path that is a link to an application outside the Lyracord folders", async () => {
    const copy = mac.frontIsCopy();
    const outside = mac.file("Applications/Discord.app/Contents/MacOS/Discord", "regular", 0o755);
    rmSync(copy);
    symlinkSync(outside, copy);
    mac.file("exe.42", outside);
    expect((await mac.run(repo, ...INPUT)).exitCode).toBe(3);
    expect(mac.delivered()).toEqual([]);
  });

  test("refuses, without asking, when the permission is missing", async () => {
    mac.frontIsCopy();
    mac.file("no-permission", "");
    expect((await mac.run(repo, ...INPUT)).exitCode).toBe(3);
    expect((await mac.run(repo, "shot", ...session, join(mac.home, "out.png"), "1,2,3,4")).exitCode).toBe(3);
    expect(mac.delivered()).toEqual([]);
  });

  test("names the front application, without its path", async () => {
    mac.frontIsCopy();
    mac.file("focus", "43");
    const result = await mac.run(repo, ...INPUT);
    expect(result.output).toContain("Other");
    expect(result.output).not.toContain("/Applications/Other.app");
  });
});

describe("baseline", () => {
  const twice = async () => [await mac.run(repo, "baseline"), await mac.run(repo, "baseline")];

  test("two complete captures are equal, and say what they do not cover", async () => {
    mac.regularDiscord();
    const [first, second] = await twice();
    expect([first?.exitCode, second?.exitCode]).toEqual([0, 0]);
    expect(second?.output).toContain("EQUAL on the covered parts");
    expect(second?.output).toContain("profile-data: NOT COVERED");
  });

  test.each(["phoenix", "regular"] as const)("a changed file time in the %s bundle is a difference", async (which) => {
    const bundles = mac.regularDiscord();
    await mac.run(repo, "baseline");
    utimesSync(join(bundles[which], "Contents/MacOS/Discord"), 1, 1);
    const result = await mac.run(repo, "baseline");
    expect(result.exitCode).toBe(1);
    expect(result.output).toContain(`${which}-files: complete`);
  });

  test("a bundle that disappears after the record is incomplete, not equal", async () => {
    const { phoenix } = mac.regularDiscord();
    await mac.run(repo, "baseline");
    rmSync(phoenix, { recursive: true });
    const result = await mac.run(repo, "baseline");
    expect(result.exitCode).toBe(4);
    expect(result.output).toContain("phoenix-files: unreadable (missing-or-inaccessible)");
  });

  test.each([
    ["codesign-fails", "", "codesign-failed"],
    ["codesign-unparsed", "", "unparsed"],
    ["security-fails", "", "security-failed"],
    ["keychain", keychainRecord("NotDiscord_Tool"), "no-record"],
    ["processes", "", "no-running-phoenix"],
  ])("records nothing when %s leaves a part unread", async (name, content, reason) => {
    mac.regularDiscord();
    mac.file(name, content);
    for (const result of await twice()) {
      expect(result.exitCode).toBe(4);
      expect(result.output).toContain(`(${reason})`);
    }
  });

  test("an old-format reference is never compared as equal", async () => {
    mac.regularDiscord();
    mac.file("lyracord-qa/baseline/default.ref", "proc\t1\nend\n");
    expect((await mac.run(repo, "baseline")).exitCode).toBe(4);
  });

  test("an unreadable bundle never compares equal", async () => {
    const { phoenix } = mac.regularDiscord();
    chmodSync(join(phoenix, ".."), 0o000);
    for (const result of await twice()) {
      expect(result.exitCode).not.toBe(0);
      expect(result.output).not.toContain("EQUAL on");
    }
  });

  test("a missing regular bundle never compares equal", async () => {
    const { regular } = mac.regularDiscord();
    rmSync(regular, { recursive: true });
    for (const result of await twice()) {
      expect(result.exitCode).not.toBe(0);
      expect(result.output).not.toContain("EQUAL on");
    }
  });

  test("no file name, account or unrelated keychain label leaves the Mac", async () => {
    mac.regularDiscord();
    await twice();
    for (const canary of ["private-file-canary", "account-canary", "NotDiscord"]) {
      expect(mac.read("transport.log")).not.toContain(canary);
    }
  });
});

describe("checkout isolation", () => {
  test("a checkout with the same folder name never takes over another one's folder", async () => {
    const other = await mac.checkout("two");
    await mac.run(repo, "sync", "3");
    await mac.run(other, "sync", "4");
    const witness = join(mac.home, "lyracord-qa/4/witness");
    mac.file(witness, "kept");
    const result = await mac.run(repo, "test");
    expect(result.exitCode).toBe(0);
    expect(result.output).toContain("lyracord-qa/3");
    expect(existsSync(witness)).toBe(true);
  });

  test("a folder owned by another checkout, or by none, is not replaced", async () => {
    const other = await mac.checkout("two");
    await mac.run(repo, "sync", "3");
    mac.file("lyracord-qa/5/witness", "kept");
    for (const todo of ["3", "5"]) expect((await mac.run(other, "sync", todo)).exitCode).toBe(3);
    expect(mac.read("lyracord-qa/3/one.txt")).toBe("one");
    expect(mac.read("lyracord-qa/5/witness")).toBe("kept");
  });
});

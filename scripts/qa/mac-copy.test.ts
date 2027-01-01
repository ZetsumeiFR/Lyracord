import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { linkSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { claims, identityProblems, ownEntitlements, ownIdentity, registrations, verifyFiles } from "./mac-copy-bundle.ts";
import { inCopy, strangers } from "./mac-copy-processes.ts";
import { leaks, summarize } from "./mac-copy-watch.ts";
import { Refusal } from "./mac-lib.ts";

const ROOTS = { regular: "/Users/x/Library/Application Support/discord", home: "/Users/x" };
const ADHOC = "Identifier=dev.lyracord.phoenix-copy\nSignature=adhoc\nTeamIdentifier=not set\n";

describe("identity", () => {
  const original = {
    CFBundleIdentifier: "com.hnc.Discord",
    CFBundleName: "Discord",
    CFBundleDisplayName: "Discord",
    CFBundleURLTypes: [{ CFBundleURLSchemes: ["discord"] }],
    NSServices: [{}],
    NSUserActivityTypes: ["x"],
    NSCameraUsageDescription: "camera",
    LSEnvironment: { MallocNanoZone: "0" },
  };

  test("the application gets its own name and folders and offers nothing to macOS", () => {
    expect(ownIdentity(original, { HOME: "/run/home" })).toEqual({
      CFBundleIdentifier: "dev.lyracord.phoenix-copy",
      CFBundleName: "Lyracord Phoenix",
      CFBundleDisplayName: "Lyracord Phoenix",
      NSCameraUsageDescription: "camera",
      LSEnvironment: { MallocNanoZone: "0", HOME: "/run/home" },
      // Newer than any system, so macOS refuses to open the copy by a double click.
      LSMinimumSystemVersion: "99.0",
    });
  });

  test("a helper keeps its suffix and gets no environment; other vendors stay as they are", () => {
    const helper = ownIdentity({ CFBundleIdentifier: "com.hnc.Discord.helper.gpu", CFBundleName: "Discord Helper (GPU)" }, { HOME: "/h" });
    expect(helper["CFBundleIdentifier"]).toBe("dev.lyracord.phoenix-copy.helper.gpu");
    expect(helper).not.toHaveProperty("LSEnvironment");
    expect(ownIdentity({ CFBundleIdentifier: "org.cef.framework" }, {})).toEqual({ CFBundleIdentifier: "org.cef.framework" });
  });

  test("only entitlements that need no Apple profile are kept", () => {
    const kept = ownEntitlements({
      "com.apple.application-identifier": "T.com.hnc.Discord",
      "com.apple.developer.associated-domains": ["webcredentials:discord.com"],
      "com.apple.security.application-groups": ["group.com.hnc.Discord"],
      "keychain-access-groups": ["T.com.hnc.Discord"],
      "com.apple.security.device.camera": true,
      "com.apple.security.cs.allow-jit": true,
    });
    expect(Object.keys(kept).sort()).toEqual([
      "com.apple.security.cs.allow-jit",
      "com.apple.security.cs.disable-library-validation",
      "com.apple.security.device.camera",
    ]);
  });

  test("an own copy has no problem", () => {
    const rights = { "com.apple.security.device.camera": true };
    expect(identityProblems([{ path: "a", plist: { CFBundleIdentifier: "dev.lyracord.x" } }, { path: "b", signature: ADHOC, rights }])).toEqual([]);
  });

  test.each([
    ["identifier", { plist: { CFBundleIdentifier: "com.hnc.Discord.helper" } }],
    ["link scheme", { plist: { CFBundleURLTypes: [] } }],
    ["Discord's signature", { signature: "Identifier=com.hnc.Discord\nTeamIdentifier=53Q6R32WPB\n" }],
    ["old identifier in an ad hoc signature", { signature: ADHOC.replace("dev.lyracord", "com.hnc") }],
    ["keychain group", { signature: ADHOC, rights: { "keychain-access-groups": [] } }],
    ["application group", { signature: ADHOC, rights: { "com.apple.security.application-groups": [] } }],
  ])("reports a remaining %s", (_, file) => {
    expect(identityProblems([{ path: "p", ...file }])).toHaveLength(1);
  });

  test("finds only the copy's own Launch Services records", () => {
    const line = "-".repeat(80);
    const dump = `path: /Applications/Discord.app\n${line}\npath: /Users/x/lyracord-qa/phoenix/Discord.app\n${line}\nidentifier: dev.lyracord.phoenix-copy`;
    expect(registrations(dump, "/Users/x/lyracord-qa/phoenix")).toHaveLength(2);
  });

  test("a record is a problem only when it claims links or files", () => {
    const plain = "path: /Users/x/lyracord-qa/phoenix/Discord.app\nidentifier: dev.lyracord.phoenix-copy";
    const link = `${plain}\nclaimed schemes:            discord:`;
    expect(claims([plain, link, `${plain}\nbindings:                   discord:`])).toHaveLength(2);
  });
});

describe("package files", () => {
  let root: string;
  const hash = (text: string) => ({ New: { Sha256: new Bun.CryptoHasher("sha256").update(text).digest("hex") } });
  beforeEach(() => {
    root = mkdtempSync(join(tmpdir(), "mac-copy-"));
    mkdirSync(join(root, "a"));
    writeFileSync(join(root, "a/one"), "1");
  });
  afterEach(() => rmSync(root, { recursive: true }));

  test("accepts exactly the listed files", async () => {
    expect(await verifyFiles(root, { "a/one": hash("1") })).toBe(1);
  });

  test.each([
    ["changed", () => {}, { "a/one": hash("2") }],
    ["missing", () => {}, { "a/one": hash("1"), "a/two": hash("2") }],
    ["renamed", () => {}, { "a/two": hash("1") }],
    ["extra", () => writeFileSync(join(root, "extra"), ""), { "a/one": hash("1") }],
    ["symbolic link", () => symlinkSync("one", join(root, "a/two")), { "a/one": hash("1"), "a/two": hash("1") }],
    ["hard link", () => linkSync(join(root, "a/one"), join(root, "a/two")), { "a/one": hash("1"), "a/two": hash("1") }],
  ])("refuses a %s file", async (_, change, listed) => {
    change();
    await expect(verifyFiles(root, listed)).rejects.toBeInstanceOf(Refusal);
  });
});

describe("log summary", () => {
  const line = (message: string, fields = {}) => JSON.stringify({ message, fields });
  const preferences = (states: object) => JSON.stringify({ "libdiscord.native_permission_states": JSON.stringify(states) });

  test("counts known messages and passes on nothing else", () => {
    const log = [
      line("first screen (login): 811 ms"),
      line("signed in: READY", { name: "private-canary" }),
      line("first screen (home): 900 ms"),
      line("private-canary joined private-server"),
      line("captcha: private-canary"),
      '{"message":"half written',
    ].join("\n");
    const { facts, updaterAtWork } = summarize(log, preferences({ audio: "granted", camera: "denied", "private-canary": "x", screen: "private canary" }));
    expect(facts.join("\n")).not.toContain("canary");
    expect(facts).toContain("sign-in screen: 1, home screen: 1, signed in: 1");
    expect(facts).toContain("web view messages: 0, captcha messages: 1");
    expect(facts.at(-1)).toEndWith(": audio granted, camera denied");
    expect(updaterAtWork).toBe(false);
  });

  test("shows an attempt to move, and an updater at work is a problem", () => {
    expect(summarize(line("Moving to Application folder /x"), "").facts).toContain("tried to move to /Applications: 1");
    expect(summarize(line("updater: selected none"), "").updaterAtWork).toBe(false);
    expect(summarize(line("updater: staged"), "").updaterAtWork).toBe(true);
  });
});

test("no crate of the product uses the macOS functions that are not public", async () => {
  const repo = join(import.meta.dir, "../..");
  // `sandbox_init` alone is in Apple's header. The copy's guard uses it, and nothing else does.
  const privateName = /responsibility_(spawnattrs|get_pid)|sandbox_(check|extension|compile|apply|init_)/;
  const using = async (folder: string, name = privateName) => {
    const files = (await Bun.$`git -C ${repo} ls-files -z --cached --others --exclude-standard ${folder}`.quiet().text()).split("\0").filter(Boolean);
    expect(files.length).toBeGreaterThan(0);
    const texts = await Promise.all(files.map(async (file) => [file, await Bun.file(join(repo, file)).text()] as const));
    return texts.filter(([, text]) => name.test(text)).map(([file]) => file);
  };
  // A program of the tests, to see what the sandbox does.
  expect(await using("crates")).toEqual(["crates/lyracord-macos/tests/mac/probe.h"]);
  expect(await using("crates", /sandbox_init/)).toEqual(["crates/lyracord-guard-library/src/apart.rs", "crates/lyracord-macos/tests/mac/probe.m"]);
  // The same search finds them where they belong, so an empty result above means something.
  expect(await using("scripts/qa")).toContain("scripts/qa/mac-starter.c");
});

describe("watch and stop", () => {
  const app = "/Users/x/lyracord-qa/phoenix/Discord.app";
  const own = { pid: 10, parent: 1, path: `${app}/Contents/MacOS/Discord` };
  const regular = { pid: 20, parent: 1, path: `${ROOTS.regular}/phoenix-1/Discord.app/Contents/MacOS/Discord` };
  const neighbour = { pid: 30, parent: 1, path: `${app}.old/Contents/MacOS/Discord` };

  test("selects only programs inside the copy", () => {
    expect(inCopy([own, regular, neighbour], app)).toEqual([own]);
  });

  test("reports a foreign program started by the copy, not one started by others", () => {
    const foreign = { pid: 11, parent: 10, path: "/usr/bin/open" };
    expect(strangers([own, regular, foreign, { ...foreign, pid: 12, parent: 1 }], app)).toEqual([foreign]);
  });

  test.each([
    [`${ROOTS.regular}/app.lock`, 1],
    [ROOTS.regular.toUpperCase(), 1],
    ["/Applications/Discord.app/Contents/Info.plist", 1],
    ["/Users/x/Library/Keychains/login.keychain-db", 1],
    [`${ROOTS.regular}-other/file`, 0],
    ["/Users/x/lyracord-qa/phoenix/run/data/app.lock", 0],
  ])("open file %s: %i leak", (path, count) => {
    expect(leaks(`p10\nftxt\nn${path}\n`, ROOTS)).toHaveLength(count);
  });
});

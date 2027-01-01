import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { checkGoAhead, goAhead } from "./mac-copy-consent.ts";
import { keychainRecord } from "./mac-fixture.ts";
import { Refusal } from "./mac-lib.ts";
import { changes, countCrashes, describeStatus, EXPECTED, ownCrashes, recordNames, unexpected, unseen } from "./mac-visit-look.ts";
import { environment, type Place, visitIdentity } from "./mac-visit-place.ts";
import { clients, mains, separation } from "./mac-visit-watch.ts";

const HOME = "/Users/somebody";
const ROOT = `${HOME}/lyracord-qa/visit`;
const open = (...paths: string[]) => unexpected(["p42", "fcwd", ...paths.map((path) => `n${path}`)].join("\n"), ROOT, { home: HOME, regular: `${HOME}/Library/Application Support/discord` });

test("the files that macOS opens for every application, and Lyracord's own, are expected", () => {
  const own = EXPECTED.map((each) => `${HOME}/${each.replace("*", ".helper/x.plist")}`);
  expect(open("/", HOME, "/System/Library/Fonts/x.ttc", "/private/var/folders/a/b", `${ROOT}/discord/logs/a.log`, ...own)).toBe("");
  expect(open("->0x123", "127.0.0.1:6463", "/Library/Keychains/System.keychain")).toBe("");
});

test.each([
  "Library/Preferences/com.apple.finder.plist",
  "Library/Preferences/dev.lyracord.other.plist",
  "Library/Keychains/other.keychain-db",
  "Library/Keychains/login.keychain-db-journal",
  "lyracord-qa/visit-other/x",
  "Documents/private name/letter.txt",
])("any other file of the home ends the visit: %s", (path) => {
  // The home itself is open too, and must not hide what comes after it.
  const reason = open(`${ROOT}/a`, HOME, `${HOME}/${path}`);
  expect(reason).toContain("unexpected file of the home");
  expect(reason).not.toContain("letter.txt");
});

test.each(["/Applications/Discord.app/Contents/Info.plist", `${HOME}/Library/Application Support/discord/x`, `${HOME}/Library/Application Support/Discord`])(
  "a file of the regular Discord is named as such: %s",
  (path) => expect(open(HOME, path)).toContain("regular Discord"),
);

test("another keychain of the Mac ends the visit", () => {
  expect(open(HOME, "/Library/Keychains/other.keychain")).toContain("a keychain of this Mac");
});

test("a look counts only for the processes that it names", () => {
  expect(unseen("p42\nfcwd\nn/\np43\nftxt", [42, 43])).toEqual([]);
  expect(unseen("p42\nn/p43", [42, 43])).toEqual([43]);
  expect(unseen("", [42])).toEqual([42]);
});

test("crash reports are counted by program, and only the names of Lyracord are shown", () => {
  const files = ["Discord-2027-01-01-095934.ips", "Discord-2027-01-01-095934.000.ips", "Lyracord Phoenix-2027-01-02-101010.ips", "Retired", "x_2026-12-01-101010_host.diag"];
  expect(countCrashes(files)).toEqual({ Discord: 2, "Lyracord Phoenix": 1, x: 1 });
  const before = { crashes: { Discord: 2 }, entries: { Preferences: ["a.plist"] }, links: "/Applications/A.app" };
  const now = { crashes: { Discord: 2, "Lyracord Phoenix": 1, "Private Game": 3 }, entries: { Preferences: ["a.plist", "dev.lyracord.phoenix.plist", "com.private.plist"] }, links: "/Applications/A.app" };
  expect(changes(before, now)).toEqual([
    "1 new crash reports of Lyracord Phoenix",
    "3 new crash reports of other programs",
    "new in Preferences: dev.lyracord.phoenix.plist",
    "new in Preferences: 1 of other programs",
  ]);
  expect(ownCrashes(now.crashes)).toEqual({ Discord: 2, "Lyracord Phoenix": 1, others: 3 });
  expect(changes(now, now)).toEqual([]);
  expect(changes(now, { ...now, links: "/b.app" })).toEqual(["ANOTHER PROGRAM OPENS DISCORD'S LINKS NOW"]);
});

test("records are shown by name, without accounts or labels", () => {
  const dump = ["dev.lyracord.phoenix.0a.integrated", "Somebody's Wi-Fi", "discord Safe Storage"].map((name) => keychainRecord(name)).join("\n");
  const names = recordNames(dump);
  expect(names).toEqual(["dev.lyracord.phoenix.0a.integrated", "discord Safe Storage"]);
});

describe("go-ahead", () => {
  const FILES = ["bin/lyracord", "lib/liblyracord.dylib", "lib/liblyracordguard.dylib", "libexec/lyracord-wasm-compiler", "phoenix/osx-arm64/2.0.1/build.json"];
  const now = 1_800_000_000_000;

  test("a value is bound to the step, its words and every program of the visit", () => {
    const root = mkdtempSync(join(tmpdir(), "mac-visit-"));
    try {
      const place: Place = { name: "visit", root, run: join(root, "discord"), app: join(root, "app"), main: join(root, "app/main") };
      for (const file of FILES) {
        mkdirSync(dirname(join(root, file)), { recursive: true });
        writeFileSync(join(root, file), "a");
      }
      const value = goAhead("launch", visitIdentity(place, ["--vanilla"]), now);
      const attempt = (step = "launch", words = ["--vanilla"]) => () => checkGoAhead(value, step, () => visitIdentity(place, words), now);
      expect(attempt()).not.toThrow();
      expect(attempt("dock")).toThrow(Refusal);
      expect(attempt("launch", [])).toThrow(Refusal);
      for (const file of FILES) {
        writeFileSync(join(root, file), "b");
        expect(attempt()).toThrow(Refusal);
        writeFileSync(join(root, file), "a");
      }
      expect(attempt()).not.toThrow();
      // A start with other test switches is another start, and the launcher gets them.
      process.env["LYRACORD_QA_SELF_TEST"] = "waiting";
      expect(attempt()).toThrow(Refusal);
      expect(environment(place)["LYRACORD_QA_SELF_TEST"]).toBe("waiting");
    } finally {
      delete process.env["LYRACORD_QA_SELF_TEST"];
      rmSync(root, { recursive: true });
    }
  });

  test.each(["launch", "dock", "handover", "resign"])("%s refuses without a value before it looks at anything", (step) => {
    const home = mkdtempSync(join(tmpdir(), "mac-visit-"));
    try {
      for (const words of [[], ["--go-ahead"], ["--vanilla"]]) {
        const result = Bun.spawnSync([process.execPath, join(import.meta.dir, "mac-visit.ts"), step, ...words], { env: { ...process.env, HOME: home } });
        expect(result.exitCode).toBe(3);
        expect(result.stderr.toString()).toContain("go-ahead");
      }
    } finally {
      rmSync(home, { recursive: true });
    }
  });
});

test("the launcher's own short runs of the copy are not the client", () => {
  const app = "/v/client/Lyracord Phoenix.app";
  const place: Place = { name: "visit", root: "/v", run: "/v/discord", app, main: `${app}/Contents/MacOS/Lyracord Phoenix` };
  const launcher = { pid: 10, parent: 1, path: "/v/bin/lyracord" };
  const check = { pid: 11, parent: 10, path: place.main };
  const client = { pid: 12, parent: 1, path: place.main };
  const helper = { pid: 13, parent: 12, path: `${app}/Contents/Frameworks/Helper.app/Contents/MacOS/Helper` };
  const web = { pid: 15, parent: 12, path: place.main };
  const list = [launcher, check, client, helper, web, { pid: 14, parent: 1, path: "/v-other/client/x" }];
  expect(mains(list, place)).toEqual([12]);
  expect(clients(list, place)).toEqual([client, helper, web]);
});

describe("what the watcher sees in the running programs", () => {
  const app = "/v/client/Lyracord Phoenix.app";
  const place: Place = { name: "visit", root: "/v", run: "/v/discord", app, main: `${app}/Contents/MacOS/Lyracord Phoenix` };
  const roots = { home: HOME, regular: `${HOME}/Library/Application Support/discord` };
  const regular = { pid: 5, parent: 1, path: `${roots.regular}/a/Discord.app/Contents/MacOS/Discord` };
  const terminal = { pid: 6, parent: 1, path: "/Applications/Terminal.app/Contents/MacOS/Terminal" };
  const client = { pid: 12, parent: 1, path: place.main };
  const first = [regular, terminal];
  const quiet = { otherResponsible: false, passwordDialogs: 0, foreignPrograms: 0, regularRestarted: false };

  test.each([
    ["nothing", [...first, client], [12], quiet],
    ["the client ended before its helper", first, [12], quiet],
    ["another program answers for the copy", [...first, client], [6], { ...quiet, otherResponsible: true }],
    ["a password dialog", [...first, client, { pid: 7, parent: 1, path: "/System/X/SecurityAgent" }], [12], { ...quiet, passwordDialogs: 1 }],
    ["a program from outside", [...first, client, { pid: 8, parent: 12, path: "/bin/sleep" }], [12], { ...quiet, foreignPrograms: 1 }],
    ["the regular Discord ended", [terminal, client], [12], { ...quiet, regularRestarted: true }],
    ["the regular Discord started again", [terminal, client, { ...regular, pid: 9 }], [12], { ...quiet, regularRestarted: true }],
  ])("%s", (_, list, responsible, seen) => {
    expect(separation(first, list, place, roots, responsible)).toEqual(seen);
  });
});

test("the library's own report is shown, with the reason why a part is missing", () => {
  const status = {
    healthy: true,
    panics: { count: 0 },
    sites: [{ state: "missing" }, { state: "active" }],
    shared: [{ name: "allocator", state: "active", reason: null }, { name: "frame", state: "missing", reason: "left out" }],
  };
  const lines = ["sites in status.json: 2, active: 1", "healthy: yes, panics: 0", "allocator: active", "frame: missing, left out"];
  expect(describeStatus(status)).toEqual(lines);
  expect(describeStatus({ ...status, self_test: { state: "passed" } })).toEqual([...lines, 'self-test: {"state":"passed"}']);
});

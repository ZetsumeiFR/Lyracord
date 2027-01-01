import { afterEach, beforeEach, expect, test } from "bun:test";
import { copyFileSync, existsSync, linkSync, renameSync, rmSync, symlinkSync, utimesSync } from "node:fs";
import { join } from "node:path";
import { type FakeMac, fakeMac, keychainRecord } from "./mac-fixture.ts";

let mac: FakeMac;
let repo: string;
beforeEach(async () => {
  mac = fakeMac();
  repo = await mac.checkout("safety");
});
afterEach(() => mac.dispose());

const session = ["--go-ahead", "42:1700000000000"] as const;
const executable = "Discord.app/Contents/MacOS/Discord";
const managed = `lyracord-qa/phoenix/${executable}`;
const installed = "Library/Application Support/Lyracord/client/Lyracord Phoenix.app/Contents/MacOS/Lyracord Phoenix";

async function refused() {
  const file = join(mac.home, "out.png");
  const input = await mac.run(repo, "input", ...session, "text", "x");
  const shot = await mac.run(repo, "shot", ...session, file, "1,2,3,4");
  expect([input.exitCode, shot.exitCode, mac.delivered(), existsSync(file)]).toEqual([3, 3, [], false]);
}

for (const path of [managed, installed]) {
  const parts = path.split("/");
  test.each(parts.map((_, i) => parts.slice(0, i + 1).join("/")))(
    "rejects a link at %s even when the running path resolves there",
    async (component) => {
      mac.frontIsCopy();
      const copy = mac.file(path, "copy", 0o755);
      mac.env["LYRACORD_COPY"] = copy;
      mac.file("exe.42", copy);
      const original = join(mac.home, component);
      renameSync(original, `${original}.moved`);
      symlinkSync(`${original}.moved`, original);
      await refused();
    },
  );
}

test.each(["Applications", "Library/Application Support/discord"])("refuses a root redirected to %s", async (dir) => {
  mac.frontIsCopy();
  const root = join(mac.home, "lyracord-qa");
  rmSync(root, { recursive: true });
  const path = mac.file(`${dir}/phoenix/${executable}`, "regular", 0o755);
  symlinkSync(join(mac.home, dir), root);
  mac.env["LYRACORD_COPY"] = path;
  mac.file("exe.42", path);
  await refused();
});

test.each([
  "lyracord-qa/F83/Editor.app/Contents/MacOS/Editor",
  managed.replace("Discord.app", "Renamed.app"),
  managed.replace("Discord.app", "discord.app"),
  `Library/Application Support/Lyracord/${executable}`,
  managed.replace("phoenix", "Phoenix"),
  `Library/Application Support/discord/phoenix-1/${executable}`,
  `Applications/${executable}`,
])("an override cannot designate %s", async (path) => {
  const copy = mac.frontIsCopy();
  const other = mac.file(path, "", 0o755);
  copyFileSync(copy, other);
  mac.file("exe.42", other);
  mac.env["LYRACORD_COPY"] = other;
  await refused();
});

test("refuses a hard link to regular Discord at the managed path", async () => {
  const copy = mac.frontIsCopy();
  rmSync(copy);
  linkSync(mac.file(`Applications/${executable}`, "regular", 0o755), copy);
  await refused();
});
test("refuses the same executable after PID reuse", async () => {
  mac.frontIsCopy();
  mac.file("restart", "");
  await refused();
});
test("the installed copy has a usable identity, but identity alone is not consent", async () => {
  mac.frontIsCopy();
  const path = mac.file(installed, "copy", 0o755);
  mac.env["LYRACORD_COPY"] = path;
  mac.file("exe.42", path);
  const id = await mac.run(repo, "identify");
  expect(id.output.trim()).toBe(session[1]);
  for (const kind of ["input", "shot"]) {
    expect((await mac.run(repo, kind, id.output.trim(), "text", "x")).exitCode).toBe(2);
  }
  expect(mac.delivered()).toEqual([]);
  expect((await mac.run(repo, "input", ...session, "key", "36")).exitCode).toBe(0);
  expect(mac.delivered()).toEqual(["pid 42", "pid 42"]);
});
test.each([
  ["no kernel record", { result: 0 }],
  ["a short kernel record", { result: 100 }],
  ["the record of another process", { pid: 43 }],
  ["no start time", { seconds: 0 }],
  ["a start time in the future", { seconds: 9_000_000_000 }],
  ["impossible microseconds", { micros: 1_000_000 }],
  ["another start time", { micros: 1000 }],
  ["no program path", { path: "" }],
  ["another program", { path: "/bin/sleep" }],
  ["the regular Discord's program", { path: `/Applications/${executable}` }],
])("refuses when the kernel reports %s", async (_, facts) => {
  mac.frontIsCopy();
  mac.file("kernel", JSON.stringify(facts));
  await refused();
});
test("refuses when only Launch Services names another program", async () => {
  const copy = mac.frontIsCopy();
  mac.file("kernel", JSON.stringify({ path: copy }));
  mac.file("exe.42", mac.file(`Applications/${executable}`, "regular", 0o755));
  await refused();
  expect((await mac.run(repo, "identify")).exitCode).toBe(3);
});
test.each([{ seconds: 0 }, { seconds: 9_000_000_000 }, { micros: 1_000_000 }])("%j gives no identity either", async (facts) => {
  mac.frontIsCopy();
  mac.file("kernel", JSON.stringify(facts));
  const id = await mac.run(repo, "identify");
  expect(id.exitCode).toBe(3);
  expect(id.output).not.toMatch(/\d+:\d/);
});
test.each(["1280x800", "1280x801"])("the sign-in mask covers the QR code in a %s window", async (size) => {
  mac.frontIsCopy();
  mac.file("window-size", size);
  expect((await mac.run(repo, "shot", ...session, join(mac.home, "out.png"), "sign-in")).exitCode).toBe(0);
  const [[left, bottom, width, height]] = JSON.parse(mac.read("out.png"));
  // The code's place in points, measured on Linux; two pixels per point here.
  expect(left).toBeLessThanOrEqual(740 * 2);
  expect(left + width).toBe(1280 * 2);
  expect([bottom, height]).toEqual([0, Number(size.split("x")[1]) * 2]);
});
test.each(["800x600", "1281x801", "1280x799", "1710x1000"])("the sign-in mask refuses an unknown %s window before any capture", async (size) => {
  mac.frontIsCopy();
  mac.file("window-size", size);
  expect((await mac.run(repo, "shot", ...session, join(mac.home, "out.png"), "sign-in")).exitCode).toBe(3);
  expect(mac.delivered()).toEqual([]);
  expect(existsSync(join(mac.home, "out.png"))).toBe(false);
});
test("a mask outside the window refuses capture", async () => {
  mac.frontIsCopy();
  expect((await mac.run(repo, "shot", ...session, join(mac.home, "out.png"), "799,0,2,1")).exitCode).toBe(3);
  expect(mac.delivered()).toEqual([]);
});
test("a second managed copy cannot take the default copy's place", async () => {
  mac.frontIsCopy();
  mac.file("exe.42", mac.file(installed, "copy", 0o755));
  await refused();
});
test("a changed focus also blocks capture before the window is read", async () => {
  mac.frontIsCopy();
  mac.file("late", "43");
  expect((await mac.run(repo, "shot", ...session, join(mac.home, "out.png"), "1,2,3,4")).exitCode).toBe(3);
  expect(mac.delivered()).toEqual([]);
});

const ref = "lyracord-qa/baseline/default.ref";
test.each(["exit 1", "exit 0", `echo '{"result":"equal","report":["missing"]}'`])(
  "missing or incomplete comparison output never passes: %s", async (body) => {
    mac.regularDiscord();
    mac.file("bin/bun", `#!/bin/bash\n${body}`, 0o755);
    const result = await mac.run(repo, "baseline");
    expect(result.exitCode).toBe(4);
    expect(result.output).toContain("profile-data: NOT COVERED");
    expect(result.output).not.toContain("EQUAL");
  },
);
test("both matching signature keys must have valid values even alongside valid rows", async () => {
  mac.regularDiscord();
  mac.file("bin/codesign", mac.read("bin/codesign") + "\necho 'CDHash=invalid' >&2", 0o755);
  expect((await mac.run(repo, "baseline")).exitCode).toBe(4);
});
test("a direct child outside the bundle is reported but cannot change the verdict", async () => {
  mac.regularDiscord();
  expect((await mac.run(repo, "baseline")).exitCode).toBe(0);
  mac.file("processes", mac.read("processes") + "\n 909 871 Tue Dec 29 09:06:12 2026 /usr/bin/helper\n");
  const result = await mac.run(repo, "baseline");
  expect(result.exitCode).toBe(0);
  expect(result.output).toContain("helpers (ignored): 1");
});
test.each(["ps", "codesign", "security"])("%s must succeed and produce rows", async (tool) => {
  mac.regularDiscord();
  for (const code of [1, 0]) {
    mac.file(`bin/${tool}`, `#!/bin/bash\nexit ${code}`, 0o755);
    expect((await mac.run(repo, "baseline")).exitCode).toBe(4);
    expect(existsSync(join(mac.home, ref))).toBe(false);
  }
});
test.each([
  ["bin/codesign", "#!/bin/bash\nprintf 'Identifier=\\nCDHash=\\n' >&2"],
  ["bin/codesign", "#!/bin/bash\nprintf 'Identifier=id\\nCDHash=zz\\n' >&2"],
  ["keychain", keychainRecord("discord Safe Storage")],
  ...["", "20260230000000Z", "garbage"].map((date) => [
    "keychain", [keychainRecord("discord Safe Storage", date), keychainRecord("com.discord.libdiscord.storage.integrated")].join("\n"),
  ] as const),
] as const)("does not record invalid metadata from %s: %s", async (name, data) => {
  mac.regularDiscord();
  mac.file(name, data, 0o755);
  const result = await mac.run(repo, "baseline");
  expect(result.exitCode).toBe(4);
  expect(result.output).toContain("unreadable");
  expect(existsSync(join(mac.home, ref))).toBe(false);
});
test("failed shell extraction cannot certify empty file lists", async () => {
  mac.regularDiscord();
  mac.file("bin/awk", '#!/bin/bash\n[[ "$*" == *"part=phoenix-files"* ]] && exit 2\nexec /usr/bin/awk "$@"', 0o755);
  await mac.run(repo, "baseline");
  const result = await mac.run(repo, "baseline");
  expect(result.output).toMatch(/phoenix-files: complete, [1-9]\d* -> [1-9]\d* rows/);
});
test("a broken comm cannot hide a changed file", async () => {
  const { phoenix } = mac.regularDiscord();
  await mac.run(repo, "baseline");
  mac.file("bin/comm", "#!/bin/bash\nexit 2", 0o755);
  utimesSync(join(phoenix, "Contents/MacOS/Discord"), 123, 123);
  const result = await mac.run(repo, "baseline");
  expect(result.exitCode).toBe(1);
  expect(result.output).toContain("DIFFERENT");
});
test.each(["truncated", "missing service"])("an invalid reference is incomplete: %s", async (problem) => {
  mac.regularDiscord();
  expect((await mac.run(repo, "baseline")).exitCode).toBe(0);
  const text = mac.read(ref);
  mac.file(ref, problem === "truncated" ? text.slice(0, -8) : text.replace("discord Safe Storage", ""));
  expect((await mac.run(repo, "baseline")).exitCode).toBe(4);
});

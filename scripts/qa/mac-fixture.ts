// A fake MacBook for the tests: the real CLI and the real remote scripts run against stand-in tools,
// reached through a stand-in Doriterm SDK. Nothing here touches a real Mac, application or keychain.
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";

export const KEYCHAIN_SERVICES = ["discord Safe Storage", "com.discord.libdiscord.storage.integrated"];

const SDK = `
import { appendFileSync, existsSync, linkSync, unlinkSync } from "node:fs";
const home = process.env.HOME;
const local = (text) => text === "/Applications/Discord.app" ? home + text : text.replaceAll("/usr/bin/osascript", home + "/bin/osascript");
export const connect = () => ({
  [Symbol.asyncDispose]: async () => {},
  machines: { get: async () => ({
    exec: async (argv, options) => {
      const child = Bun.spawn(argv.map(local), { env: process.env, stdin: options.stdin ?? "ignore", stdout: "pipe", stderr: "pipe" });
      const [stdout, stderr, exitCode] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
      appendFileSync(home + "/transport.log", stdout + stderr);
      return { exitCode, stdout, stderr, timedOut: false };
    },
    files: { readBytes: async (path) => {
      const bytes = await Bun.file(path).bytes();
      if (existsSync(home + "/replace-after-read")) linkSync(path, home + "/alias");
      return bytes;
    }, delete: async (path) => unlinkSync(path) },
  }) },
});
`;

/** Plays osascript: runs a JXA source against stand-in ObjC globals, and records who receives each event. */
const OSASCRIPT = `#!/usr/bin/env bun
import { appendFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
const home = process.env.HOME;
const read = (name) => readFileSync(home + "/" + name, "utf8").trim();
const deliver = (via, target) => appendFileSync(home + "/delivered.log", via + " " + target + "\\n");
const args = process.argv.slice(2);
if (args[0] !== "-l") { deliver("global", read("focus")); process.exit(0); }
const source = args[args.indexOf("-e") + 1];
const front = () => {
  const pid = read("focus");
  if (existsSync(home + "/late")) writeFileSync(home + "/focus", read("late"));
  return Number(pid);
};
const running = (pid) => existsSync(home + "/exe." + pid)
  ? { localizedName: read("exe." + pid).split("/").pop(), executableURL: { path: read("exe." + pid) },
      // Launch Services knows no launch time for a program started inside the sandbox.
      launchDate: { timeIntervalSince1970: NaN } }
  : undefined;
const size = existsSync(home + "/window-size") ? read("window-size").split("x").map(Number) : [800, 600];
const data = (length) => {
  const bytes = Buffer.alloc(length);
  return { mutableBytes: bytes, base64EncodedStringWithOptions: () => bytes.toString("base64"), subdataWithRange: ([at, n]) => bytes.subarray(at, at + n) };
};
/** proc_bsdinfo of the running program. The file "kernel" overrides single facts. */
const kernel = (pid) => existsSync(home + "/exe." + pid)
  ? { result: 136, pid, micros: 0, seconds: existsSync(home + "/restart") ? 1700000001 : 1700000000, path: read("exe." + pid),
      ...(existsSync(home + "/kernel") ? JSON.parse(read("kernel")) : {}) }
  : { result: 0, path: "" };
const resolve = (path) => typeof path === "string" && existsSync(path) ? require("node:fs").realpathSync(path) : path;
const text = (value) => ({
  stringByResolvingSymlinksInPath: resolve(value),
  dataUsingEncoding: () => ({ length: value.length * 2, bytes: value }),
});
const $ = Object.assign(text, {
  NSMutableData: { dataWithLength: data },
  NSMakeRange: (...range) => range,
  NSString: { alloc: { initWithDataEncoding: (bytes) => bytes.toString() } },
  proc_pidinfo: (pid, flavor, _, bytes) => {
    const facts = kernel(pid);
    if (flavor !== 3 || !facts.result) return 0;
    bytes.writeUInt32LE(facts.pid, 12);
    bytes.writeBigUInt64LE(BigInt(facts.seconds), 120);
    bytes.writeBigUInt64LE(BigInt(facts.micros), 128);
    return facts.result;
  },
  proc_pidpath: (pid, bytes) => bytes.write(kernel(pid).path),
  NSWorkspace: { sharedWorkspace: { get frontmostApplication() { return { processIdentifier: front() }; } } },
  NSRunningApplication: { runningApplicationWithProcessIdentifier: running },
  NSHomeDirectory: () => home,
  NSFileManager: { defaultManager: {
    attributesOfItemAtPathError: (path) => {
      const st = require("node:fs").lstatSync(path);
      return { NSFileType: st.isDirectory() ? "NSFileTypeDirectory" : st.isFile() ? "NSFileTypeRegular" : "NSFileTypeSymbolicLink",
        NSFileReferenceCount: st.nlink, NSFileOwnerAccountID: st.uid };
    },
    isExecutableFileAtPath: (path) => Boolean(require("node:fs").statSync(path).mode & 0o111),
  } },
  CGWindowListCreateImage: (_, option, id) => {
    deliver("window", option === 8 ? id / 10 : "global");
    return {};
  },
  CGImageGetWidth: () => size[0] * 2,
  CGImageGetHeight: () => size[1] * 2,
  CGColorSpaceCreateDeviceRGB: () => ({}),
  CGBitmapContextCreate: () => [],
  CGRectMake: (...rect) => rect,
  CGContextDrawImage: (canvas) => canvas.length = 0,
  CGContextSetRGBFillColor: (canvas, r, g, b, a) => canvas.black = !r && !g && !b && a === 1,
  CGContextFillRect: (canvas, rect) => canvas.push(canvas.black ? rect : null),
  CGBitmapContextCreateImage: (canvas) => canvas.slice(),
  NSBitmapImageRep: { alloc: { initWithCGImage: (pixels) => ({
    representationUsingTypeProperties: () => ({
      length: 1, writeToFileOptionsError: (file, options) => {
        writeFileSync(file, JSON.stringify(pixels), {flag: options === 2 ? "wx" : "w"}); return true;
      }
    })
  }) } },
  NSUTF16LittleEndianStringEncoding: 0,
  CGWindowListCopyWindowInfo: () => ["42", "43"].map((pid) => ({
    kCGWindowOwnerPID: Number(pid), kCGWindowNumber: Number(pid) * 10, kCGWindowLayer: 0,
    kCGWindowBounds: { X: 100, Y: 50, Width: size[0], Height: size[1] },
  })),
  CGPreflightPostEventAccess: () => !existsSync(home + "/no-permission"),
  CGPreflightScreenCaptureAccess: () => !existsSync(home + "/no-permission"),
  CGPointMake: (x, y) => ({ x, y }),
  CGEventCreateKeyboardEvent: () => ({}),
  CGEventCreateMouseEvent: () => ({}),
  CGEventSetFlags: () => {},
  CGEventSetIntegerValueField: () => {},
  CGEventKeyboardSetUnicodeString: () => {},
  CGEventPostToPid: (pid) => deliver("pid", pid),
  CGEventPost: () => deliver("global", read("focus")),
  NSTask: { launchedTaskWithLaunchPathArguments: (tool, argv) => {
    const window = argv[argv.indexOf("-l") + 1];
    deliver("window", argv.includes("-l") ? Number(window) / 10 : read("focus"));
    writeFileSync(argv[argv.length - 1], "png");
    return { waitUntilExit: null, terminationStatus: 0 };
  } },
});
const ObjC = { import: () => {}, bindFunction: () => {}, unwrap: (value) => value, deepUnwrap: (value) => value };
const run = new Function("$", "ObjC", source + "\\nreturn run;")($, ObjC);
console.log(run(args.slice(args.indexOf("--") + 1)));
`;

const TOOLS: Record<string, string> = {
  sysctl: 'printf "{ 1.00 1.00 1.00 }\\n10\\n"',
  memory_pressure: 'echo "System-wide memory free percentage: 70%"',
  df: 'printf "x\\n/dev/d 9 9 400000000 1%% /\\n"',
  lsappinfo: `if [ "$1" = front ]; then echo ASN; exit; fi
echo "    pid = $(cat "$HOME/focus")"
n=$(( $(cat "$HOME/lookups" 2>/dev/null || echo 0) + 1 )); echo $n > "$HOME/lookups"
if [ -f "$HOME/late" ] && [ $n -ge 2 ]; then cp "$HOME/late" "$HOME/focus"; fi`,
  ps: `case "$*" in
  *"-p "*) for last; do :; done; cat "$HOME/exe.$last" ;;
  *) cat "$HOME/processes" ;;
esac`,
  screencapture: `target=$(cat "$HOME/focus"); echo "global $target" >> "$HOME/delivered.log"
for last; do :; done; echo png > "$last"`,
  codesign: `[ ! -f "$HOME/codesign-fails" ] || exit 1
if [ -f "$HOME/codesign-unparsed" ]; then echo "something else" >&2; exit 0; fi
case "$*" in *phoenix-1*) role=phoenix ;; *) role=regular ;; esac
if [ -f "$HOME/$role-signature" ]; then echo Authority=Changed >&2; fi
printf "Identifier=com.example.fake\\nCDHash=0123456789abcdef0123456789abcdef01234567\\n" >&2`,
  stat: `shift 2; for path; do /usr/bin/stat -c "file\t%F\t%s\t%Y\t%n" "$path"; done`,
  security: `[ "$*" = dump-keychain ] || exit 9
[ ! -f "$HOME/security-fails" ] || exit 1
cat "$HOME/keychain"`,
};

export type FakeMac = Awaited<ReturnType<typeof fakeMac>>;

const APP = "Discord.app/Contents/MacOS/Discord";

export function keychainRecord(service: string, modified = "20260101000000Z", account = "account-canary"): string {
  return [
    'keychain: "/k"',
    'class: "genp"',
    "attributes:",
    `    0x00000007 <blob>="label of ${service}"`,
    `    "acct"<blob>="${account}"`,
    `    "mdat"<timedate>=0x32  "${modified}\\000"`,
    `    "svce"<blob>="${service}"`,
  ].join("\n");
}

export function fakeMac() {
  const root = mkdtempSync(join(tmpdir(), "fake-mac-"));
  const home = join(root, "home");
  const file = (path: string, content: string, mode = 0o644) => {
    const target = path.startsWith("/") ? path : join(home, path);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, content);
    chmodSync(target, mode);
    return target;
  };
  for (const [name, body] of Object.entries(TOOLS)) file(`bin/${name}`, `#!/bin/bash\n${body}\n`, 0o755);
  file("bin/osascript", OSASCRIPT, 0o755);
  file(".agents/skills/doriterm/scripts/sdk.ts", SDK);
  file(".cargo/bin/cargo", '#!/bin/bash\necho "cargo in $(pwd)"\n', 0o755);
  const env: NodeJS.ProcessEnv = { ...process.env, HOME: home, PATH: `${home}/bin:${process.env["PATH"]}` };
  delete env["LYRACORD_COPY"];

  /** A git checkout named `repo` holding the QA scripts and one marker file. */
  const checkout = async (name: string, scripts = import.meta.dir) => {
    const repo = join(root, name, "repo");
    mkdirSync(join(repo, "scripts/qa"), { recursive: true });
    cpSync(scripts, join(repo, "scripts/qa"), { recursive: true });
    writeFileSync(join(repo, `${name}.txt`), name);
    await Bun.$`git -C ${repo} init -q && git -C ${repo} add -A`.quiet();
    return repo;
  };

  const run = async (repo: string, ...args: string[]) => {
    const child = Bun.spawn([process.execPath, join(repo, "scripts/qa/mac.ts"), ...args], {
      env,
      stdin: "ignore",
      stdout: "pipe",
      stderr: "pipe",
    });
    const [stdout, stderr, exitCode] = await Promise.all([
      new Response(child.stdout).text(),
      new Response(child.stderr).text(),
      child.exited,
    ]);
    return { exitCode, output: stdout + stderr };
  };

  const read = (name: string) => (existsSync(join(home, name)) ? readFileSync(join(home, name), "utf8") : "");

  return {
    home,
    env,
    file,
    checkout,
    run,
    read,
    /** One `<how> <pid that received it>` line per event or capture. */
    delivered: () => read("delivered.log").split("\n").filter(Boolean),
    /** The designated copy, in front as pid 42, and another application as pid 43. */
    frontIsCopy() {
      const copy = file(`lyracord-qa/phoenix/${APP}`, "copy", 0o755);
      file("exe.42", copy);
      file("exe.43", "/Applications/Other.app/Contents/MacOS/Other");
      file("focus", "42");
      return copy;
    },
    /** A complete regular Discord: two bundles, its running process and its two keychain records. */
    regularDiscord() {
      const regular = file(`Applications/${APP}`, "regular", 0o755);
      const phoenix = file(`Library/Application Support/discord/phoenix-1/${APP}`, "phoenix-file-canary", 0o755);
      file("processes", `  871     1 Tue Dec 29 09:06:12 2026     ${phoenix}\n`);
      file(`Applications/Discord.app/Contents/private-file-canary`, "x");
      file(
        "keychain",
        [keychainRecord("NotDiscord_Tool"), ...KEYCHAIN_SERVICES.map((service) => keychainRecord(service))].join("\n"),
      );
      return { regular: join(regular, "../../.."), phoenix: join(phoenix, "../../..") };
    },
    dispose() {
      Bun.spawnSync(["chmod", "-R", "u+rwX", root]);
      rmSync(root, { recursive: true, force: true });
    },
  };
}

// Builds the managed Phoenix copy: official package, own identity, ad hoc signature. Runs on the Mac.
import { chmodSync, closeSync, existsSync, lstatSync, mkdirSync, openSync, readdirSync, readFileSync, readSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join, relative } from "node:path";
import { Readable } from "node:stream";
import { createBrotliDecompress } from "node:zlib";
import { Refusal } from "./mac-lib.ts";
import { qaPath } from "./mac-output.ts";

const MANIFEST = "https://updates.discord.com/distributions/phoenix/manifests/latest?platform=osx&arch=arm64&channel=stable";
const LSREGISTER =
  "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
const OWN_ID = "dev.lyracord.phoenix-copy";
const OWN_NAME = "Lyracord Phoenix";
/**
 * macOS refuses to open an application that asks for a newer system, so neither a double click nor a link starts
 * the copy without the sandbox. Running its program file directly, as a session does, is not affected.
 */
export const NEVER_OPENED = "99.0";
/** Everything macOS would register for the regular Discord's links, services or activities. */
const UNWANTED_KEYS = ["CFBundleURLTypes", "CFBundleDocumentTypes", "NSServices", "NSUserActivityTypes", "CoreSpotlightContinuation"];
const UNWANTED_FILES = ["Contents/embedded.provisionprofile", "Contents/CodeResources", "Contents/Resources/Metadata.appintents"];

export function tool(argv: string[], accepted: readonly number[] = [0], timeout = 300_000) {
  const result = Bun.spawnSync(argv, { stdin: "ignore", timeout });
  const output = { code: result.exitCode ?? -1, out: result.stdout.toString(), err: result.stderr.toString() };
  if (!accepted.includes(output.code)) throw new Error(`${basename(argv[0] ?? "")} exit ${output.code}: ${output.err.trim()}`);
  return output;
}

type Entry = { readonly path: string; readonly kind: "file" | "directory" | "other" };

export function walk(root: string): Entry[] {
  return readdirSync(root, { withFileTypes: true }).flatMap((entry): Entry[] => {
    const path = join(root, entry.name);
    if (entry.isDirectory()) return [{ path, kind: "directory" }, ...walk(path)];
    return [{ path, kind: entry.isFile() && lstatSync(path).nlink === 1 ? "file" : "other" }];
  });
}

/** Paths and hashes of the package's own list; anything missing, extra, linked or changed is a refusal. */
export async function verifyFiles(files: string, listed: Record<string, { New: { Sha256: string } }>): Promise<number> {
  const found = walk(files).filter((entry) => entry.kind !== "directory");
  if (found.some((entry) => entry.kind === "other")) throw new Refusal("the package contains a link or special file");
  const names = found.map((entry) => relative(files, entry.path));
  const expected = Object.keys(listed);
  if (names.length !== expected.length || names.some((name) => !(name in listed))) {
    throw new Refusal("the unpacked files are not the ones in delta_manifest.json");
  }
  for (const name of names) {
    const hash = new Bun.CryptoHasher("sha256");
    for await (const chunk of Bun.file(join(files, name)).stream()) hash.update(chunk);
    if (hash.digest("hex") !== listed[name]?.New.Sha256) throw new Refusal(`wrong hash: ${name}`);
  }
  return names.length;
}

async function unpack(sha256: string, into: string) {
  const manifest: { full: { url: string; package_sha256: string; host_version: number[] } } = JSON.parse(await (await fetch(MANIFEST)).text());
  const { full } = manifest;
  const url = new URL(full.url);
  if (full.package_sha256 !== sha256) throw new Refusal("Discord now publishes another build; verify it with the store first");
  if (url.protocol !== "https:" || !url.hostname.endsWith(".discordapp.net")) throw new Refusal("unexpected download host");
  const response = await fetch(url, { redirect: "error" });
  if (!response.ok) throw new Error(`download: HTTP ${response.status}`);
  const bytes = await response.bytes();
  if (new Bun.CryptoHasher("sha256").update(bytes).digest("hex") !== sha256) throw new Refusal("wrong package hash");
  const tar = Bun.spawn(["/usr/bin/tar", "-xf", "-", "-C", into], { stdin: "pipe", stderr: "inherit" });
  for await (const chunk of Readable.from([bytes]).pipe(createBrotliDecompress())) {
    tar.stdin.write(chunk);
    await tar.stdin.flush();
  }
  await tar.stdin.end();
  if ((await tar.exited) !== 0) throw new Error("tar failed");
  return { version: full.host_version.join("."), bytes: bytes.length };
}

function isMachO(path: string): boolean {
  const head = Buffer.alloc(4);
  const fd = openSync(path, "r");
  try {
    readSync(fd, head, 0, 4, 0);
  } finally {
    closeSync(fd);
  }
  return head.equals(Buffer.from([0xcf, 0xfa, 0xed, 0xfe]));
}

type Plist = Record<string, unknown>;
export const readPlist = (path: string): Plist => JSON.parse(tool(["/usr/bin/plutil", "-convert", "json", "-o", "-", path]).out);

/** The copy's own identity. The usage texts for camera, microphone and screen stay as they are. */
export function ownIdentity(plist: Plist, environment: Record<string, string>): Plist {
  const id = plist["CFBundleIdentifier"];
  if (typeof id !== "string" || !/^com\.hnc\.Discord(\.|$)/.test(id)) return plist;
  const own: Plist = Object.fromEntries(Object.entries(plist).filter(([key]) => !UNWANTED_KEYS.includes(key)));
  own["CFBundleIdentifier"] = id.replace("com.hnc.Discord", OWN_ID);
  for (const key of ["CFBundleName", "CFBundleDisplayName"]) own[key] = String(plist[key]).replace("Discord", OWN_NAME);
  if (id === "com.hnc.Discord") {
    own["LSEnvironment"] = { ...Object(plist["LSEnvironment"]), ...environment };
    own["LSMinimumSystemVersion"] = NEVER_OPENED;
  }
  return own;
}

/** Only entitlements that need no Apple profile survive. Library validation would reject ad hoc libraries. */
export function ownEntitlements(original: Plist): Plist {
  const kept = Object.entries(original).filter(([key]) => /^com\.apple\.security\.(device|cs|network)\./.test(key));
  return { ...Object.fromEntries(kept), "com.apple.security.cs.disable-library-validation": true };
}

function entitlements(path: string): Plist {
  const { out } = tool(["/usr/bin/codesign", "-d", "--entitlements", "-", "--xml", path]);
  if (!out.trim()) return {};
  const result = Bun.spawnSync(["/usr/bin/plutil", "-convert", "json", "-o", "-", "-"], { stdin: Buffer.from(out) });
  return JSON.parse(result.stdout.toString());
}

function writePlist(path: string, value: Plist) {
  writeFileSync(path, JSON.stringify(value));
  tool(["/usr/bin/plutil", "-convert", "xml1", path]);
}

const depth = (path: string) => path.split("/").length;
const mainOf = (bundle: string) => {
  const nested = join(bundle, "Contents/Info.plist");
  const plist = lstatSync(nested, { throwIfNoEntry: false }) ? nested : join(bundle, "Resources/Info.plist");
  const name = String(readPlist(plist)["CFBundleExecutable"]);
  return plist === nested ? join(bundle, "Contents/MacOS", name) : join(bundle, name);
};

/** Every signed unit from the inside out: loose code first, then bundles, the application last. */
function units(app: string) {
  const entries = walk(app);
  const bundles = [app, ...entries.filter((e) => e.kind === "directory" && /\.(app|framework)$/.test(e.path)).map((e) => e.path)];
  const mains = new Map(bundles.map((bundle) => [mainOf(bundle), bundle]));
  const code = entries.filter((e) => e.kind === "file" && isMachO(e.path)).map((e) => e.path);
  const byDepth = (a: string, b: string) => depth(b) - depth(a);
  return { code, order: [...code.filter((path) => !mains.has(path)).sort(byDepth), ...bundles.sort(byDepth)] };
}

export function folders(name: string) {
  const root = join(homedir(), "lyracord-qa", name);
  const run = join(root, "run");
  const app = join(root, "Discord.app");
  return { name, root, run, app, main: join(app, "Contents/MacOS/Discord") };
}
export type Folders = ReturnType<typeof folders>;

export const environment = ({ run }: Pick<Folders, "run">) => ({
  HOME: join(run, "home"),
  TMPDIR: join(run, "tmp"),
  LIBDISCORD_DATA_DIR: join(run, "data"),
  DISCORD_DESKTOP_UPDATER: "0",
});

/** Outside a session nobody can start the copy by accident: its program is not executable. */
export const lock = ({ main }: Pick<Folders, "main">) => chmodIfThere(main, 0o600);
export const unlock = ({ main }: Pick<Folders, "main">) => chmodIfThere(main, 0o700);
const chmodIfThere = (path: string, mode: number) => existsSync(path) && chmodSync(path, mode);

export function makeRunFolders({ name }: Folders) {
  for (const part of ["home", "tmp", "data"]) qaPath(`${name}/run/${part}`, "ensure");
}

function rebrand(app: string, work: string, env: Record<string, string>) {
  const { code, order } = units(app);
  const rights = new Map(code.map((path) => [path, entitlements(path)]));
  for (const unwanted of UNWANTED_FILES) rmSync(join(app, unwanted), { recursive: true, force: true });
  for (const entry of walk(app)) if (basename(entry.path) === "_CodeSignature") rmSync(entry.path, { recursive: true });
  for (const { path, kind } of walk(app)) {
    if (kind === "file" && basename(path) === "Info.plist") writePlist(path, ownIdentity(readPlist(path), env));
  }
  const file = join(work, "entitlements.plist");
  for (const unit of order) {
    const main = code.includes(unit) ? unit : mainOf(unit);
    const executable = /\/MacOS\//.test(main) && !main.endsWith(".dylib");
    const argv = ["/usr/bin/codesign", "--force", "--sign", "-", "--options", "runtime", "--timestamp=none"];
    if (executable) {
      writePlist(file, ownEntitlements(rights.get(main) ?? {}));
      argv.push("--entitlements", file);
    }
    tool([...argv, unit]);
  }
}

const summary = ({ code, err, out }: ReturnType<typeof tool>) => `exit ${code}: ${(err + out).trim().split("\n").slice(-3).join(" | ")}`;

export async function prepare(sha256: string, to: Folders, log: (line: string) => void): Promise<void> {
  mkdirSync(qaPath(to.name, "absent"), { mode: 0o700 });
  writeFileSync(join(to.root, ".metadata_never_index"), "");
  const incoming = join(to.root, "incoming");
  mkdirSync(incoming);
  const { version, bytes } = await unpack(sha256, incoming);
  log(`package ${version}: ${bytes} bytes, SHA-256 as pinned`);
  const marks = tool(["/usr/bin/xattr", "-r", incoming]).out.split("\n").filter((line) => line.endsWith("com.apple.quarantine"));
  log(`quarantine marks found: ${marks.length}`);
  if (marks.length) tool(["/usr/bin/xattr", "-r", "-d", "com.apple.quarantine", incoming]);
  const { files } = await Bun.file(join(incoming, "delta_manifest.json")).json();
  log(`files matching delta_manifest.json: ${await verifyFiles(join(incoming, "files"), files)}`);
  const app = join(incoming, "files/Discord.app");
  log(`untouched, codesign --verify --deep --strict: ${summary(tool(["/usr/bin/codesign", "--verify", "--deep", "--strict", app], [0, 1, 3]))}`);
  log(`untouched, spctl --assess: ${summary(tool(["/usr/sbin/spctl", "--assess", "--type", "execute", "-vv", app], [0, 1, 3]))}`);
  rebrand(app, incoming, environment(to));
  renameSync(app, to.app);
  rmSync(incoming, { recursive: true });
  makeRunFolders(to);
  lock(to);
}

/** Changes one byte of a resource and signs the application again, as a new version would. */
export function resign({ app, root }: Folders): void {
  const notices = join(app, "Contents/Resources/ThirdPartyNotices.html");
  const bytes = readFileSync(notices);
  const last = bytes.length - 1;
  bytes[last] = bytes[last] === 0x0a ? 0x20 : 0x0a;
  writeFileSync(notices, bytes);
  const file = join(root, "entitlements.plist");
  writePlist(file, entitlements(join(app, "Contents/MacOS/Discord")));
  tool(["/usr/bin/codesign", "--force", "--sign", "-", "--options", "runtime", "--timestamp=none", "--entitlements", file, app]);
  rmSync(file);
}

/** Every trace of Discord's identity that macOS acts on. Empty means none. */
export function identityProblems(files: readonly { path: string; plist?: Plist; signature?: string; rights?: Plist }[]): string[] {
  const problems: string[] = [];
  for (const { path, plist, signature = "", rights = {} } of files) {
    if (plist && /com\.hnc|53Q6R32WPB/.test(JSON.stringify(plist))) problems.push(`${path}: Discord identifier in the property list`);
    for (const key of UNWANTED_KEYS) if (plist && key in plist) problems.push(`${path}: ${key}`);
    if (signature && (!/^Signature=adhoc$/m.test(signature) || !/^TeamIdentifier=not set$/m.test(signature) || /com\.hnc/.test(signature))) {
      problems.push(`${path}: signature is not ad hoc and own`);
    }
    for (const key of Object.keys(rights)) {
      if (!/^com\.apple\.security\.(device|cs|network)\./.test(key)) problems.push(`${path}: entitlement ${key}`);
    }
  }
  return problems;
}

export function registrations(dump: string, root: string): string[] {
  return dump.split(/^-{20,}$/m).filter((record) => record.includes(root) || record.includes(OWN_ID));
}

/** macOS keeps a plain record of every application that ran. Only one that offers to open something is a problem. */
export const claims = (records: readonly string[]) => records.filter((record) => /^(claimed|bindings:)/m.test(record));

export function inspect(copy: Folders, log: (line: string) => void): number {
  const { app, root } = copy;
  const local = (path: string) => relative(app, path) || "Discord.app";
  const plists = walk(app).filter((e) => basename(e.path) === "Info.plist").map(({ path }) => ({ path: local(path), plist: readPlist(path) }));
  const code = units(app).code.map((path) => ({
    path: local(path),
    signature: tool(["/usr/bin/codesign", "-dv", "--verbose=4", path]).err,
    rights: entitlements(path),
  }));
  for (const { path, plist } of plists) log(`${path}: ${plist["CFBundleIdentifier"]}, ${plist["CFBundleName"]}`);
  for (const { path, signature, rights } of code) {
    const field = (name: string) => new RegExp(`^${name}=(.*)$`, "m").exec(signature)?.[1];
    log(`${path}: ${field("Identifier")}, ${field("Signature")}, team ${field("TeamIdentifier")}, ${Object.keys(rights).join(" ") || "no entitlement"}`);
  }
  const problems = identityProblems([...plists, ...code]);
  const leftovers = UNWANTED_FILES.filter((path) => lstatSync(join(app, path), { throwIfNoEntry: false }));
  const start = inspectSignature(copy);
  log(`signature valid and never opened by a double click: ${start || "yes"}`);
  const known = registrations(tool([LSREGISTER, "-dump"]).out, root);
  log(`Launch Services records for the copy: ${known.length}, claiming links or files: ${claims(known).length}`);
  for (const problem of [...problems, ...leftovers]) log(`PROBLEM ${problem}`);
  return problems.length + leftovers.length + claims(known).length === 0 && !start ? 0 : 1;
}

/** Why the copy must not be started as it is, or nothing. */
export function inspectSignature({ app }: Folders): string {
  const { code } = tool(["/usr/bin/codesign", "--verify", "--deep", "--strict", app], [0, 1, 3]);
  if (code) return "the signature of the copy is not valid: prepare it again";
  const version = readPlist(join(app, "Contents/Info.plist"))["LSMinimumSystemVersion"];
  return version === NEVER_OPENED ? "" : "the copy could be opened by a double click: prepare it again";
}

export const cdHash = ({ app }: Pick<Folders, "app">) => /^CDHash=([\da-f]{40})$/m.exec(tool(["/usr/bin/codesign", "-dv", "--verbose=4", app]).err)?.[1] ?? "";
export const isRegistered = (app: string) => registrations(tool([LSREGISTER, "-dump"]).out, app).some((record) => record.includes(app));
export const unregister = (app: string) => tool([LSREGISTER, "-u", app]);

// What each command does, over a Remote so tests can stand in for the Mac.
import { closeSync, constants, fstatSync, lstatSync, openSync, readFileSync, realpathSync } from "node:fs";
import { join } from "node:path";
import { parts } from "./mac-baseline.ts";
import { type ExecResult, type InputAction, type Mask, Refusal, remoteBash } from "./mac-lib.ts";
import { BASELINE, RUN_IN_FOLDER, SHOT_FILE, SYNC_FOLDER } from "./mac-scripts.ts";

export type ExecOptions = { readonly timeoutSeconds: number; readonly stdin?: Uint8Array };

export type Remote = {
  exec(argv: readonly string[], options: ExecOptions): Promise<ExecResult>;
  read(path: string): Promise<Uint8Array>;
};

const QUICK = 60;
/** hc ends a command and everything it started after at most 600 s. */
const LONG = 600;

/** For the script's own steps: a failure there is an error, unlike the exit code of a user's program. */
async function step(remote: Remote, script: string, args: readonly string[], options: Partial<ExecOptions> = {}) {
  const result = await remote.exec(remoteBash(script, args), { timeoutSeconds: QUICK, ...options });
  // The scripts exit 3 only to refuse, with the reason on stderr.
  if (result.exitCode === 3) throw new Refusal(result.stderr.trim());
  if (result.exitCode !== 0 || result.timedOut || result.truncated) {
    const why = result.timedOut ? "timed out" : result.truncated ? "output was cut" : `exit ${result.exitCode}`;
    throw new Error(`remote step failed (${why}): ${result.stderr.trim()}`);
  }
  return result.stdout;
}

const DIRECTORY = constants.O_RDONLY | constants.O_DIRECTORY | constants.O_NOFOLLOW;

// Linux: resolve one component at a time relative to an open directory, never by reopening
// a checked pathname. The leaf descriptor supplies both the mode and the archived bytes.
function readTracked(parent: number, components: readonly string[]): { bytes: Buffer; executable: boolean } | undefined {
  const [component, ...rest] = components;
  if (!component || component === "." || component === "..") throw new Refusal("invalid index path");
  const path = `/proc/self/fd/${parent}/${component}`;
  const before = lstatSync(path, { throwIfNoEntry: false });
  if (!before) return undefined; // Locally deleted file or directory.
  if (rest.length ? !before.isDirectory() : !before.isFile()) throw new Refusal("unsafe tracked path");
  const flags = rest.length ? DIRECTORY : constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK;
  const fd = openSync(path, flags);
  try {
    const opened = fstatSync(fd);
    if (opened.dev !== before.dev || opened.ino !== before.ino) throw new Refusal("tracked path changed during sync");
    if (rest.length) return readTracked(fd, rest);
    if (!opened.isFile()) throw new Refusal("sync requires regular tracked files");
    return { bytes: readFileSync(fd), executable: (opened.mode & 0o111) !== 0 };
  } finally {
    closeSync(fd);
  }
}

export async function trackedArchive(repo: string) {
  const root = realpathSync.native(repo);
  const list = async (...flags: string[]) => {
    const output = await Bun.$`git -C ${root} ls-files -z ${flags}`.quiet().arrayBuffer();
    return new TextDecoder("utf-8", { fatal: true }).decode(output).split("\0").filter(Boolean);
  };
  const files = new Map<string, Buffer>();
  const executables: string[] = [];
  const fd = openSync(root, DIRECTORY);
  try {
    const entries = await list("--stage");
    for (const entry of entries) {
      const name = /^100(?:644|755) [\da-f]+ 0\t(.+)$/s.exec(entry)?.[1];
      if (!name) throw new Refusal("sync requires regular, unconflicted Git entries");
      const file = readTracked(fd, name.split("/"));
      if (!file) continue;
      files.set(name, file.bytes);
      if (file.executable) executables.push(name);
    }
  } catch (error) {
    if (error instanceof Error && "code" in error && ["ELOOP", "ENOTDIR", "ENOENT"].includes(String(error.code))) {
      throw new Refusal("tracked path changed during sync");
    }
    throw error;
  } finally {
    closeSync(fd);
  }
  if (!files.size) throw new Refusal("no tracked file to send");
  const untracked = await list("-o", "--exclude-standard");
  const bytes = await new Bun.Archive(Object.fromEntries(files), { compress: "gzip" }).bytes();
  return { bytes, untracked: untracked.length, manifest: JSON.stringify({ count: files.size, executables }) };
}

export type Folder = { readonly todo: string; readonly checkout: string };

export async function syncFolder(
  remote: Remote,
  { bytes, untracked, manifest }: Awaited<ReturnType<typeof trackedArchive>>,
  { todo, checkout }: Folder,
): Promise<string> {
  const count = await step(remote, SYNC_FOLDER, [todo, checkout, manifest], { stdin: bytes, timeoutSeconds: LONG });
  const skipped = untracked === 0 ? "" : `; ${untracked} untracked files were NOT sent (git add them)`;
  return `synced ${count.trim()} tracked files to ~/lyracord-qa/${todo}${skipped}`;
}

export function runInFolder(remote: Remote, { todo, checkout }: Folder, argv: readonly string[]): Promise<ExecResult> {
  return remote.exec(remoteBash(RUN_IN_FOLDER, [todo, checkout, ...argv]), { timeoutSeconds: LONG });
}

/** The one process shot and input may act on. */
export type Target = { readonly session: string; readonly designated: string };

type GuardAction = InputAction | { readonly kind: "identify" } | { readonly kind: "shot"; readonly file: string; readonly masks: readonly Mask[]; readonly signIn: boolean };

/** Checks and acts in one remote process (mac-guard.jxa.js). Returns the file a capture wrote. */
async function guarded(remote: Remote, target: Target, action: GuardAction): Promise<string | undefined> {
  const source = await Bun.file(join(import.meta.dir, "mac-guard.jxa.js")).text();
  const request = JSON.stringify({ ...target, action });
  const result = await remote.exec(["/usr/bin/osascript", "-l", "JavaScript", "-e", source, "--", request], {
    timeoutSeconds: QUICK,
  });
  // Script errors can quote paths from the Mac, so only the status is passed on.
  if (result.exitCode !== 0 || result.timedOut) {
    throw new Refusal(`the guard failed (exit ${result.exitCode}); nothing may be assumed to have been sent`);
  }
  const reply: { done?: boolean; reason?: string; file?: string; session?: string } = JSON.parse(result.stdout);
  if (reply.done !== true) throw new Refusal(reply.reason ?? "the guard gave no answer");
  return action.kind === "identify" ? reply.session : reply.file;
}

export async function identify(remote: Remote, target: Target): Promise<string> {
  const session = await guarded(remote, target, { kind: "identify" });
  if (!session) throw new Refusal("missing process identity");
  return session;
}

export async function sendInput(remote: Remote, target: Target, action: InputAction): Promise<void> {
  await guarded(remote, target, action);
}

export async function takeShot(remote: Remote, target: Target, masks: readonly Mask[], signIn: boolean): Promise<Uint8Array> {
  const name = `shot-${Bun.randomUUIDv7()}.png`;
  await step(remote, SHOT_FILE, [name, "prepare"]);
  const file = await guarded(remote, target, { kind: "shot", masks, signIn, file: `~/lyracord-qa/${name}` });
  if (!file?.endsWith(`/lyracord-qa/${name}`)) throw new Error("unexpected capture file");
  try {
    await step(remote, SHOT_FILE, [name, "read"]);
    return await remote.read(file);
  } finally {
    await step(remote, SHOT_FILE, [name, "remove"]);
  }
}

export type BaselineRoots = { readonly regular: string; readonly profile?: string };

const RESULTS = {
  recorded: { code: 0, text: "recorded as the reference" },
  equal: { code: 0, text: "EQUAL on the covered parts; profile data is not covered" },
  different: { code: 1, text: "DIFFERENT" },
  incomplete: { code: 4, text: "INCOMPLETE: a required part could not be read; nothing was compared as equal" },
};

function summary(value: unknown) {
  if (!value || typeof value !== "object" || !("count" in value) || !("digest" in value) ||
      typeof value.count !== "number" || !Number.isSafeInteger(value.count) || value.count <= 0 ||
      typeof value.digest !== "string" || !/^[0-9a-f]{64}$/.test(value.digest)) throw new Error("invalid summary");
  return { count: value.count, digest: value.digest };
}

export async function baseline(remote: Remote, name: string, roots: BaselineRoots) {
  const reply = await remote.exec(remoteBash(BASELINE, [name, roots.regular, roots.profile ?? ""]), { timeoutSeconds: 300 });
  const lines = ["profile-data: NOT COVERED"];
  try {
    if (reply.exitCode !== 0 || reply.timedOut || reply.truncated || reply.signal !== undefined) throw new Error();
    const data = JSON.parse(reply.stdout);
    if (!Number.isSafeInteger(data.helpers) || data.helpers < 0) throw new Error("invalid reply");
    let incomplete = false;
    let changed = false;
    for (const part of parts) {
      const item = data.report[part];
      if (typeof item.error === "string" && /^[a-z-]+$/.test(item.error)) {
        lines.push(`${part}: unreadable (${item.error})`);
        incomplete = true;
        continue;
      }
      const current = summary(item.current);
      const before = item.before === undefined ? undefined : summary(item.before);
      if (before) {
        const different = before.count !== current.count || before.digest !== current.digest;
        if (different !== item.difference) throw new Error("inconsistent comparison");
        if (different) changed = true;
      }
      if (data.result !== "incomplete" && Boolean(before) === (data.result === "recorded")) throw new Error("missing comparison");
      const counts = before ? `${before.count} -> ${current.count}` : current.count;
      const digest = current.digest.slice(0, 16);
      const hashes = before ? `${before.digest.slice(0, 16)} -> ${digest}` : digest;
      lines.push(`${part}: complete, ${counts} rows, ${hashes}${item.difference ? ", DIFFERENT" : ""}`);
    }
    const verdict = incomplete ? "incomplete" : changed ? "different" : data.result === "recorded" ? "recorded" : "equal";
    if (verdict !== data.result) throw new Error("inconsistent verdict");
    const result = RESULTS[verdict];
    return { code: result.code, lines: [...lines, `helpers (ignored): ${data.helpers}`, `baseline ${name}: ${result.text}`] };
  } catch (error) {
    if (!(error instanceof Error)) throw error;
    return { code: 4, lines: [...lines, `baseline ${name}: INCOMPLETE (reference unreadable, comparison failed or no valid response)`] };
  }
}

// Where a visit lies, what its go-ahead values are bound to, and what its watcher writes down. Runs on the Mac.
import { existsSync, readdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { cdHash, type Folders, tool } from "./mac-copy-bundle.ts";
import { type Bound, sha256 } from "./mac-copy-consent.ts";
import { type Known, runs } from "./mac-copy-watchdog.ts";
import { Refusal } from "./mac-lib.ts";
import { qaPath } from "./mac-output.ts";

/** `run` is the client's data folder. */
export type Place = Folders;

export function visitPlace(): Place {
  const root = qaPath("visit", "ensure");
  const app = join(root, "client/Lyracord Phoenix.app");
  return { name: "visit", root, run: join(root, "discord"), app, main: join(app, "Contents/MacOS/Lyracord Phoenix") };
}

/** Everything that runs from the visit's folder: the copy, one that is being made, and the launcher. */
export const everything = ({ root }: Place) => ({ app: root });

export const launchLog = ({ root }: Place) => join(root, "visit-launch.log");
export const launchSaid = (place: Place) => (existsSync(launchLog(place)) ? readFileSync(launchLog(place), "utf8") : "");

/** For todo 29, in a library with test switches. Given on the command of a step, as in `env NAME=value bun ...`. */
const SWITCHES = ["LYRACORD_QA_SELF_TEST", "LYRACORD_QA_MISSING"];

/** As the user's own terminal would start it. Two are for a stand-in, and mac.ts never passes them on. */
export function environment({ root }: Place): NodeJS.ProcessEnv {
  const temporary = Bun.spawnSync(["/usr/bin/getconf", "DARWIN_USER_TEMP_DIR"]).stdout.toString().trim();
  const env: NodeJS.ProcessEnv = { HOME: homedir(), PATH: "/usr/bin:/bin", LANG: "en_US.UTF-8", TMPDIR: temporary, LYRACORD_HOME: root };
  for (const name of ["USER", "LYRACORD_BACKGROUND", "LYRACORD_QA_CLIENT", ...SWITCHES]) if (process.env[name]) env[name] = process.env[name];
  return env;
}

export const lyracord = ({ root }: Place, args: readonly string[]) => [join(root, "bin/lyracord"), "launch", ...args];

export type Watch = Known & {
  readonly state: "waiting" | "running" | "ended" | "stopped";
  /** Why it ended the copy, or nothing. */
  readonly reason: string;
  readonly looks: number;
  /** When the copy was first seen, or 0. */
  readonly since: number;
};
export const watchFile = ({ root }: Place) => join(root, "visit-watch.json");
export const readWatch = (place: Place): Watch | undefined =>
  existsSync(watchFile(place)) ? JSON.parse(readFileSync(watchFile(place), "utf8")) : undefined;
export const isLooking = (watch: Watch | undefined) =>
  watch !== undefined && (watch.state === "waiting" || watch.state === "running") && runs(watch);

/** Nobody sees it half written. */
export function replace(path: string, content: string): void {
  writeFileSync(`${path}.tmp`, content, { mode: 0o600 });
  renameSync(`${path}.tmp`, path);
}

/** What a step would run: every program of the visit, the builds in its store, the copy if there is one, and the words given. */
export function visitIdentity(place: Place, words: readonly string[]): Bound {
  const hash = (path: string) => (existsSync(join(place.root, path)) ? sha256(readFileSync(join(place.root, path))) : "");
  const store = "phoenix/osx-arm64";
  const builds = existsSync(join(place.root, store)) ? readdirSync(join(place.root, store)).sort() : [];
  return {
    words: JSON.stringify(words),
    switches: JSON.stringify(SWITCHES.map((name) => process.env[name] ?? "")),
    launcher: hash("bin/lyracord"),
    library: hash("lib/liblyracord.dylib"),
    guard: hash("lib/liblyracordguard.dylib"),
    helper: hash("libexec/lyracord-wasm-compiler"),
    builds: JSON.stringify(builds.map((build) => [build, hash(`${store}/${build}/build.json`)])),
    copy: existsSync(place.app) ? signature(place) : "",
  };
}

/** Verified first: the hash alone is only what the file claims. */
function signature(place: Place): string {
  if (tool(["/usr/bin/codesign", "--verify", "--deep", "--strict", place.app], [0, 1, 3]).code) {
    throw new Refusal("the signature of the copy is not valid, so it has no go-ahead value");
  }
  return cdHash(place);
}

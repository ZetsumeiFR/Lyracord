// What a session looks at while the copy runs, and the one place that decides whether it has to stop.
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import type { Folders } from "./mac-copy-bundle.ts";
import type { Process } from "./mac-copy-processes.ts";

const REGULAR_APP = "/Applications/Discord.app";

export type Roots = { readonly regular: string; readonly home: string };
export const realRoots = (): Roots => ({ regular: join(homedir(), "Library/Application Support/discord"), home: homedir() });

export type Observation = {
  /** The signal that asked the script to end, or nothing. */
  readonly signal: string;
  readonly watchdogRuns: boolean;
  /** How the copy ended, or nothing while it runs. */
  readonly ended: string;
  readonly otherResponsible: boolean;
  readonly passwordDialogs: number;
  readonly updaterAtWork: boolean;
  readonly forbiddenFiles: number;
  readonly foreignPrograms: number;
  readonly regularRestarted: boolean;
  readonly surroundingsChanged: boolean;
  readonly dataFolderUnused: boolean;
};

/** The reason to stop the copy now, or nothing. */
export function verdict(seen: Observation): string {
  if (seen.forbiddenFiles) return `${seen.forbiddenFiles} forbidden files are open in the copy`;
  if (seen.regularRestarted) return "the regular Discord started, ended or restarted";
  if (seen.surroundingsChanged) return "/Applications or the login items changed";
  if (seen.otherResponsible) return "macOS counts the copy as part of another program";
  if (seen.foreignPrograms) return "the copy started a program from outside its folder";
  if (seen.passwordDialogs) return "a password or keychain dialog is open";
  if (seen.updaterAtWork) return "an updater is at work";
  if (seen.dataFolderUnused) return "the copy does not use its data folder";
  if (!seen.watchdogRuns) return "the watchdog ended";
  if (seen.signal) return `the script was asked to end (${seen.signal})`;
  if (seen.ended) return `the copy ended by itself (${seen.ended})`;
  return "";
}

/** Files in lsof -Fn output that belong to the regular Discord or to a keychain. */
export function leaks(lsof: string, roots: Roots): string[] {
  const forbidden = [roots.regular, REGULAR_APP, join(roots.home, "Library/Keychains"), "/Library/Keychains"];
  return lsof.split("\n").filter((line) => line.startsWith("n")).map((line) => line.slice(1))
    .filter((path) => forbidden.some((root) => `${path}/`.toLowerCase().startsWith(`${root}/`.toLowerCase())));
}

export const regularMains = (list: readonly Process[], roots: Roots) =>
  list.filter(({ path }) => path.endsWith("/Contents/MacOS/Discord") && (path.startsWith(`${roots.regular}/`) || path.startsWith(`${REGULAR_APP}/`)))
    .map(({ pid }) => pid).sort().join(" ");

export const surroundings = () =>
  JSON.stringify([
    readdirSync("/Applications").sort(),
    readdirSync(join(homedir(), "Library/LaunchAgents")).sort(),
    existsSync(REGULAR_APP) ? [statSync(REGULAR_APP).ino, statSync(REGULAR_APP).mtimeMs] : [],
  ]);

export const passwordDialogs = (list: readonly Process[]) => list.filter(({ path }) => path.endsWith("/SecurityAgent")).length;

const LOGS = ["discord-desktop.log", "libdiscord.log"];
const PERMISSION_STATES = /^(audio|camera|microphone|screen|notifications?)$/;

/**
 * What a start showed, as fixed words and counts. Log fields can name accounts, servers and people,
 * so only messages from this list are recognised and none of their text is passed on.
 */
export function summarize(log: string, preferences: string): { facts: string[]; updaterAtWork: boolean } {
  const messages = log.split("\n").flatMap((line): string[] => {
    try {
      const message: unknown = JSON.parse(line).message;
      return typeof message === "string" ? [message] : [];
    } catch {
      return []; // The last line may be half written.
    }
  });
  const count = (pattern: RegExp) => messages.filter((message) => pattern.test(message)).length;
  const states = /"libdiscord\.native_permission_states":\s*"((?:[^"\\]|\\.)*)"/.exec(preferences)?.[1];
  const permissions = Object.entries(states === undefined ? {} : JSON.parse(JSON.parse(`"${states}"`)))
    .filter(([name, state]) => PERMISSION_STATES.test(name) && /^[a-z_]{1,20}$/i.test(String(state)))
    .map(([name, state]) => `${name} ${state}`);
  const updating = count(/^updater: (staged|download|unpack|applying|installing|checking the swap)/);
  return {
    facts: [
      `sign-in screen: ${count(/^first screen \(login\)/)}, home screen: ${count(/^first screen \(home\)/)}, signed in: ${count(/^signed in: READY/)}`,
      `tried to move to /Applications: ${count(/^Moving to Application folder/)}`,
      `web view messages: ${count(/^webview: /)}, captcha messages: ${count(/captcha/i)}`,
      `updater at work: ${updating}, access gate messages: ${count(/access gate/i)}`,
      `permissions in the client's own file, which was wrong in start C: ${permissions.join(", ") || "none written"}`,
    ],
    updaterAtWork: updating > 0,
  };
}

export const readLogs = ({ run }: Folders) =>
  LOGS.map((name) => join(run, "data/logs", name)).filter((path) => existsSync(path)).map((path) => readFileSync(path, "utf8")).join("\n");

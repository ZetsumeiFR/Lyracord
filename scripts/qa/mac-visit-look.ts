// What a visit looks at, and what counts as unexpected. No part of it needs a Mac.
import { leaks, type Roots } from "./mac-copy-watch.ts";

/**
 * What the copy may have open in the user's real home, besides Lyracord's own folder. macOS keeps the first five for every
 * application, by its identifier. The last is the user's keychain, in which the copy has records of its own.
 */
export const EXPECTED = [
  "Library/Preferences/dev.lyracord.phoenix*",
  "Library/HTTPStorages/dev.lyracord.phoenix*",
  "Library/Caches/dev.lyracord.phoenix*",
  "Library/WebKit/dev.lyracord.phoenix*",
  "Library/Saved Application State/dev.lyracord.phoenix*",
  "Library/Keychains/login.keychain-db",
] as const;

const below = (path: string, folder: string) => `${path}/`.toLowerCase().startsWith(`${folder}/`.toLowerCase());
const expected = (path: string, home: string) =>
  EXPECTED.some((each) => (each.endsWith("*") ? path.startsWith(`${home}/${each.slice(0, -1)}`) : path === `${home}/${each}`));
/** Certificates of this Mac, which every program may read to check a connection. It has no record of Discord's. */
const SYSTEM_KEYCHAIN = "/Library/Keychains/System.keychain";

/**
 * The first open file that must not be, from `lsof -Fn`, or nothing. Names can be private, so of an unknown file only its
 * place in the library is shown, or the first folder.
 */
export function unexpected(lsof: string, root: string, roots: Roots): string {
  const { home } = roots;
  const leaked = leaks(lsof, roots).filter((path) => !expected(path, home) && path !== SYSTEM_KEYCHAIN);
  if (leaked.some((path) => !/\/Keychains(\/|$)/i.test(path))) return "a file of the regular Discord is open in the copy";
  if (leaked.some((path) => !below(path, home))) return "a keychain of this Mac is open in the copy";
  const files = lsof.split("\n").filter((line) => line.startsWith("n/")).map((line) => line.slice(1));
  const other = files.find((path) => path !== home && below(path, home) && !below(path, root) && !expected(path, home));
  if (!other) return "";
  const parts = other.slice(home.length + 1).split("/");
  return `an unexpected file of the home is open in the copy: ~/${parts.slice(0, parts[0] === "Library" ? 3 : 1).join("/")} ...`;
}

/** The processes that `lsof -Fn` says nothing about. It names each that it could look at, in a line of its own. */
export const unseen = (lsof: string, pids: readonly number[]) => {
  const named = new Set(lsof.split("\n").filter((line) => /^p\d+$/.test(line)).map((line) => Number(line.slice(1))));
  return pids.filter((pid) => !named.has(pid));
};

/** Crash reports by the name of the program, which is all that macOS sorts them by. */
export function countCrashes(files: readonly string[]): Record<string, number> {
  const counts: Record<string, number> = {};
  for (const file of files) {
    const name = /^(.+?)[-_]\d{4}-\d\d-\d\d-\d{6}/.exec(file)?.[1];
    if (name) counts[name] = (counts[name] ?? 0) + 1;
  }
  return counts;
}

/** What may be shown of them: which other programs the user has is private. */
export function ownCrashes(counts: Readonly<Record<string, number>>): Record<string, number> {
  const own: Record<string, number> = { others: 0 };
  for (const [name, count] of Object.entries(counts)) {
    const shown = /^(Discord|Lyracord)/.test(name) ? name : "others";
    own[shown] = (own[shown] ?? 0) + count;
  }
  return own;
}

export type Surroundings = {
  readonly crashes: Record<string, number>;
  readonly entries: Record<string, readonly string[]>;
  /** The program for Discord's links. */
  readonly links: string;
};

/** What is new since the visit began. Names of others are only counted, because they can be private. */
export function changes(before: Surroundings, now: Surroundings): string[] {
  const lines: string[] = [];
  const fresh = Object.entries(now.crashes).map(([name, count]) => [name, Math.max(0, count - (before.crashes[name] ?? 0))] as const);
  const { others = 0, ...own } = ownCrashes(Object.fromEntries(fresh));
  for (const [name, more] of Object.entries(own)) if (more) lines.push(`${more} new crash reports of ${name}`);
  if (others) lines.push(`${others} new crash reports of other programs`);
  for (const [folder, names] of Object.entries(now.entries)) {
    const fresh = names.filter((name) => !before.entries[folder]?.includes(name));
    const own = fresh.filter((name) => name.startsWith("dev.lyracord."));
    lines.push(...own.map((name) => `new in ${folder}: ${name}`));
    if (fresh.length > own.length) lines.push(`new in ${folder}: ${fresh.length - own.length} of other programs`);
  }
  if (now.links !== before.links) lines.push("ANOTHER PROGRAM OPENS DISCORD'S LINKS NOW");
  return lines;
}

/** The names of Lyracord's and Discord's records in `security dump-keychain`, which shows no secret. Accounts are left out. */
export function recordNames(dump: string): string[] {
  const names = [...dump.matchAll(/^\s*"svce"<blob>="([^"]+)"$/gm)].map(([, name = ""]) => name);
  return names.filter((name) => /^(dev\.lyracord\.|com\.discord\.|discord )/.test(name)).sort();
}

type Part = { readonly state: string; readonly reason?: string | null };
type Status = {
  readonly healthy: boolean;
  readonly panics: { readonly count: number };
  readonly sites: readonly Part[];
  readonly shared: readonly (Part & { readonly name: string })[];
  readonly self_test?: Readonly<Record<string, unknown>>;
};

/** What the library wrote into status.json, as far as a visit asks for it. Nothing of it is the user's. */
export function describeStatus({ healthy, panics, sites, shared, self_test }: Status): string[] {
  const parts = shared.map(({ name, state, reason }) => `${name}: ${state}${reason ? `, ${reason}` : ""}`);
  return [
    `sites in status.json: ${sites.length}, active: ${sites.filter(({ state }) => state === "active").length}`,
    `healthy: ${healthy ? "yes" : "not yet"}, panics: ${panics.count}`,
    ...parts,
    ...(self_test ? [`self-test: ${JSON.stringify(self_test)}`] : []),
  ];
}

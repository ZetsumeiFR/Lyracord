// Standalone Bun program sent to the Mac. No tool output, raw rows or exceptions go on the wire.
import { closeSync, constants, fchmodSync, fstatSync, lstatSync, openSync, readdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { qaPath, readOwned } from "./mac-output.ts";

const [name = "", regular = "", folderOverride] = process.argv.slice(1);
const profile = folderOverride || `${homedir()}/Library/Application Support/discord/`;
export const parts = ["processes", "regular-signature", "regular-files", "phoenix-signature", "phoenix-files", "keychain"] as const;
type Part = (typeof parts)[number];
type Rows = readonly string[];
const services = ["discord Safe Storage", "com.discord.libdiscord.storage.integrated"];
const binary = "/Contents/MacOS/Discord";
const hash = (value: unknown) => new Bun.CryptoHasher("sha256").update(JSON.stringify(value)).digest("hex");
class Unreadable extends Error {}

function command(tool: string, args: string[]): string {
  const result = Bun.spawnSync([tool, ...args], { env: process.env, stdin: "ignore", timeout: 60000 });
  if (!result.success || (tool !== "codesign" && result.stderr.length)) throw new Unreadable(`${tool}-failed`);
  return new TextDecoder("utf-8", { fatal: true }).decode(tool === "codesign" ? result.stderr : result.stdout);
}

function validDate(value: string) {
  const iso = value.replace(/^(\d{4})(\d\d)(\d\d)(\d\d)(\d\d)(\d\d)Z$/, "$1-$2-$3T$4:$5:$6.000Z");
  return /^\d{14}Z$/.test(value) && Number.isFinite(Date.parse(iso)) && new Date(iso).toISOString() === iso;
}

function keychain() {
  const rows: string[] = [];
  // Attributes only. Never use -d or persist an unfiltered record.
  for (const record of command("security", ["dump-keychain"]).split(/^keychain: /m)) {
    if (!/^class: "genp"$/m.test(record)) continue;
    const service = /^\s*"svce"<blob>="([^"]+)"$/m.exec(record)?.[1];
    if (!service || !services.includes(service)) continue;
    const date = /^\s*"mdat"<timedate>=(?:0x[\da-fA-F]+ +)?"(\d{14}Z)(?:\\000)?"$/m.exec(record)?.[1];
    if (!date || !validDate(date)) throw new Unreadable("record-without-date");
    rows.push(`${service}\t${date}`);
  }
  if (!rows.length) throw new Unreadable("no-record");
  return rows;
}

function processes() {
  const mains: string[] = [];
  const others: { parent: string; inside: boolean }[] = [];
  const listed = command("ps", ["-axo", "pid=,ppid=,lstart=,comm="]).split("\n");
  for (const line of listed) {
    const match = /^\s*(\d+)\s+(\d+)\s+(\w{3} \w{3} +\d{1,2} \d\d:\d\d:\d\d \d{4})\s+(.+)$/.exec(line);
    const path = match?.[4];
    if (!path || !match) {
      if (line.includes(profile) || line.includes(`${regular}/`)) throw new Unreadable("invalid-process");
      continue;
    }
    const inside = path.startsWith(profile) || path.startsWith(`${regular}/`);
    const row = `${match[1]}\t${match[3]}\t${path}`;
    if (inside && path.endsWith(binary)) mains.push(row);
    else others.push({ parent: match[2] ?? "", inside });
  }
  if (!mains.length) throw new Unreadable("no-running-phoenix");
  const ids = new Set(mains.map((row) => row.split("\t")[0]));
  return { mains, helpers: others.filter((p) => p.inside || ids.has(p.parent)).length };
}

function bundles(rows: Rows) {
  const apps = new Set<string>();
  for (const row of rows) {
    const [pid = "", start = "", path = "", ...extra] = row.split("\t");
    if (!/^[1-9]\d*$/.test(pid) || extra.length || !Number.isFinite(Date.parse(start)) ||
        !/^\w{3} \w{3} +\d{1,2} \d\d:\d\d:\d\d \d{4}$/.test(start)) throw new Unreadable("invalid-process");
    if (path === regular + binary) continue;
    const bundle = path.slice(0, -binary.length);
    if (!path.endsWith(binary) || !bundle.startsWith(profile) ||
        !/^phoenix-[\d.]+\/Discord\.app$/.test(bundle.slice(profile.length))) throw new Unreadable("invalid-process");
    apps.add(bundle);
  }
  if (!apps.size) throw new Unreadable("no-running-phoenix");
  return [...apps];
}

function inventory(app: string, signature: boolean) {
  const info = lstatSync(app, { throwIfNoEntry: false });
  if (!info?.isDirectory()) throw new Unreadable("missing-or-inaccessible");
  if (signature) {
    return command("codesign", ["-dv", "--verbose=4", app]).split("\n")
      .filter((line) => /^(Identifier|TeamIdentifier|CodeDirectory|CDHash|CandidateCDHashFull|Authority)\b/.test(line))
      .map((line) => `${app}\t${line}`);
  }
  const rows: string[] = [];
  function visit(path: string) {
    const st = lstatSync(path, { bigint: true });
    const type = st.isDirectory() ? "dir" : st.isFile() ? "file" : st.isSymbolicLink() ? "link" : "other";
    rows.push(`${app}\t${type}\t${st.size}\t${st.mtimeNs}\t${path}`);
    if (st.isDirectory()) for (const item of readdirSync(path)) visit(join(path, item));
  }
  visit(app);
  return rows;
}

// Both the on-disk reference and freshly collected rows pass the same checks, per bundle.
function validate(part: Part, rows: Rows, phoenix: Rows) {
  if (!Array.isArray(rows) || !rows.length || !rows.every((row) => typeof row === "string" && !/[\n\r�]/.test(row))) {
    throw new Unreadable("unparsed");
  }
  if (part === "processes") return bundles(rows);
  if (part === "keychain") {
    const names = rows.map((row) => {
      const [service = "", date = "", ...extra] = row.split("\t");
      if (!services.includes(service) || extra.length || !validDate(date)) throw new Unreadable("invalid-record");
      return service;
    });
    if (!services.every((service) => names.includes(service))) throw new Unreadable("missing-service");
    return;
  }
  const apps = part.startsWith("regular") ? [regular] : phoenix;
  if (!apps.length || rows.some((row) => !apps.some((app) => row.startsWith(`${app}\t`)))) throw new Unreadable("unknown-bundle");
  for (const app of apps) {
    const entries = rows.filter((row) => row.startsWith(`${app}\t`)).map((row) => row.slice(app.length + 1));
    if (part.endsWith("-signature")) {
      if (entries.filter((s) => s.startsWith("Identifier=")).length !== 1 ||
          entries.filter((s) => s.startsWith("CDHash=")).length !== 1 ||
          !entries.every((s) => /^(?:Identifier=[\w.-]+|CDHash=[\da-f]{40}|(?:(?:TeamIdentifier|Authority)=|(?:CodeDirectory|CandidateCDHashFull) +)\S.*)$/.test(s))) {
        throw new Unreadable("unparsed");
      }
    } else {
      const paths = new Set<string>();
      for (const entry of entries) {
        const [type = "", size = "", time = "", path = "", ...extra] = entry.split("\t");
        if (!/^(dir|file|link)$/.test(type) || !/^\d+$/.test(size) || !/^-?\d+$/.test(time) ||
            extra.length || paths.has(path) || (path !== app && !path.startsWith(`${app}/`)) ||
            (path === app + binary && type !== "file")) throw new Unreadable("invalid-entry");
        paths.add(path);
      }
      if (!paths.has(app) || !paths.has(app + binary)) throw new Unreadable("no-executable");
    }
  }
}

function previous(path: string) {
  const prior = new Map<Part, Rows>();
  if (!lstatSync(qaPath(path, "optional-file"), { throwIfNoEntry: false })) return prior;
  const data = JSON.parse(readOwned(path));
  if (data.schema_version !== 3 || hash(data.rows) !== data.digest) throw new Unreadable("invalid-reference");
  const phoenix = bundles(data.rows.processes);
  for (const part of parts) {
    const rows: Rows = data.rows[part];
    validate(part, rows, phoenix);
    prior.set(part, [...rows].sort());
  }
  return prior;
}

function capture(prior: ReadonlyMap<Part, Rows>) {
  const observed = new Map<Part, Rows | string>();
  let phoenix: string[] = [];
  let helpers = 0;
  function collect(part: Part) {
    if (part === "processes") {
      const list = processes();
      helpers = list.helpers;
      phoenix = [...new Set([...bundles(list.mains), ...(prior.size ? bundles(prior.get(part) ?? []) : [])])];
      return list.mains;
    }
    if (part === "keychain") return keychain();
    const apps = part.startsWith("regular") ? [regular] : phoenix;
    return apps.flatMap((app) => inventory(app, part.endsWith("-signature")));
  }
  for (const part of parts) {
    try {
      const rows = collect(part).sort();
      validate(part, rows, phoenix);
      observed.set(part, rows);
    } catch (error) {
      observed.set(part, error instanceof Unreadable ? error.message : "collection-failed");
    }
  }
  return { observed, helpers };
}

function baseline() {
  if (!/^[\w-]+$/.test(name) || !regular || !profile.endsWith("/")) throw new Unreadable("invalid-arguments");
  const fd = openSync(qaPath("baseline", "ensure"), constants.O_RDONLY | constants.O_DIRECTORY | constants.O_NOFOLLOW);
  try {
    const info = fstatSync(fd);
    if (!info.isDirectory() || info.uid !== process.getuid?.()) throw new Unreadable("unsafe-output");
    if ((info.mode & 0o777) !== 0o700) fchmodSync(fd, 0o700);
  } finally {
    closeSync(fd);
  }
  const ref = `baseline/${name}.ref`;
  const prior = previous(ref);
  const first = capture(prior);
  const second = capture(prior);
  const current = new Map<Part, Rows>();
  const report = new Map<Part, object>();
  let changed = false;
  for (const part of parts) {
    try {
      const start = first.observed.get(part) ?? "missing";
      const rows = second.observed.get(part) ?? "missing";
      if (typeof start === "string") throw new Unreadable(start);
      if (typeof rows === "string") throw new Unreadable(rows);
      if (JSON.stringify(start) !== JSON.stringify(rows)) throw new Unreadable("unstable");
      const before = prior.get(part);
      const difference = before && JSON.stringify(before) !== JSON.stringify(rows);
      const summary = (items: Rows) => ({ count: items.length, digest: hash(items) });
      report.set(part, { current: summary(rows), before: before && summary(before), difference });
      if (difference) changed = true;
      current.set(part, rows);
    } catch (error) {
      report.set(part, { error: error instanceof Unreadable ? error.message : "collection-or-comparison-failed" });
    }
  }
  const reply = (result: string) => ({ report: Object.fromEntries(report), helpers: second.helpers, result });
  if (current.size !== parts.length) return reply("incomplete");
  if (!prior.size) {
    const rows = Object.fromEntries(current);
    const record = JSON.stringify({ schema_version: 3, rows, digest: hash(rows) });
    writeFileSync(qaPath(ref, "absent"), record, { flag: "wx", mode: 0o600 });
    return reply("recorded");
  }
  return reply(changed ? "different" : "equal");
}

if (import.meta.main) {
  try {
    console.log(JSON.stringify(baseline()));
  } catch (error) {
    if (!(error instanceof Error)) throw error;
    console.log(JSON.stringify({ result: "incomplete", error: "reference-or-comparison-failed" }));
  }
}

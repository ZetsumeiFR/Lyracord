// All paths are relative to the QA root. Never follow an existing link, even within it.
import { closeSync, constants, fstatSync, lstatSync, mkdirSync, openSync, readFileSync, realpathSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

type Kind = "directory" | "ensure" | "optional-directory" | "file" | "optional-file" | "absent";
export class UnsafePath extends Error {}

export function qaPath(relative: string, kind: Kind): string {
  const home = realpathSync.native(homedir());
  const root = join(home, "lyracord-qa");
  const forbidden = ["/Applications/Discord.app", join(home, "Library/Application Support/discord")];
  const uid = process.getuid?.();
  const segments = ["lyracord-qa", ...relative.split("/")];
  let path = home;
  for (const [index, segment] of segments.entries()) {
    if (!segment || segment === "." || segment === ".." || segment.includes("\0")) throw new UnsafePath();
    path = join(path, segment);
    const leaf = index === segments.length - 1;
    const file = leaf && (kind === "file" || kind === "optional-file");
    const lower = `${path}/`.toLowerCase();
    if (!`${path}/`.startsWith(`${root}/`) || forbidden.some((dir) => lower.startsWith(`${dir.toLowerCase()}/`))) {
      throw new UnsafePath();
    }
    let stat = lstatSync(path, { throwIfNoEntry: false });
    if (!stat && kind === "ensure") {
      mkdirSync(path, { mode: 0o700 });
      stat = lstatSync(path);
    }
    if (!stat && leaf && (kind === "absent" || kind === "optional-file" || kind === "optional-directory")) return path;
    if (!stat || (leaf && kind === "absent") || uid !== stat.uid ||
        (file ? !stat.isFile() || stat.nlink !== 1 : !stat.isDirectory()) ||
        realpathSync.native(path) !== path) throw new UnsafePath();
  }
  return path;
}

export function readOwned(relative: string): string {
  const fd = openSync(qaPath(relative, "file"), constants.O_RDONLY | constants.O_NOFOLLOW);
  try {
    const st = fstatSync(fd);
    if (!st.isFile() || st.uid !== process.getuid?.() || st.nlink !== 1) throw new UnsafePath();
    return readFileSync(fd, "utf8");
  } finally {
    closeSync(fd);
  }
}

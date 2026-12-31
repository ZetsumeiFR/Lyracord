import { join } from "node:path";

export const HEALTH = `set -euo pipefail
export LC_ALL=C
sysctl -n vm.loadavg hw.ncpu
memory_pressure -Q | tail -1
df -Pk "$HOME" | tail -1`;

// Bundle the shared output guard into each standalone Mac program. Only constant source
// is shell-quoted here; every caller value remains a separate positional argument.
async function program(entry: string) {
  const build = await Bun.build({ entrypoints: [join(import.meta.dir, entry)], target: "bun" });
  const [file] = build.outputs;
  if (!build.success || !file) throw new AggregateError(build.logs, "cannot bundle Mac script");
  return `export LC_ALL=C PATH="$HOME/.bun/bin:$PATH"; exec bun -e '${(await file.text()).replaceAll("'", "'\\''")}'`;
}

const folders = await program("mac-folders.ts");
export const SYNC_FOLDER = `${folders} sync "$@"`;
export const RUN_IN_FOLDER = `${folders} run "$@"`;
export const SHOT_FILE = `${folders} shot "$@"`;
export const BASELINE = `${await program("mac-baseline.ts")} "$@" 2>/dev/null`;

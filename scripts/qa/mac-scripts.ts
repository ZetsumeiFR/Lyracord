import { join } from "node:path";

/**
 * The program that runs our commands on the Mac has access keys in its environment. Everything we start there, and
 * whatever that starts, gets these variables and no other. Commands run from a terminal of the Mac do not pass here.
 */
export const KEPT = ["HOME", "USER", "TMPDIR", "LANG", "CARGO_BUILD_JOBS", "CARGO_INCREMENTAL", "LYRACORD_TEST_ELF", "LYRACORD_TEST_MACHO"];
const CLEAN = `kept=(); for name in ${KEPT.join(" ")}; do [ -z "\${!name-}" ] || kept+=("$name=\${!name}"); done
exec env -i "\${kept[@]}" LC_ALL=C PATH="$HOME/.bun/bin:$PATH"`;
/** Only constant source is quoted here; every caller value remains a separate positional argument. */
const quoted = (source: string) => `'${source.replaceAll("'", "'\\''")}'`;

export const HEALTH = `${CLEAN} /bin/bash -c ${quoted(`set -euo pipefail
sysctl -n vm.loadavg hw.ncpu
memory_pressure -Q | tail -1
df -Pk "$HOME" | tail -1`)}`;

// Bundle the shared output guard into each standalone Mac program.
async function program(entry: string) {
  const build = await Bun.build({ entrypoints: [join(import.meta.dir, entry)], target: "bun" });
  const [file] = build.outputs;
  if (!build.success || !file) throw new AggregateError(build.logs, "cannot bundle Mac script");
  return `${CLEAN} bun -e ${quoted(await file.text())}`;
}

const folders = await program("mac-folders.ts");
export const SYNC_FOLDER = `${folders} sync "$@"`;
export const RUN_IN_FOLDER = `${folders} run "$@"`;
export const SHOT_FILE = `${folders} shot "$@"`;
export const BASELINE = `${await program("mac-baseline.ts")} "$@" 2>/dev/null`;
/** mac-guard.jxa.js as the first argument, its request as the second. */
export const GUARD = `${CLEAN} /usr/bin/osascript -l JavaScript -e "$1" -- "$2"`;

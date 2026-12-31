import { afterEach, beforeEach, expect, test } from "bun:test";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { type FakeMac, fakeMac } from "./mac-fixture.ts";

let mac: FakeMac;
let repo: string;
beforeEach(async () => {
  mac = fakeMac();
  repo = await mac.checkout("stable");
  mac.regularDiscord();
});
afterEach(() => mac.dispose());

// The provider has already emitted the last metadata of pass one. Complete the change
// before it exits, so no scheduling or elapsed-time assumption enters this test.
const changes = [
  ["regular-files", 'touch -t 202412010101 "$HOME/Applications/Discord.app/Contents/MacOS/Discord"'],
  ["phoenix-files", 'touch -t 202412010101 "$HOME/Library/Application Support/discord/phoenix-1/Discord.app/Contents/MacOS/Discord"'],
  ["processes", `sed 's/871/872/' "$HOME/processes" > "$HOME/next"; mv "$HOME/next" "$HOME/processes"`],
  ["processes", `sed 's/09:06:12/09:06:13/' "$HOME/processes" > "$HOME/next"; mv "$HOME/next" "$HOME/processes"`],
  ["keychain", `sed 's/20260101/20260102/g' "$HOME/keychain" > "$HOME/next"; mv "$HOME/next" "$HOME/keychain"`],
  ["regular-signature", 'touch "$HOME/regular-signature"'],
  ["phoenix-signature", 'touch "$HOME/phoenix-signature"'],
] as const;

for (const phase of ["record", "compare"]) {
  test.each(changes)(`${phase}: rejects an unstable %s (%s)`, async (part, change) => {
    if (phase === "compare") expect((await mac.run(repo, "baseline")).exitCode).toBe(0);
    const ref = "lyracord-qa/baseline/default.ref";
    const original = mac.read(ref);
    mac.file("bin/security", `${mac.read("bin/security")}\n${change}\n`, 0o755);
    const during = await mac.run(repo, "baseline");
    expect(during.exitCode).toBe(4);
    expect(during.output).toContain(`${part}: unreadable (unstable)`);
    expect(during.output).toContain("INCOMPLETE");
    expect(mac.read(ref)).toBe(original);
    expect(existsSync(join(mac.home, ref))).toBe(phase === "compare");
    const after = await mac.run(repo, "baseline");
    expect(after.exitCode).toBe(phase === "record" ? 0 : 1);
  });
}

test("helper paths never enter the stored reference", async () => {
  mac.file("processes", `${mac.read("processes")}\n909 871 Tue Dec 29 09:06:12 2026 /private/helper-canary\n`);
  const result = await mac.run(repo, "baseline");
  expect(result.exitCode).toBe(0);
  expect(result.output).toContain("helpers (ignored): 1");
  expect(mac.read("lyracord-qa/baseline/default.ref")).not.toContain("helper-canary");
});

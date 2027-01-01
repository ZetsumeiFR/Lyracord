// The go-ahead value: one step, with exactly these programs, used once. Runs on the Mac.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { cdHash, type Folders, inspectSignature } from "./mac-copy-bundle.ts";
import { Refusal } from "./mac-lib.ts";
import { qaPath } from "./mac-output.ts";

const VALID_MS = 30 * 60_000;

/** What a value is bound to, besides the kind of step and the time. */
export type Bound = Readonly<Record<string, string>>;
export type Identity = { readonly signature: string; readonly program: string; readonly sandbox: string };

export const sha256 = (data: Uint8Array | string) => new Bun.CryptoHasher("sha256").update(data).digest("hex");

/** Verifies the signature first: its hash alone is only what the file claims, also after the file changed. */
export function identityOf(copy: Folders, profile: string): Identity {
  const problem = inspectSignature(copy);
  if (problem) throw new Refusal(problem);
  return { signature: cdHash(copy), program: sha256(readFileSync(copy.main)), sandbox: sha256(readFileSync(profile)) };
}

/** It does not grant consent: a person has to say yes first. */
export const goAhead = (step: string, identity: Bound, now = Date.now()) =>
  `${step}-${now}-${sha256(JSON.stringify([step, now, ...Object.values(identity)])).slice(0, 16)}`;

export function checkGoAhead(value: string | undefined, step: string, identity: () => Bound, now = Date.now()): void {
  const issued = /^[A-Za-z]+-(\d{13})-[\da-f]{16}$/.exec(value ?? "")?.[1] ?? "";
  const age = now - Number(issued);
  if (!(age >= 0 && age <= VALID_MS) || value !== goAhead(step, identity(), Number(issued))) {
    throw new Refusal(`${step} needs the go-ahead value of this session: run plan ${step}, ask the user, then pass it`);
  }
}

/** Marks a checked value as used before the start. Creating the mark fails when it is there, also for two at once. */
export function useGoAhead(value: string, { name }: Pick<Folders, "name">): void {
  try {
    writeFileSync(join(qaPath(`${name}/used`, "ensure"), value), "", { flag: "wx", mode: 0o600 });
  } catch (error) {
    if (error instanceof Error && "code" in error && error.code === "EEXIST") {
      throw new Refusal("this go-ahead value was used before: ask the user again");
    }
    throw error;
  }
}

// The go-ahead value: one start, of this exact copy, in this exact sandbox, used once. Runs on the Mac.
import { readFileSync, writeFileSync } from "node:fs";
import { cdHash, type Folders, inspectSignature } from "./mac-copy-bundle.ts";
import { Refusal } from "./mac-lib.ts";
import { qaPath, UnsafePath } from "./mac-output.ts";
import type { Letter } from "./mac-copy-session.ts";

const VALID_MS = 30 * 60_000;

/** What a value is bound to, besides the kind of start and the time. */
export type Identity = { readonly signature: string; readonly program: string; readonly sandbox: string };

const sha256 = (data: Uint8Array | string) => new Bun.CryptoHasher("sha256").update(data).digest("hex");

/** Verifies the signature first: its hash alone is only what the file claims, also after the file changed. */
export function identityOf(copy: Folders, profile: string): Identity {
  const problem = inspectSignature(copy);
  if (problem) throw new Refusal(problem);
  return { signature: cdHash(copy), program: sha256(readFileSync(copy.main)), sandbox: sha256(readFileSync(profile)) };
}

/** It does not grant consent: a person has to say yes first. */
export const goAhead = (letter: Letter, { signature, program, sandbox }: Identity, now = Date.now()) =>
  `${letter}-${now}-${sha256(JSON.stringify([letter, now, signature, program, sandbox])).slice(0, 16)}`;

export function checkGoAhead(value: string | undefined, letter: Letter, identity: () => Identity, now = Date.now()): void {
  const issued = /^[A-D]-(\d{13})-[\da-f]{16}$/.exec(value ?? "")?.[1] ?? "";
  const age = now - Number(issued);
  if (!(age >= 0 && age <= VALID_MS) || value !== goAhead(letter, identity(), Number(issued))) {
    throw new Refusal(`start ${letter} needs the go-ahead value of this session: run plan ${letter}, ask the user, then pass it`);
  }
}

/** Marks a checked value as used before the start. Creating the mark fails when it is there, also for two at once. */
export function useGoAhead(value: string, { name }: Folders): void {
  qaPath(`${name}/used`, "ensure");
  try {
    writeFileSync(qaPath(`${name}/used/${value}`, "absent"), "", { flag: "wx", mode: 0o600 });
  } catch (error) {
    if (error instanceof UnsafePath || (error instanceof Error && "code" in error && error.code === "EEXIST")) {
      throw new Refusal("this go-ahead value was used before: ask the user again");
    }
    throw error;
  }
}

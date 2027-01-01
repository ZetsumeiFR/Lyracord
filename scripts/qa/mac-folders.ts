// Standalone Mac entry point for the runner's output folders, sent together with mac-output.ts.
import { lstatSync, mkdirSync, readdirSync, readFileSync, renameSync, rmdirSync, unlinkSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname } from "node:path";
import { qaPath, readOwned, UnsafePath } from "./mac-output.ts";

function refuse(reason: string): never {
  console.error(`refused: ${reason}`);
  process.exit(3);
}

function removeTree(folder: string) {
  for (const entry of readdirSync(qaPath(folder, "directory"), { withFileTypes: true })) {
    const child = `${folder}/${entry.name}`;
    if (entry.isDirectory()) removeTree(child);
    else unlinkSync(qaPath(child, "file"));
  }
  rmdirSync(qaPath(folder, "directory"));
}

async function sync(todo: string, manifest: string) {
  const { count, executables } = JSON.parse(manifest);
  const files = await new Bun.Archive(await Bun.stdin.arrayBuffer()).files();
  if (!files.size || files.size !== count || !Array.isArray(executables)) throw new UnsafePath();
  const fresh = `.sync-${todo}.${crypto.randomUUID()}`;
  mkdirSync(qaPath(fresh, "absent"), { mode: 0o700 });
  let published = false;
  try {
    // Archive metadata cannot create links or choose permissions. Materialize regular files only.
    for (const [name, file] of files) {
      const output = `${fresh}/${name}`;
      const bytes = await file.bytes();
      qaPath(dirname(output), "ensure");
      writeFileSync(qaPath(output, "absent"), bytes, { flag: "wx", mode: executables.includes(name) ? 0o700 : 0o600 });
    }
    if (lstatSync(qaPath(todo, "optional-directory"), { throwIfNoEntry: false })) removeTree(todo);
    renameSync(qaPath(fresh, "directory"), qaPath(todo, "absent"));
    published = true;
    console.log(files.size);
  } finally {
    if (!published) removeTree(fresh);
  }
}

/**
 * macOS files crashes, permissions and links by these names, so a stand-in under them would leave traces for the real
 * one: its identifiers, and for a crash the mere name of its program. One file has to have that name in a test, the
 * one that the store looks for. It is not a program.
 */
const IDENTIFIER = /com\.hnc\./i;
const PROGRAM = /(^|\/)Discord$/;
const PROGRAM_IN_SOURCE = /((?<!files\/Discord\.app\/Contents\/)MacOS\/|<string>)Discord["'`<]/;

/** No command may use them, and no test. The product has to know them. */
function refuseRegular(argv: string[]) {
  const named = argv.some((argument) => IDENTIFIER.test(argument) || PROGRAM.test(argument));
  const tests = [...new Bun.Glob("crates/*/{tests,examples}/**/*").scanSync({ onlyFiles: true })];
  const file = named ? undefined : tests.find((path) => {
    const source = readFileSync(path, "latin1");
    return IDENTIFIER.test(source) || PROGRAM_IN_SOURCE.test(source);
  });
  if (named || file) refuse(`the name of the regular Discord is used in ${file ?? "the command"}`);
}

function run(todo: string, argv: string[]) {
  const env = {
    ...process.env,
    CARGO_HOME: qaPath("cargo-home", "ensure"),
    CARGO_TARGET_DIR: qaPath(`target/${todo}`, "ensure"),
    TMPDIR: qaPath(`tmp/${todo}`, "ensure"),
    RUSTUP_AUTO_INSTALL: "0",
  };
  const path = `${env.CARGO_TARGET_DIR}/debug:${homedir()}/.cargo/bin:${process.env["PATH"]}`;
  process.chdir(qaPath(todo, "directory"));
  refuseRegular(argv);
  const program = Bun.which(argv[0] ?? "", { PATH: path });
  if (!program) process.exit(127);
  if (!process.execve) throw new Error("execve unavailable");
  process.execve(program, argv, { ...env, PATH: path, PWD: process.cwd() });
}

async function main([action, todo = "", checkout = "", ...args]: string[]) {
  if (action === "shot") {
    if (!/^shot-[\da-f-]+\.png$/.test(todo)) throw new UnsafePath();
    switch (checkout) {
      case "prepare":
        qaPath(todo, "absent");
        return;
      case "read":
        qaPath(todo, "file");
        return;
      case "remove":
        unlinkSync(qaPath(todo, "file"));
        return;
      default:
        throw new UnsafePath();
    }
  }
  if (!/^F?[1-9]\d?$/.test(todo) || !checkout) throw new UnsafePath();
  const owner = `owners/${todo}`;
  qaPath("owners", action === "sync" ? "ensure" : "directory");
  const folder = lstatSync(qaPath(todo, "optional-directory"), { throwIfNoEntry: false });
  if (lstatSync(qaPath(owner, "optional-file"), { throwIfNoEntry: false })) {
    if (readOwned(owner).trimEnd() !== checkout) refuse(`~/lyracord-qa/${todo} belongs to another checkout`);
  } else {
    if (action !== "sync") process.exit(2);
    if (folder) refuse(`~/lyracord-qa/${todo} exists and no checkout is recorded for it`);
    writeFileSync(qaPath(owner, "absent"), `${checkout}\n`, { flag: "wx", mode: 0o600 });
  }
  if (action === "sync") return sync(todo, args[0] ?? "");
  if (action !== "run" || !folder) process.exit(2);
  run(todo, args);
}

try {
  await main(process.argv.slice(1));
} catch (error) {
  if (error instanceof UnsafePath) refuse("unsafe QA path");
  if (!(error instanceof Error)) throw error;
  refuse("QA folder operation failed");
}

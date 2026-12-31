// A home folder of its own in which linux.sh finds stand-ins for the display, the services and the client.
import { Database } from "bun:sqlite";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, watch, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";

const HERE = import.meta.dir;
const TOOLS = [
  "Xvfb", "xauth", "dbus-daemon", "gdbus", "openbox", "gnome-keyring-daemon", "dunst", "pipewire", "wireplumber",
  "pipewire-pulse", "pactl", "x11vnc", "xdotool", "import", "magick", "curl",
] as const;

export type Result = { readonly exitCode: number; readonly output: string };
type Window = { readonly process: number; readonly area: readonly [number, number, number, number] };
/** `actives` and `titles` answer one reading after the other; without any title its reading fails. */
type Screen = { readonly active: string; readonly actives?: readonly string[]; readonly under: string; readonly title?: string | undefined; readonly titles?: readonly string[]; readonly titleAfterDelivery?: string; readonly windows: Readonly<Record<string, Window>> };

export function fakeLinux() {
  const home = realpathSync(mkdtempSync(join(tmpdir(), "lq-")));
  const qa = join(home, ".cache/lyracord/qa-linux");
  const env: Record<string, string> = {
    HOME: home,
    PATH: `${join(home, "bin")}:/usr/bin:/bin`,
    DBUS_SESSION_BUS_ADDRESS: "unix:path=/the/users/own/bus",
    OWN_SECRET: "from the user's shell",
  };

  const file = (path: string, text = "", mode = 0o600) => {
    const full = join(home, path);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, text);
    chmodSync(full, mode);
    return full;
  };
  const read = (path: string) => readFileSync(join(home, path), "utf8");
  const program = (path: string) => {
    const full = file(path);
    copyFileSync("/usr/bin/bash", full);
    chmodSync(full, 0o755);
    return full;
  };

  mkdirSync(join(home, "bin"));
  mkdirSync(join(home, "state"));
  for (const tool of TOOLS) symlinkSync(join(HERE, "linux-fake-tool.py"), join(home, "bin", tool));
  /** Stands in for the client: a program inside the store that runs shell code. */
  const client = program(".cache/lyracord/phoenix/linux-x64/1/files/bin/discord-phoenix");

  const spawn = (...args: string[]) =>
    Bun.spawn([join(HERE, "linux.sh"), ...args], { cwd: home, env, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
  const run = async (...args: string[]): Promise<Result> => {
    const child = spawn(...args);
    const [stdout, stderr, exitCode] = await Promise.all([
      new Response(child.stdout).text(),
      new Response(child.stderr).text(),
      child.exited,
    ]);
    return { exitCode, output: stdout + stderr };
  };

  /** Resolves when the file exists; the test runner's limit bounds the wait. */
  const appears = (path: string) =>
    new Promise<void>((resolve) => {
      const full = join(home, path);
      const done = () => {
        if (!existsSync(full)) return;
        watcher.close();
        resolve();
      };
      const watcher = watch(dirname(full), done);
      done();
    });

  const screen = (value: Screen) => {
    for (const what of ["active", "title"]) rmSync(join(home, `state/${what}.readings`), { force: true });
    file("state/windows", JSON.stringify(value));
  };
  /** Starts a client that stays, with one window, and returns its process id. */
  const window = async (code = "", title = "") => {
    screen({ active: "7", under: "7", windows: {} });
    rmSync(join(home, "state/pid"), { force: true });
    const pipe = join(home, "state/never");
    if (!existsSync(pipe)) Bun.spawnSync(["mkfifo", pipe]);
    const child = spawn("run", client, "-c", `${code}\necho $$ >'${home}/state/pid.new'; mv '${home}/state/pid.new' '${home}/state/pid'; read <>'${pipe}'`);
    await appears("state/pid");
    const process = Number(read("state/pid"));
    screen({ active: "7", under: "7", title, windows: { "7": { process, area: [100, 100, 800, 600] } } });
    return { process, ended: child.exited };
  };

  /** Writes one row of the client's store. Preferences are JSON inside a JSON string, as the client keeps them. */
  const store = (table: string, key: string, value: unknown) => {
    using database = new Database(join(qa, "profile/client/data/lyracord/discord/store/1/cache.sqlite"));
    const text = JSON.stringify(value);
    database.run(`insert or replace into ${table} values (?, ?)`, [key, Buffer.from(table === "prefs" ? JSON.stringify(text) : text)]);
  };
  /** The user's file and the client's store with the test channel 123, which was opened once. */
  const channels = () => {
    file(".config/lyracord-qa/channel", "123\n");
    const path = file(".cache/lyracord/qa-linux/profile/client/data/lyracord/discord/store/1/cache.sqlite");
    {
      using database = new Database(path);
      for (const table of ["channels", "guilds", "users", "relationships", "prefs"]) {
        database.run(`create table ${table} (k text primary key, v blob)`);
      }
    }
    store("channels", "5:123", { id: "123", guild_id: "5", name: "test" });
    store("guilds", "5".padStart(20, "0"), { properties: { name: "mine" } });
    store("guilds", "6".padStart(20, "0"), { properties: { name: "other" } });
    store("prefs", "quick_switcher.channel_history", ["123"]);
  };
  /** Code for a client that loads a library with Lyracord's name, as `lyracord launch` makes it do. */
  const withLyracord = () => {
    const library = join(home, "state/liblyracord.so");
    copyFileSync("/usr/lib/x86_64-linux-gnu/libdl.so.2", library);
    return `[[ -v LD_PRELOAD ]] || LD_PRELOAD='${library}' exec "$0" -c "$BASH_EXECUTION_STRING"`;
  };

  /** What the client does when it is handed the address of the test channel: it reads it as a file name. */
  const onLink = (value: Screen) => {
    file("state/windows.after", JSON.stringify(value));
    file("discord:/-/channels/5/123", `cp '${home}/state/windows.after' '${home}/state/windows'`);
  };

  return {
    onLink, channels, store, withLyracord, home, qa, env, client, file, read, program, spawn, run, appears, screen, window,
    delivered: () => (existsSync(join(home, "state/delivered")) ? read("state/delivered").trim().split("\n") : []),
    /** Process ids that the session has written down. */
    recorded: () => read(".cache/lyracord/qa-linux/session/processes").trim().split("\n").map((line) => Number(line.split(" ")[2])),
    async dispose() {
      rmSync(join(home, "state"), { recursive: true, force: true });
      await run("stop");
      rmSync(home, { recursive: true });
    },
  };
}

export type FakeLinux = ReturnType<typeof fakeLinux>;

export function alive(process: number): boolean {
  // An ended process that nobody has collected yet still has a folder.
  const stat = `/proc/${process}/stat`;
  return existsSync(stat) && !/\) [ZX] /.test(readFileSync(stat, "utf8"));
}

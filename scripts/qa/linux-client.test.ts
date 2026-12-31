// What linux.sh does with the client: which programs it runs, its folders, pictures and input.
import { afterEach, beforeEach, describe, expect, setDefaultTimeout, test } from "bun:test";
import { existsSync, mkdirSync, readdirSync, symlinkSync } from "node:fs";
import { join } from "node:path";
import { type FakeLinux, fakeLinux } from "./linux-fixture.ts";

setDefaultTimeout(60_000);
let qa: FakeLinux;
beforeEach(() => {
  qa = fakeLinux();
});
const start = async () => expect((await qa.run("start")).exitCode).toBe(0);
afterEach(() => qa.dispose());

describe("run", () => {
  beforeEach(start);
  test("refuses programs and variables that lead out of the managed folders", async () => {
    const link = join(qa.home, ".cache/lyracord/phoenix/linux-x64/link");
    symlinkSync("/usr/bin/bash", link);
    const script = qa.file(".cache/lyracord/phoenix/linux-x64/script", "#!/bin/sh\n", 0o755);
    const regular = qa.program(".config/discord/phoenix-1/bin/discord-phoenix");
    for (const args of [["/usr/bin/bash"], ["bash"], [link], [script], [regular], ["HOME=/tmp", qa.client], ["XDG_CONFIG_HOME=/tmp", qa.client], ["LD_PRELOAD=/tmp/x.so", qa.client]]) {
      expect((await qa.run("run", ...args, "-c", "true")).exitCode).toBe(3);
    }
  });

  test.each(["LIBDISCORD_DATA_DIR", "DISCORD_DESKTOP_LOG_DIR", "LYRACORD_HOME"])("keeps the folder in %s inside the client's private one", async (name) => {
    const inside = join(qa.qa, "profile/client/other");
    const regular = join(qa.home, ".config/discord");
    mkdirSync(regular, { recursive: true });
    const link = join(qa.qa, "profile/client/link");
    symlinkSync(regular, link);
    for (const folder of [regular, link, join(link, "deeper"), `${inside}/../../../../x`, "relative", "..", "", "/", join(qa.qa, "profile/services")]) {
      expect([folder, (await qa.run("run", `${name}=${folder}`, qa.client, "-c", `echo x >"$${name}/file"`)).exitCode]).toEqual([folder, 3]);
    }
    expect(readdirSync(regular)).toEqual([]);
    const result = await qa.run("run", `${name}=${inside}`, qa.client, "-c", `echo "$${name}"`);
    expect([result.exitCode, result.output]).toEqual([0, `${inside}\n`]);
  });

  test("gives the client private folders, nothing of the user's session, and returns its exit code", async () => {
    const result = await qa.run("run", "RUST_LOG=debug", qa.client, "-c", "env; exit 7");
    expect(result.exitCode).toBe(7);
    const env = new Map(result.output.trim().split("\n").map((line) => [line.slice(0, line.indexOf("=")), line.slice(line.indexOf("=") + 1)]));
    for (const name of ["HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR", "TMPDIR"]) {
      expect(env.get(name)).toStartWith(`${qa.qa}/`);
    }
    expect(env.get("DBUS_SESSION_BUS_ADDRESS")).toBe(`unix:path=${qa.qa}/run/bus`);
    expect([env.get("RUST_LOG"), env.has("OWN_SECRET")]).toEqual(["debug", false]);
  });
});

describe("separation", () => {
  beforeEach(start);
  test("accepts writes to the private folders and reports one beside the regular profile", async () => {
    await qa.run("run", qa.client, "-c", 'echo x >"$XDG_CONFIG_HOME/file"');
    expect((await qa.run("separation")).exitCode).toBe(0);
    await qa.run("run", qa.client, "-c", 'echo x >"$HOME/.config/discord/file"');
    const result = await qa.run("separation");
    expect(result.exitCode).toBe(1);
    expect(result.output).toContain(".config/discord/file");
  });

  test("reports a data folder outside, which the program chose for itself, also after its end", async () => {
    const regular = join(qa.home, ".config/discord");
    const client = await qa.window(`[[ $LIBDISCORD_DATA_DIR == '${regular}' ]] || LIBDISCORD_DATA_DIR='${regular}' exec "$0" -c "$BASH_EXECUTION_STRING"`);
    const running = await qa.run("separation");
    expect([running.exitCode, running.output.includes(regular)]).toEqual([1, true]);
    await qa.run("quit");
    await client.ended;
    expect((await qa.run("separation")).exitCode).toBe(1);
  });

  test("remembers such a folder when only the end of the client shows it", async () => {
    const regular = join(qa.home, ".config/discord");
    await qa.window(`[[ $LIBDISCORD_DATA_DIR == '${regular}' ]] || LIBDISCORD_DATA_DIR='${regular}' exec "$0" -c "$BASH_EXECUTION_STRING"`);
    await qa.run("stop");
    expect((await qa.run("separation")).exitCode).toBe(1);
  });

  test("a leak test runs without the private folders, in a home of its own", async () => {
    const code = 'echo x >"${XDG_CONFIG_HOME:-$HOME/.config}/discord/stand-in"';
    await qa.run("run", "--leak-test", qa.client, "-c", code);
    expect((await qa.run("separation", "--leak-test")).exitCode).toBe(1);
    expect((await qa.run("separation")).exitCode).toBe(0);
  });
});

describe("shot", () => {
  const pictures = () => readdirSync(join(qa.home, "pictures"));
  beforeEach(() => qa.file("pictures/old.png", "old"));

  test("writes nothing when what to black out is missing or wrong, or the file exists", async () => {
    await start();
    const refusals = [
      [3, "new.png"],
      [3, "--crop", "0,0,10,10", "new.png"],
      [3, "new.png", "1500,0,101,10"],
      [3, "new.png", "10,10,0,10"],
      [3, "old.png", "1,1,1,1"],
      [2, "--no-mask", "new.png", "1,1,1,1"],
    ] as const;
    for (const [code, ...args] of refusals) {
      const paths = args.map((arg) => (arg.endsWith(".png") ? join(qa.home, "pictures", arg) : arg));
      expect([args, (await qa.run("shot", ...paths)).exitCode]).toEqual([args, code]);
    }
    expect(pictures()).toEqual(["old.png"]);
    expect(qa.read("pictures/old.png")).toBe("old");
  });

  test.each(["import", "magick"])("leaves no file when %s fails", async (tool) => {
    await start();
    qa.file(`state/${tool}.fails`);
    expect((await qa.run("shot", join(qa.home, "pictures/new.png"), "1,1,1,1")).exitCode).toBe(1);
    expect(pictures()).toEqual(["old.png"]);
  });

  test("blacks out every area before it crops", async () => {
    await start();
    const file = join(qa.home, "pictures/new.png");
    expect((await qa.run("shot", "--crop", "5,6,70,80", file, "10,20,30,40", "0,0,1600,1")).exitCode).toBe(0);
    const [picture, args] = qa.read("pictures/new.png").split("\n");
    expect(picture).toBe("picture");
    expect(JSON.parse(args ?? "")).toEqual([
      "png:-", "-fill", "black", "-draw", "rectangle 10,20 39,59", "-draw", "rectangle 0,0 1599,0",
      "-crop", "70x80+5+6", "+repage", "-strip", "png:-",
    ]);
  });
});

describe("webhook", () => {
  const address = "https://discord.com/api/webhooks/1/abc_DEF-9";

  test("sends the text without showing the address to anyone", async () => {
    qa.file(".config/lyracord-qa/webhook", `${address}\n`);
    const result = await qa.run("webhook", 'say "hi"');
    expect([result.exitCode, result.output]).toEqual([0, "posted\n"]);
    expect(qa.read("state/curl.address")).toContain(address);
    expect(qa.read("state/curl.arguments")).not.toContain("abc_DEF");
    expect(JSON.parse(qa.read("state/curl.body")).content).toBe('say "hi"');
  });

  test.each([
    ["is open to others", address, 0o644],
    ["holds another address", "https://example.com/abc_DEF", 0o600],
  ])("is refused when the file %s", async (_, text, mode) => {
    qa.file(".config/lyracord-qa/webhook", text, mode);
    const result = await qa.run("webhook", "x");
    expect(result.exitCode).toBe(3);
    expect(result.output).not.toContain("abc_DEF");
    expect(existsSync(join(qa.home, "state/curl.address"))).toBe(false);
  });
});

describe("the channel command", () => {
  const TITLE = "#test | mine - Discord";
  beforeEach(async () => {
    await start();
    qa.channels();
  });
  const friends = async () => {
    const { process } = await qa.window("", "Friends - Discord");
    return { active: "7", under: "7", windows: { "7": { process, area: [100, 100, 800, 600] } } } as const;
  };

  test("opens the test channel by its address, also beside a voice channel named alike and without Lyracord", async () => {
    qa.store("channels", "5:124", { id: "124", guild_id: "5", name: "Test", type: 2 });
    qa.onLink({ ...(await friends()), title: TITLE });
    expect(await qa.run("channel")).toEqual({ exitCode: 0, output: "the test channel is open\n" });
  });

  test("refuses an exact double at once, says so once, and opens nothing", async () => {
    qa.store("channels", "5:124", { id: "124", guild_id: "5", name: "test" });
    qa.onLink({ ...(await friends()), title: TITLE });
    const result = await qa.run("channel");
    expect([result.exitCode, result.output.match(/same title/g)]).toEqual([3, ["same title"]]);
    expect(qa.read("state/windows")).toContain("Friends");
  });

  test("fails, and gives the reason once, when the client does not open it", async () => {
    qa.store("prefs", "quick_switcher.channel_history", []);
    qa.onLink({ ...(await friends()), title: "Friends - Discord" });
    const result = await qa.run("channel");
    expect([result.exitCode, result.output.match(/has not opened/g)]).toEqual([1, ["has not opened"]]);
  });

  test("never shows what an unexpected store holds", async () => {
    qa.store("guilds", "odd-987654321", { properties: { name: "x" } });
    await friends();
    const result = await qa.run("channel");
    expect([result.exitCode, result.output.includes("987654321"), result.output.includes("Traceback")]).toEqual([3, false, false]);
  });
});

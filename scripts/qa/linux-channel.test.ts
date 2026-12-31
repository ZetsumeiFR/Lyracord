// How linux.sh proves which channel the client shows, and that it still does when the input goes out.
import { afterEach, beforeEach, describe, expect, setDefaultTimeout, test } from "bun:test";
import { type FakeLinux, fakeLinux } from "./linux-fixture.ts";

setDefaultTimeout(60_000);
const TITLE = "#test | mine - Discord";
const AREA = [100, 100, 800, 600] as const;

let qa: FakeLinux;
beforeEach(async () => {
  qa = fakeLinux();
  qa.env["LYRACORD_QA_CHANNEL"] = "123";
  expect((await qa.run("start")).exitCode).toBe(0);
  qa.channels();
});
afterEach(() => qa.dispose());

const input = async (...args: readonly string[]) => (await qa.run("input", ...args)).exitCode;
const expectRefusals = async (inputs: readonly (readonly string[])[], ...options: readonly string[]) => {
  const results = [];
  for (const args of inputs) results.push([...args, await input(...options, ...args)]);
  expect(results).toEqual(inputs.map((args) => [...args, 3]));
  expect(qa.delivered()).toEqual([]);
};

describe("the window title", () => {
  const show = async (screen: { readonly actives?: readonly string[]; readonly titles?: readonly string[]; readonly titleAfterDelivery?: string }) => {
    const { process } = await qa.window(qa.withLyracord(), TITLE);
    return () => qa.screen({ active: "7", under: "7", title: TITLE, ...screen, windows: { "7": { process, area: AREA } } });
  };

  test.each([[[]], [["--channel-not-checked"]]])("must not change between the check and the delivery: %p", async (options) => {
    const again = await show({ titles: [TITLE, "@someone - Discord"] });
    for (const args of [["key", "Escape"], ["click", "600", "300"], ["resize", "1000", "700"]]) {
      again();
      await expectRefusals([args], ...options);
    }
  });

  test("must belong to the window that is still active", async () => {
    (await show({ actives: ["7", "8"] }))();
    await expectRefusals([["key", "Tab"]]);
  });

  test.each([[[]], [["--channel-not-checked"]]])("must be readable: %p", async (options) => {
    for (const title of [undefined, ""]) {
      const { process } = await qa.window(qa.withLyracord());
      qa.screen({ active: "7", under: "7", title, windows: { "7": { process, area: AREA } } });
      await expectRefusals([["key", "Escape"], ["click", "600", "300"]], ...options);
      await qa.run("quit");
    }
  });

  test("ends a longer text when it changes on the way", async () => {
    (await show({ titleAfterDelivery: "@someone - Discord" }))();
    expect(await input("type", "0123456789abcdefghij")).toBe(3);
    expect(qa.delivered()).toEqual(["type 0123456789"]);
  });
});

describe("the test channel", () => {
  const cases: readonly (readonly [string, string, string, unknown])[] = [
    ["another channel in its server has its name", "channels", "5:124", { id: "124", guild_id: "5", name: "test" }],
    ["another server has its server's name", "guilds", "00000000000000000007", { properties: { name: "mine" } }],
    ["a group chat imitates its title", "channels", "9", { id: "9", name: "#test | mine" }],
    ["a group chat imitates its whole title", "channels", "9", { id: "9", guild_id: null, name: "#test | mine - Discord" }],
    ["a person's name imitates its title", "users", "9", { id: "9", username: "x", global_name: "#Test |  mine" }],
    ["a friend's nickname imitates its title", "relationships", "9", { id: "9", nickname: "#test | mine" }],
    ["the client opened a conversation that its store does not know", "prefs", "quick_switcher.channel_history", ["123", "99"]],
    ["the client never opened it", "prefs", "quick_switcher.channel_history", []],
    ["the opened channels are not a list", "prefs", "quick_switcher.channel_history", { "123": 1 }],
    ["a server has an odd key", "guilds", "odd-987654321", { properties: { name: "x" } }],
  ];
  test.each(cases)("is not proven when %s", async (_, table, key, value) => {
    qa.store(table, key, value);
    await qa.window(qa.withLyracord(), TITLE);
    await expectRefusals([["type", "x"], ["key", "Return"], ["click", "600", "300"]]);
  });

  test("is not proven when the client opened a private conversation with an unknown person", async () => {
    qa.store("channels", "9", { id: "9", guild_id: null, name: null, recipients: ["8"] });
    qa.store("prefs", "quick_switcher.channel_history", ["9", "123"]);
    await qa.window(qa.withLyracord(), TITLE);
    await expectRefusals([["type", "x"], ["key", "Return"], ["click", "600", "300"]]);
  });

  test("is proven beside names that differ only in case, width or spaces", async () => {
    for (const [i, name] of ["Test", "\uff54est", "test\u00a0", "te\u0301st"].entries()) {
      qa.store("channels", `5:${200 + i}`, { id: String(200 + i), guild_id: "5", name, type: 2 });
    }
    qa.store("guilds", "00000000000000000007", { properties: { name: "Mine" } });
    await qa.window(qa.withLyracord(), TITLE);
    expect(await input("type", "x")).toBe(0);
    expect(qa.delivered()).toEqual(["type x"]);
  });

  test("is proven beside a channel with its name in another server and an ordinary conversation", async () => {
    qa.store("channels", "6:124", { id: "124", guild_id: "6", name: "test" });
    qa.store("channels", "9", { id: "9", guild_id: null, name: null, recipients: ["8"] });
    qa.store("users", "8", { id: "8", username: "mine", global_name: null });
    qa.store("prefs", "quick_switcher.channel_history", ["9", "123", "124"]);
    await qa.window(qa.withLyracord(), TITLE);
    expect(await input("type", "it's 14:30")).toBe(0);
    expect(qa.delivered()).toEqual(["type it's 14:30"]);
  });
});

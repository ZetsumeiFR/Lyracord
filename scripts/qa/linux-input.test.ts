// When linux.sh may act on the client: every input needs Lyracord and the test channel.
import { afterEach, beforeEach, describe, expect, setDefaultTimeout, test } from "bun:test";
import { type FakeLinux, fakeLinux } from "./linux-fixture.ts";

setDefaultTimeout(60_000);
const TITLE = "#test | mine - Discord";
const AREA = [100, 100, 800, 600] as const;
const EVERY_INPUT = [
  ["type", "x"], ["key", "a"], ["key", "Return"], ["key", "ctrl+v"], ["key", "Escape"], ["key", "Tab"],
  ["click", "600", "300"], ["click", "600", "300", "2"], ["click", "600", "300", "4"],
  ["drag", "200", "200", "300", "300"], ["resize", "1000", "700"],
] as const;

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

describe("every input", () => {
  test("is refused without Lyracord, even in the test channel and with the option", async () => {
    await qa.window("", TITLE);
    await expectRefusals(EVERY_INPUT);
    await expectRefusals([["key", "Escape"], ["click", "600", "300"]], "--channel-not-checked");
  });

  test("is refused while another conversation is open", async () => {
    await qa.window(qa.withLyracord(), "@someone - Discord");
    await expectRefusals(EVERY_INPUT);
  });

  test("is refused when the client guards another channel than the user's test channel", async () => {
    qa.env["LYRACORD_QA_CHANNEL"] = "124";
    await qa.window(qa.withLyracord(), TITLE);
    await expectRefusals(EVERY_INPUT);
    await expectRefusals([["key", "Escape"], ["click", "600", "300"]], "--channel-not-checked");
  });

  test("is refused when the user's file names no channel", async () => {
    qa.env["LYRACORD_QA_CHANNEL"] = "";
    await qa.window(qa.withLyracord(), TITLE);
    qa.file(".config/lyracord-qa/channel", "\n");
    await expectRefusals([["key", "Tab"]]);
    await expectRefusals([["key", "Escape"]], "--channel-not-checked");
  });

  test("reaches a guarded client that shows the test channel", async () => {
    await qa.window(qa.withLyracord(), TITLE);
    for (const args of EVERY_INPUT) expect([...args, await input(...args)]).toEqual([...args, 0]);
    expect(qa.delivered()).toEqual([
      "type x", "key --clearmodifiers a", "key --clearmodifiers Return", "key --clearmodifiers ctrl+v",
      "key --clearmodifiers Escape", "key --clearmodifiers Tab", "click 1", "click 2", "click 4",
      "mousedown 1 mousemove --sync 300 300 mouseup 1", "windowsize --sync 7 1000 700",
    ]);
  });

  test("goes to the client's window only", async () => {
    const { process } = await qa.window(qa.withLyracord(), TITLE);
    const client = { process, area: AREA };
    const windows = { "7": client, "8": { process: 1, area: [500, 100, 300, 50] } } as const;
    qa.screen({ active: "8", under: "8", title: TITLE, windows });
    await expectRefusals([["key", "Tab"]]);
    qa.screen({ active: "7", under: "8", title: TITLE, windows });
    await expectRefusals([["click", "600", "120"], ["drag", "200", "200", "600", "120"]]);
    qa.screen({ active: "7", under: "7", title: TITLE, windows });
    expect(await input("click", "600", "120")).toBe(0);
    expect(qa.delivered()).toEqual(["click 1"]);
  });
});

describe("text", () => {
  test("with a line break or another control character is refused", async () => {
    await qa.window(qa.withLyracord(), TITLE);
    const texts = ["friend\nhello\n", "a\rb", "a\tb", "a\u001bb", "a\u007fb", "a\u0085b", "a\u2028b", "\n", ""];
    await expectRefusals(texts.map((text) => ["type", text]));
  });

  test("may hold accents, symbols and an emoji", async () => {
    await qa.window(qa.withLyracord(), TITLE);
    expect(await input("type", "é€{|}`🙂")).toBe(0);
    expect(qa.delivered()).toEqual(["type é€{|}`🙂"]);
  });
});

describe("--channel-not-checked", () => {
  beforeEach(async () => {
    await qa.window(qa.withLyracord(), "Settings");
  });

  test("allows the left button, the wheel, Escape and a resize", async () => {
    const inputs = [["click", "600", "300"], ["click", "600", "300", "4"], ["click", "600", "300", "5"], ["key", "Escape"], ["resize", "1000", "700"]];
    for (const args of inputs) expect([...args, await input("--channel-not-checked", ...args)]).toEqual([...args, 0]);
    expect(qa.delivered()).toEqual(["click 1", "click 4", "click 5", "key --clearmodifiers Escape", "windowsize --sync 7 1000 700"]);
  });

  test("refuses everything else that can send, paste, react, call, open or change something", async () => {
    const keys = [
      "Return", "KP_Enter", "Linefeed", "shift+Return", "ctrl+m", "ctrl+j", "ctrl+v", "ctrl+shift+v", "shift+Insert", "XF86Paste", "ctrl+k", "36",
      "t", "h", "A", "1", "space", "Tab", "shift+Tab", "BackSpace", "Delete", "Up", "Down", "Left", "Right", "Page_Up", "Page_Down", "Home", "End",
      "shift+Escape", "Menu",
    ];
    const clicks = ["2", "3"].map((button) => ["click", "600", "300", button]);
    await expectRefusals([...clicks, ["type", "x"], ["drag", "200", "200", "300", "300"], ...keys.map((key) => ["key", key])], "--channel-not-checked");
  });
});

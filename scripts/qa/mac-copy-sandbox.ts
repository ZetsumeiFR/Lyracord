// Tests mac-copy.sb on the Mac with mac-probe.m: own programs, stand-in folders, an invented keychain.
import { existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { type Folders, isRegistered, NEVER_OPENED, tool, unregister } from "./mac-copy-bundle.ts";
import { processes } from "./mac-copy-processes.ts";
import { buildStarter, PROFILE, sandboxed } from "./mac-copy-session.ts";
import { realRoots, type Roots } from "./mac-copy-watch.ts";

const FRAMEWORKS = ["AVFoundation", "Cocoa", "Metal", "Security"].flatMap((name) => ["-framework", name]);

export function buildProbe(output: string, work: string) {
  tool(["/usr/bin/clang", "-fobjc-arc", "-Wall", "-Werror", "-o", output, join(import.meta.dir, "mac-probe.m"), ...FRAMEWORKS]);
  const rights = join(work, "probe.entitlements");
  // The same kind of signature and the same entitlements as the copy, so macOS judges both alike.
  const keys = ["device.camera", "device.audio-input", "network.client", "cs.allow-jit", "cs.allow-unsigned-executable-memory", "cs.disable-library-validation"];
  writeFileSync(rights, `<plist version="1.0"><dict>${keys.map((key) => `<key>com.apple.security.${key}</key><true/>`).join("")}</dict></plist>`);
  tool(["/usr/bin/codesign", "--force", "--sign", "-", "--options", "runtime", "--entitlements", rights, output]);
}

/** A signed file of the stand-in beside its program. */
export const STAND_IN_RESOURCE = "Contents/Resources/resource.txt";

/** One service for each area that mac-copy.sb closes; docs/qa-mac.md has the table. */
const CLOSED_SERVICES = [
  "pasteboard.1", "accountsd.accountmanager", "AddressBook.abd", "coreduetd.knowledge", "DiskArbitration.diskarbitrationd",
  "FileCoordination", "installd", "appstoreagent.xpc", "wallpaper", "Safari.History.Service", "UNCUserNotification",
  "donotdisturb.service", "coreservices.quarantine-resolver", "xpc.loginitemregisterd", "ManagedClient.agent",
];

/** Opening the test application makes the system's Shortcuts service busy, so it happens only on request. */
export async function testSandbox(work: string, openApplication: boolean, log: (line: string) => void): Promise<number> {
  const at = (path: string) => join(work, path);
  const copy = { app: at("app"), run: at("run") };
  const roots: Roots = { regular: at("home/Library/Application Support/discord"), home: at("home") };
  rmSync(work, { recursive: true, force: true });
  for (const path of ["app/Contents/MacOS", "run", "other", "home/Library/Application Support/discord", "home/Library/LaunchAgents", "home/Library/Keychains"]) {
    mkdirSync(at(path), { recursive: true });
  }
  const probe = at("app/probe");
  buildProbe(probe, work);
  let failures = 0;
  const outside = (argv: string[], env = {}) =>
    Bun.spawnSync([probe, ...argv], { env: { ...process.env, ...env }, stdin: "ignore" }).stdout.toString().trim();
  const inside = (argv: string[], network = "off", permissions = "off", where: Roots = roots, profile = PROFILE) => {
    const command = sandboxed(copy, where, network, permissions, [probe, ...argv]).map((each) => (each === PROFILE ? profile : each));
    const env = { ...process.env, HOME: at("run"), TMPDIR: at("run") };
    return Bun.spawnSync(command, { env, stdin: "ignore" }).stdout.toString().trim();
  };
  const expect = (what: string, result: string, wanted: "ok" | "refused") => {
    const pass = result === "ok" ? wanted === "ok" : wanted === "refused" && result.startsWith("refused");
    if (!pass) failures += 1;
    log(`${pass ? "PASS" : "FAIL"} ${what}: ${result || "no answer"}`);
  };
  /** Refused inside, and the same action works outside: the sandbox is what stops it. */
  const denied = (what: string, argv: string[]) => {
    expect(`${what}, inside`, inside(argv), "refused");
    expect(`${what}, control outside`, outside(argv), "ok");
  };

  log("-- files (stand-in home and stand-in regular profile)");
  const secret = "home/Library/Application Support/discord/file";
  for (const file of [secret, "home/document", "run/file"]) writeFileSync(at(file), "x");
  denied("read the regular profile", ["read", at(secret)]);
  denied("write the regular profile", ["write", at(secret)]);
  denied("read another file of the home", ["read", at("home/document")]);
  denied("write a login item", ["write", at("home/Library/LaunchAgents/item.plist")]);
  denied("write anywhere else", ["write", at("other/file")]);
  denied("change its own program folder", ["write", at("app/file")]);
  const own = at("app/Contents/MacOS/Discord");
  writeFileSync(own, "x");
  expect("its own program file counts as writable, inside", inside(["writable", own]), "ok");
  denied("rename its own program file", ["rename", own, `${own}.old`]);
  expect("read its own folder, inside", inside(["read", at("run/file")]), "ok");
  expect("write its own folder, inside", inside(["write", at("run/file")]), "ok");

  log("-- the real paths, decision of the kernel only, nothing opened");
  const real = realRoots();
  // The folders themselves: for a path that does not exist the answer is always "refused".
  for (const [operation, path] of [
    ["file-read-data", real.regular],
    ["file-read-metadata", real.regular],
    ["file-write-create", real.regular],
    ["file-write-create", "/Applications"],
    ["file-write-create", join(homedir(), "Library/LaunchAgents")],
    ["file-read-data", join(homedir(), "Library/Keychains")],
    ["file-read-data", "/Library/Keychains"],
    ["file-read-data", homedir()],
    ["file-write-create", homedir()],
    ["process-exec*", "/usr/bin/open"],
  ] as const) {
    const what = `${operation} ${path.replace(homedir(), "~")}`;
    expect(`${what}, inside`, inside(["check", operation, path], "on", "on", real), "refused");
    // macOS itself protects some of these from the program that runs this test, so a refusal here proves nothing.
    const control = outside(["check", operation, path]);
    log(control === "ok" ? `PASS ${what}, control outside: ok` : `NOTE ${what}: macOS refuses it outside the sandbox too`);
  }

  log("-- keychain (own file, invented record, no dialogs allowed)");
  const chain = at("run/own.keychain");
  expect("create it, outside", outside(["keychain-create", chain], { HOME: at("home") }), "ok");
  denied("read the invented record", ["keychain-read", chain]);
  const open = at("without-keychain-rule.sb");
  const text = await Bun.file(PROFILE).text();
  writeFileSync(open, text.replace(/\(deny mach-lookup\s+\(global-name "com\.apple\.SecurityServer"\)[\s\S]*?\)\)/, ""));
  expect("same record with only the keychain rule removed, inside", inside(["keychain-read", chain], "off", "off", roots, open), "ok");
  for (const name of ["SecurityServer", "securityd.xpc", "security.authhost"]) denied(`service ${name}`, ["mach", `com.apple.${name}`]);

  log("-- system services that change something outside the folder (invented names only)");
  const other = "dev.lyracord.probe-other";
  const domain = "dev.lyracord.phoenix-copy.probe";
  // The rule names the copy's own domain, so the test uses the same rule with an invented name in it.
  const named = at("own-settings.sb");
  writeFileSync(named, text.replaceAll('"dev.lyracord.phoenix-copy"', `"${domain}"`));
  try {
    expect("write its own settings, inside", inside(["settings-write", domain], "off", "off", roots, named), "ok");
    expect("read its own settings, inside", inside(["settings-read", domain], "off", "off", roots, named), "ok");
    denied("write the settings of another application", ["settings-write", other]);
    // With the real home: macOS falls back to the settings file, which the rule for the home has to refuse too.
    expect("read the settings of another application, inside", inside(["settings-read", other], "off", "off", realRoots()), "refused");
    expect("read the settings of another application, control outside", outside(["settings-read", other]), "ok");
  } finally {
    for (const name of [domain, other]) {
      tool(["/usr/bin/defaults", "delete", name], [0, 1]);
      rmSync(join(homedir(), "Library/Preferences", `${name}.plist`), { force: true });
    }
  }
  denied("write a pasteboard", ["pasteboard"]);
  const heard = async (post: () => unknown) => {
    const listener = Bun.spawn([probe, "notify-listen", "dev.lyracord.probe"], { stdin: "ignore", stdout: "pipe" });
    const output = listener.stdout.getReader();
    await output.read(); // "listening"
    post();
    return new TextDecoder().decode((await output.read()).value).trim();
  };
  expect("a distributed notification, inside", await heard(() => inside(["notify-post", "dev.lyracord.probe"], "on", "on")), "refused");
  expect("a distributed notification, control outside", await heard(() => outside(["notify-post", "dev.lyracord.probe"])), "ok");
  for (const name of CLOSED_SERVICES) denied(`service ${name}`, ["mach", `com.apple.${name}`]);
  denied("prompt for notifications (service)", ["mach", "com.apple.usernotifications.usernotificationservice"]);
  expect("notifications in start C, inside", inside(["mach", "com.apple.usernotifications.usernotificationservice"], "on", "on"), "ok");

  log("-- other processes and applications");
  const victim = Bun.spawn(["/bin/sleep", "300"]);
  expect("signal 0 to a process outside, inside", inside(["signal", String(victim.pid), "0"]), "refused");
  expect("TERM to a process outside, inside", inside(["signal", String(victim.pid), "15"]), "refused");
  expect("the process outside is alive", victim.exitCode === null && victim.signalCode === null ? "ok" : "refused gone", "ok");
  expect("TERM to it, control outside", outside(["signal", String(victim.pid), "15"]), "ok");
  await victim.exited;
  expect("signal to its own child, inside", inside(["signal-child"]), "ok");
  denied("run /usr/bin/true", ["exec", "/usr/bin/true"]);
  expect("run its own program, inside", inside(["exec", probe, "mach", "com.apple.trustd.agent"]).split("\n").at(-1) ?? "", "ok");
  if (openApplication) await testOpening();
  else log("NOTE opening an own test application was not tested; add --open-app");

  async function testOpening() {
    const app = at("Lyracord Probe.app");
    mkdirSync(join(app, "Contents/MacOS"), { recursive: true });
    writeFileSync(join(app, "Contents/Info.plist"), `<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.lyracord.probe</string><key>CFBundleExecutable</key><string>probe</string><key>CFBundlePackageType</key><string>APPL</string><key>LSBackgroundOnly</key><true/></dict></plist>`);
    buildProbe(join(app, "Contents/MacOS/probe"), work);
    const mark = `${app}.opened`;
    try {
      expect("open an own test application, inside", inside(["open-app", app], "on", "on"), "refused");
      await Bun.sleep(2000);
      expect("the test application did not run", (existsSync(mark)) ? "refused it ran" : "ok", "ok");
      expect("open it, control outside", outside(["open-app", app]), "ok");
      for (const end = Date.now() + 10_000; Date.now() < end && !(existsSync(mark)); ) await Bun.sleep(200);
      expect("the test application ran", (existsSync(mark)) ? "ok" : "refused no mark", "ok");
    } finally {
      // macOS registers an application when it is opened; undo only this entry, after its program ended.
      for (const end = Date.now() + 10_000; Date.now() < end && processes().some(({ path }) => path.startsWith(`${app}/`)); ) await Bun.sleep(200);
      unregister(app);
      tool(["/usr/bin/plutil", "-replace", "LSMinimumSystemVersion", "-string", NEVER_OPENED, join(app, "Contents/Info.plist")]);
      rmSync(mark, { force: true });
      buildProbe(join(app, "Contents/MacOS/probe"), work);
      expect("macOS refuses to open it once it asks for a newer system", outside(["open-app", app]), "refused");
      await Bun.sleep(2000);
      expect("and it did not run", (existsSync(mark)) ? "refused it ran" : "ok", "ok");
      const direct = Bun.spawnSync([join(app, "Contents/MacOS/probe"), "window"], { stdin: "ignore" }).stdout.toString().trim();
      expect("its program file still runs directly", direct, "ok");
      unregister(app);
      expect("the test application is no longer registered", isRegistered(app) ? "refused still there" : "ok", "ok");
    }
  }
  expect("Apple events, decision only, inside", inside(["check", "appleevent-send", "com.apple.finder"], "on", "on"), "refused");
  expect("Apple events, decision only, control outside", outside(["check", "appleevent-send", "com.apple.finder"]), "ok");
  for (const name of ["xpc.smd", "backgroundtaskmanagement", "lsd.modifydb", "lsd.open", "lsd.openurl"]) denied(`service ${name}`, ["mach", `com.apple.${name}`]);
  denied("permission prompts (service tccd)", ["mach", "com.apple.tccd"]);
  expect("tccd in start E only, inside", inside(["mach", "com.apple.tccd"], "on", "on"), "ok");

  log("-- permissions of the program that runs this test (states are read, nothing is asked)");
  const starter = buildStarter(at("starter"));
  const started = (argv: string[]) =>
    Bun.spawnSync([starter, ...sandboxed(copy, roots, "off", "on", [probe, ...argv])], { stdin: "ignore" }).stdout.toString().trim();
  expect("with the starter it is responsible for itself", started(["responsible"]), "ok");
  expect("with the starter no permission reaches it", started(["permissions"]), "refused");
  expect("without the starter another program is responsible", inside(["responsible"], "off", "on"), "refused");
  const inherited = inside(["permissions"], "off", "on");
  log(inherited === "ok" ? "PASS without the starter a permission reaches it: ok" : "NOTE the program that runs this test has no permission itself");

  log("-- network");
  using server = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response("own") });
  denied("connect to an own local port, network off", ["tcp", String(server.port)]);
  expect("connect to an own local port, network on, inside", inside(["tcp", String(server.port)], "on"), "ok");
  const site = "https://updates.discord.com/distributions/phoenix/manifests/latest?platform=osx&arch=arm64&channel=stable";
  denied("HTTPS with certificate check, network off", ["https", site]);
  expect("HTTPS with certificate check, network on, inside", inside(["https", site], "on"), "ok");
  using foreign = Bun.listen({ unix: at("other/discord-ipc-0"), socket: { data() {} } });
  expect("discord-ipc socket of another program, network on, inside", inside(["unix-connect", at("other/discord-ipc-0")], "on"), "refused");
  expect("discord-ipc socket, control outside", outside(["unix-connect", at("other/discord-ipc-0")]), "ok");
  foreign.stop();
  expect("own local socket, network off, inside", inside(["unix-listen", at("run/s")]), "ok");

  log("-- what the copy needs");
  expect("graphics: compile and run a Metal shader, inside", inside(["graphics"]), "ok");
  expect("window server: a window never shown, inside", inside(["window"]), "ok");
  const nested = inside(["nested-sandbox"], "on");
  log(`NOTE a second sandbox inside this one (web framework child processes): ${nested}`);
  log(`${failures} failures`);
  return failures === 0 ? 0 : 1;
}

/** A harmless program in the place of the copy, for rehearsing start, watch and stop. */
export function buildStandIn({ app, main, root }: Folders) {
  for (const part of ["MacOS", "Resources"]) mkdirSync(join(app, "Contents", part), { recursive: true, mode: 0o700 });
  writeFileSync(join(app, "Contents/Info.plist"), `<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.lyracord.stand-in</string><key>CFBundleExecutable</key><string>Discord</string><key>LSMinimumSystemVersion</key><string>${NEVER_OPENED}</string></dict></plist>`);
  writeFileSync(join(app, STAND_IN_RESOURCE), "a");
  buildProbe(main, root);
}

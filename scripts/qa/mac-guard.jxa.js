// Runs on the Mac: `osascript -l JavaScript -e <this file> -- <request as JSON>`.
// It identifies the target and acts in one process, and every event or capture names the target, so a
// focus change after the check cannot move the action to another application.

const MODIFIER_FLAGS = { shift: 0x20000, control: 0x40000, option: 0x80000, command: 0x100000 };

function run(argv) {
  return JSON.stringify(guard(JSON.parse(argv[0])));
}

function guard({ session, designated, action }) {
  ObjC.import("AppKit");
  ObjC.import("CoreGraphics");
  const refuse = (reason) => ({ done: false, reason: `refused: ${reason}` });

  const home = ObjC.unwrap($.NSHomeDirectory());
  const real = (path) => ObjC.unwrap($(path).stringByResolvingSymlinksInPath);
  const wanted = designated.startsWith("~/") ? home + designated.slice(1) : designated;
  const suffix = "/Discord.app/Contents/MacOS/Discord";
  const allowed = [`${home}/lyracord-qa/phoenix`, `${home}/Library/Application Support/Lyracord`];
  const protectedRoots = ["/Applications/Discord.app", `${home}/Library/Application Support/discord`];
  const protectedPath = (path) => protectedRoots.some((root) =>
    (path + "/").toLowerCase().startsWith(root.toLowerCase() + "/"));
  const files = $.NSFileManager.defaultManager;
  function safePath(path) {
    if (!path || protectedPath(path) || path !== wanted || !allowed.some((dir) => path === dir + suffix)) return false;
    let current = home;
    for (const component of path.slice(home.length + 1).split("/")) {
      current += "/" + component;
      const attrs = ObjC.deepUnwrap(files.attributesOfItemAtPathError(current, null));
      if (!attrs || attrs.NSFileType !== (current === path ? "NSFileTypeRegular" : "NSFileTypeDirectory")) return false;
      if (current === path && attrs.NSFileReferenceCount !== 1) return false;
    }
    const resolved = real(path);
    return resolved && !protectedPath(resolved) && resolved === wanted && files.isExecutableFileAtPath(path);
  }

  const front = () => $.NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier;
  const pid = front();
  const running = () => $.NSRunningApplication.runningApplicationWithProcessIdentifier(pid);
  const application = running();
  const name = application ? ObjC.unwrap(application.localizedName) : "unknown";
  const identity = (app) => `${pid}:${Math.round(app.launchDate.timeIntervalSince1970 * 1000)}`;
  if (!application || (action.kind !== "identify" && session !== identity(application)) ||
      !safePath(ObjC.unwrap(application.executableURL.path))) {
    return refuse(`the frontmost application is ${name}, not the expected Lyracord process`);
  }
  if (action.kind === "identify") return { done: true, session: identity(application) };
  const stillFront = () => {
    const app = running();
    return app && !app.terminated && identity(app) === session && safePath(ObjC.unwrap(app.executableURL.path)) && front() === pid;
  };

  // Both are questions only: neither shows a permission prompt.
  const permission = action.kind === "shot" ? "CGPreflightScreenCaptureAccess" : "CGPreflightPostEventAccess";
  ObjC.bindFunction(permission, ["bool", []]);
  if (!$[permission]()) return refuse(`${permission} says this permission is not granted`);

  ObjC.bindFunction("CGWindowListCopyWindowInfo", ["id", ["int", "int"]]);
  // 17: on screen only, without desktop elements. Front-most first.
  const window = ObjC.deepUnwrap($.CGWindowListCopyWindowInfo(17, 0)).find(
    (each) => each.kCGWindowOwnerPID === pid && each.kCGWindowLayer === 0,
  );
  if (!window) return refuse(`${name} has no window on screen`);

  switch (action.kind) {
    case "shot": {
      const { Width, Height } = window.kCGWindowBounds;
      if (!action.masks.length || action.masks.some(([x,y,w,h]) => x+w > Width || y+h > Height)) {
        return refuse("mask outside window");
      }
      if (!stillFront()) return refuse("target changed");
      // Include only this window, excluding shadows. Never write the unmasked source image.
      const image = $.CGWindowListCreateImage($.CGRectNull, 8, window.kCGWindowNumber, 1);
      if (!image || !stillFront()) return refuse("capture unavailable or target changed");
      const width = $.CGImageGetWidth(image), height = $.CGImageGetHeight(image);
      if (!width || !height || width * Height !== height * Width) return refuse("window resized");
      const context = $.CGBitmapContextCreate(null, width, height, 8, 0, $.CGColorSpaceCreateDeviceRGB(), 1);
      if (!context) return refuse("no bitmap context");
      $.CGContextDrawImage(context, $.CGRectMake(0, 0, width, height), image);
      $.CGContextSetRGBFillColor(context, 0, 0, 0, 1);
      const scale = width / Width;
      for (const [x, y, w, h] of action.masks) {
        const left = Math.floor(x * scale), top = Math.floor(y * scale);
        const right = Math.ceil((x+w) * scale), bottom = Math.ceil((y+h) * scale);
        $.CGContextFillRect(context, $.CGRectMake(left, height-bottom, right-left, bottom-top));
      }
      const bitmap = $.NSBitmapImageRep.alloc.initWithCGImage($.CGBitmapContextCreateImage(context));
      const png = bitmap.representationUsingTypeProperties(4, $({}));
      const file = home + action.file.slice(1);
      const qa = home + "/lyracord-qa";
      // Recheck at the write itself. NSDataWritingWithoutOverwriting (2) refuses existing leaves.
      const info = ObjC.deepUnwrap(files.attributesOfItemAtPathError(qa, null));
      const user = ObjC.deepUnwrap(files.attributesOfItemAtPathError(home, null));
      if (info.NSFileType !== "NSFileTypeDirectory" || info.NSFileOwnerAccountID !== user.NSFileOwnerAccountID ||
          real(qa) !== qa || !png.length || !png.writeToFileOptionsError(file, 2, null)) return refuse("cannot save masked image");
      return { done: true, file };
    }
    case "click": {
      const { X, Y, Width, Height } = window.kCGWindowBounds;
      if (action.x >= Width || action.y >= Height) return refuse(`the point is outside the ${Width}x${Height} window`);
      // These calls stay unbound: a rebound signature loses the mouse event object.
      for (const type of [1, 2]) {
        const event = $.CGEventCreateMouseEvent($(), type, $.CGPointMake(X + action.x, Y + action.y), 0);
        $.CGEventSetIntegerValueField(event, 91, window.kCGWindowNumber);
        $.CGEventSetIntegerValueField(event, 92, window.kCGWindowNumber);
        if (!stillFront()) return refuse("target changed");
        $.CGEventPostToPid(pid, event);
      }
      return { done: true };
    }
    case "key":
    case "text": {
      ObjC.bindFunction("CGEventCreateKeyboardEvent", ["id", ["id", "int", "bool"]]);
      ObjC.bindFunction("CGEventSetFlags", ["void", ["id", "int"]]);
      ObjC.bindFunction("CGEventKeyboardSetUnicodeString", ["void", ["id", "int", "void *"]]);
      ObjC.bindFunction("CGEventPostToPid", ["void", ["int", "id"]]);
      const press = (code, prepare) => {
        for (const down of [true, false]) {
          const event = $.CGEventCreateKeyboardEvent($(), code, down);
          prepare(event);
          if (!stillFront()) return false;
          $.CGEventPostToPid(pid, event);
        }
        return true;
      };
      if (action.kind === "key") {
        const flags = action.modifiers.reduce((all, each) => all | MODIFIER_FLAGS[each], 0);
        if (!press(action.code, (event) => $.CGEventSetFlags(event, flags))) return refuse("target changed");
      } else {
        for (const character of action.text) {
          const utf16 = $(character).dataUsingEncoding($.NSUTF16LittleEndianStringEncoding);
          if (!press(0, (event) => $.CGEventKeyboardSetUnicodeString(event, utf16.length / 2, utf16.bytes))) return refuse("target changed");
        }
      }
      return { done: true };
    }
    default:
      return refuse(`there is no process-bound way for ${action.kind}`);
  }
}

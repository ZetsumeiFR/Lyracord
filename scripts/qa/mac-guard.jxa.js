// Runs on the Mac: `osascript -l JavaScript -e <this file> -- <request as JSON>`.
// It identifies the target and acts in one process, and every event or capture names the target, so a
// focus change after the check cannot move the action to another application.

// Window sizes of the client's sign-in screen seen so far. Any other size is refused, not guessed.
const SIGN_IN_SIZES = [[1280, 800], [1280, 801]];
// The QR code was measured at x 740-1080, y 240-620. Everything right of this line is painted over.
const SIGN_IN_MASK_LEFT = 560;

const MODIFIER_FLAGS = { shift: 0x20000, control: 0x40000, option: 0x80000, command: 0x100000 };

function run(argv) {
  return JSON.stringify(guard(JSON.parse(argv[0])));
}

function bytesOf(data) {
  const digits = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const bytes = [];
  let bits = 0, count = 0;
  for (const digit of ObjC.unwrap(data.base64EncodedStringWithOptions(0)).replace(/=+$/, "")) {
    bits = (bits << 6) | digits.indexOf(digit);
    count += 6;
    if (count < 8) continue;
    count -= 8;
    bytes.push((bits >> count) & 255);
    bits &= (1 << count) - 1;
  }
  return bytes;
}

/**
 * What the kernel knows about a process: its program's path and its start time in milliseconds.
 * Neither can be set by the program. Undefined when anything is missing or doubtful.
 */
function kernelIdentity(pid) {
  ObjC.bindFunction("proc_pidinfo", ["int", ["int", "int", "unsigned long long", "void *", "int"]]);
  ObjC.bindFunction("proc_pidpath", ["int", ["int", "void *", "unsigned int"]]);
  const info = $.NSMutableData.dataWithLength(136);
  // 3: PROC_PIDTBSDINFO, a struct proc_bsdinfo of 136 bytes.
  if ($.proc_pidinfo(pid, 3, 0, info.mutableBytes, 136) !== 136) return undefined;
  const bytes = bytesOf(info);
  const number = (at, size) => bytes.slice(at, at + size).reduceRight((value, byte) => value * 256 + byte, 0);
  const seconds = number(120, 8), micros = number(128, 8);
  const started = seconds * 1000 + Math.floor(micros / 1000);
  if (number(12, 4) !== pid || micros >= 1e6 || !/^[1-9]\d{12}$/.test(String(started)) || started > Date.now()) return undefined;
  const buffer = $.NSMutableData.dataWithLength(4096);
  const length = $.proc_pidpath(pid, buffer.mutableBytes, 4096);
  if (length <= 0) return undefined;
  const text = $.NSString.alloc.initWithDataEncoding(buffer.subdataWithRange($.NSMakeRange(0, length)), 4);
  return { started, path: ObjC.unwrap(text) };
}

function guard({ session, designated, action }) {
  ObjC.import("AppKit");
  ObjC.import("CoreGraphics");
  const refuse = (reason) => ({ done: false, reason: `refused: ${reason}` });

  const home = ObjC.unwrap($.NSHomeDirectory());
  const real = (path) => ObjC.unwrap($(path).stringByResolvingSymlinksInPath);
  const wanted = designated.startsWith("~/") ? home + designated.slice(1) : designated;
  const program = "Contents/MacOS/Discord";
  const allowed = [`${home}/lyracord-qa/phoenix/Discord.app/${program}`,
    `${home}/Library/Application Support/Lyracord/client/Lyracord Phoenix.app/Contents/MacOS/Lyracord Phoenix`];
  const protectedRoots = ["/Applications/Discord.app", `${home}/Library/Application Support/discord`];
  const protectedPath = (path) => protectedRoots.some((root) =>
    (path + "/").toLowerCase().startsWith(root.toLowerCase() + "/"));
  const files = $.NSFileManager.defaultManager;
  function safePath(path) {
    if (!path || protectedPath(path) || path !== wanted || !allowed.includes(path)) return false;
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
  // Launch Services gives no launch time to a program started inside the sandbox, so ask the kernel.
  const identity = () => {
    const kernel = kernelIdentity(pid);
    return kernel && safePath(kernel.path) ? `${pid}:${kernel.started}` : undefined;
  };
  const current = application && identity();
  if (!current || (action.kind !== "identify" && session !== current) ||
      !safePath(ObjC.unwrap(application.executableURL.path))) {
    return refuse(`the frontmost application is ${name}, not the expected Lyracord process`);
  }
  if (action.kind === "identify") return { done: true, session: current };
  const stillFront = () => {
    const app = running();
    return app && !app.terminated && identity() === session && safePath(ObjC.unwrap(app.executableURL.path)) && front() === pid;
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
      const masks = [...action.masks];
      if (action.signIn) {
        if (!SIGN_IN_SIZES.some(([w, h]) => w === Width && h === Height)) {
          return refuse(`${Width}x${Height} is not a known size of the sign-in window`);
        }
        masks.push([SIGN_IN_MASK_LEFT, 0, Width - SIGN_IN_MASK_LEFT, Height]);
      }
      if (!masks.length || masks.some(([x,y,w,h]) => x+w > Width || y+h > Height)) {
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
      for (const [x, y, w, h] of masks) {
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

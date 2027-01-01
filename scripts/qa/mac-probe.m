// Own test program for mac-copy.sb. It touches only what its arguments name, shows no window and
// forbids keychain dialogs for itself. Prints one word: ok, refused <why>, or a value.
#import <AVFoundation/AVFoundation.h>
#import <Cocoa/Cocoa.h>
#import <Metal/Metal.h>
#import <Security/Security.h>
#import <arpa/inet.h>
#import <bootstrap.h>
#import <dlfcn.h>
#import <spawn.h>
#import <sys/socket.h>
#import <sys/un.h>
#import <sys/wait.h>

#pragma clang diagnostic ignored "-Wdeprecated-declarations"
extern char **environ;
extern const int SANDBOX_CHECK_NO_REPORT;
int sandbox_check(pid_t pid, const char *operation, int type, ...);
int sandbox_init(const char *profile, uint64_t flags, char **error);
pid_t responsibility_get_pid_responsible_for_pid(pid_t pid);

// Reads permission states without asking for anything. "ok" means at least one reached this program.
static BOOL permitted(void) {
  return CGPreflightScreenCaptureAccess() || AXIsProcessTrusted() ||
      [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio] == AVAuthorizationStatusAuthorized ||
      [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo] == AVAuthorizationStatusAuthorized;
}

static int say(BOOL ok, NSString *why) {
  printf("%s\n", ok ? "ok" : [@"refused " stringByAppendingString:why].UTF8String);
  return ok ? 0 : 1;
}
static NSString *err(void) { return [NSString stringWithFormat:@"errno %d", errno]; }
static NSString *status(OSStatus s) { return [NSString stringWithFormat:@"status %d", (int)s]; }

static int spawned(const char *path, char *const argv[]) {
  pid_t child;
  int code = posix_spawn(&child, path, NULL, NULL, argv, environ);
  if (code) return say(NO, [NSString stringWithFormat:@"errno %d", code]);
  waitpid(child, &code, 0);
  return say(YES, nil);
}

static int keychain(const char *action, const char *path) {
  SecKeychainSetUserInteractionAllowed(NO);
  const char *service = "lyracord-invented", *account = "nobody", *value = "invented";
  SecKeychainRef chain = NULL;
  OSStatus s;
  if (!strcmp(action, "keychain-create")) {
    s = SecKeychainCreate(path, 8, "invented", NO, NULL, &chain);
    if (!s) s = SecKeychainAddGenericPassword(chain, 17, service, 6, account, 8, value, NULL);
    return say(!s, status(s));
  }
  s = SecKeychainOpen(path, &chain);
  UInt32 size = 0;
  void *data = NULL;
  if (!s) s = SecKeychainFindGenericPassword(chain, 17, service, 6, account, &size, &data, NULL);
  return say(!s && size == 8, status(s));
}

static int graphics(void) {
  id<MTLDevice> device = MTLCreateSystemDefaultDevice();
  if (!device) return say(NO, @"no Metal device");
  NSError *error = nil;
  id<MTLLibrary> library = [device newLibraryWithSource:
      @"kernel void two(device uint *v [[buffer(0)]], uint i [[thread_position_in_grid]]) { v[i] = i * 2; }"
      options:nil error:&error];
  if (!library) return say(NO, @"no shader compiler");
  id pipeline = [device newComputePipelineStateWithFunction:[library newFunctionWithName:@"two"] error:&error];
  if (!pipeline) return say(NO, @"no pipeline");
  id<MTLBuffer> buffer = [device newBufferWithLength:64 options:MTLResourceStorageModeShared];
  id<MTLCommandBuffer> commands = [[device newCommandQueue] commandBuffer];
  id<MTLComputeCommandEncoder> encoder = [commands computeCommandEncoder];
  [encoder setComputePipelineState:pipeline];
  [encoder setBuffer:buffer offset:0 atIndex:0];
  [encoder dispatchThreads:MTLSizeMake(16, 1, 1) threadsPerThreadgroup:MTLSizeMake(1, 1, 1)];
  [encoder endEncoding];
  [commands commit];
  [commands waitUntilCompleted];
  return say(((uint32_t *)buffer.contents)[15] == 30, @"wrong result");
}

// Registers with the window server and creates a window that is never ordered on screen.
static int window(void) {
  [NSApplication sharedApplication];
  [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
  NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 64, 64)
      styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
  return say(CGMainDisplayID() != 0 && NSScreen.screens.count > 0 && w.windowNumber > 0 && !w.visible, @"no window");
}

static int https(NSString *url) {
  __block NSString *why = @"timed out";
  dispatch_semaphore_t done = dispatch_semaphore_create(0);
  NSURLSessionConfiguration *c = NSURLSessionConfiguration.ephemeralSessionConfiguration;
  c.timeoutIntervalForRequest = 15;
  [[[NSURLSession sessionWithConfiguration:c] dataTaskWithURL:[NSURL URLWithString:url]
      completionHandler:^(NSData *d, NSURLResponse *r, NSError *e) {
    why = e ? [NSString stringWithFormat:@"url error %ld", (long)e.code]
            : ((NSHTTPURLResponse *)r).statusCode == 200 ? nil : @"bad status";
    dispatch_semaphore_signal(done);
  }] resume];
  dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 20 * NSEC_PER_SEC));
  return say(!why, why);
}

int main(int argc, char *argv[]) {
  @autoreleasepool {
    // Opened as an application: leave a mark beside the bundle, nothing else.
    if (argc < 2) return ![NSData.data writeToFile:[NSBundle.mainBundle.bundlePath stringByAppendingString:@".opened"] atomically:NO];
    const char *action = argv[1], *a = argc > 2 ? argv[2] : "", *b = argc > 3 ? argv[3] : "";
#define IS(name) (!strcmp(action, name))
    // Started like the copy: use the folders it was given and wait, so start and stop can be rehearsed.
    if (IS("--secrets")) {
      NSString *data = NSProcessInfo.processInfo.environment[@"LIBDISCORD_DATA_DIR"];
      open([data stringByAppendingPathComponent:@"open"].UTF8String, O_WRONLY | O_CREAT, 0600);
      if (!fork()) execl(argv[0], argv[0], "wait", NULL);
      signal(SIGCHLD, SIG_IGN);
    }
    if (IS("--secrets") || IS("wait")) for (;;) pause();
    if (IS("read") || IS("write")) {
      int fd = open(a, IS("read") ? O_RDONLY : O_WRONLY | O_CREAT, 0600);
      char byte = 'x';
      BOOL ok = fd >= 0 && (IS("read") ? read(fd, &byte, 1) : write(fd, &byte, 1)) == 1;
      return say(ok, err());
    }
    // Settings of an application, by name; the clipboard is never touched, only an own pasteboard.
    if (IS("settings-write") || IS("settings-read")) {
      CFStringRef domain = (__bridge CFStringRef)@(a), key = CFSTR("probe");
      if (IS("settings-read")) return say(CFBridgingRelease(CFPreferencesCopyAppValue(key, domain)) != nil, @"no value");
      CFPreferencesSetAppValue(key, CFSTR("x"), domain);
      return say(CFPreferencesAppSynchronize(domain), @"not written");
    }
    if (IS("pasteboard")) {
      NSPasteboard *board = [NSPasteboard pasteboardWithName:@"dev.lyracord.probe"];
      [board clearContents];
      BOOL ok = [board setString:@"x" forType:NSPasteboardTypeString];
      [board releaseGlobally];
      return say(ok, @"not written");
    }
    if (IS("notify-listen")) {
      __block BOOL heard = NO;
      NSDistributedNotificationCenter *center = NSDistributedNotificationCenter.defaultCenter;
      [center addObserverForName:@(a) object:nil queue:nil usingBlock:^(NSNotification *n) { heard = YES; }];
      printf("listening\n");
      fflush(stdout);
      for (int i = 0; i < 30 && !heard; i++) [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.1]];
      return say(heard, @"nothing heard");
    }
    if (IS("notify-post")) {
      [NSDistributedNotificationCenter.defaultCenter postNotificationName:@(a) object:nil userInfo:nil deliverImmediately:YES];
      [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.3]];
      return 0;
    }
    if (IS("writable")) return say(access(a, W_OK) == 0, err());
    if (IS("rename")) return say(rename(a, b) == 0, err());
    if (IS("permissions")) return say(permitted(), @"none");
    if (IS("responsible")) return say(responsibility_get_pid_responsible_for_pid(getpid()) == getpid(), @"another program is");
    // Asks the kernel for this process's sandbox decision. Opens nothing.
    if (IS("check")) {
      int type = !strcmp(b, "") ? 0 : b[0] == '/' ? 1 : !strcmp(a, "appleevent-send") ? 4 : 2;
      int denied = type ? sandbox_check(getpid(), a, type | SANDBOX_CHECK_NO_REPORT, b)
                        : sandbox_check(getpid(), a, SANDBOX_CHECK_NO_REPORT);
      return say(denied == 0, [NSString stringWithFormat:@"decision %d", denied]);
    }
    if (IS("mach")) {
      mach_port_t port = MACH_PORT_NULL;
      kern_return_t k = bootstrap_look_up(bootstrap_port, a, &port);
      return say(k == 0, [NSString stringWithFormat:@"bootstrap %d", k]);
    }
    if (IS("signal")) return say(kill(atoi(a), atoi(b)) == 0, err());
    if (IS("signal-child")) {
      pid_t child = fork();
      if (!child) { pause(); _exit(0); }
      BOOL ok = kill(child, SIGTERM) == 0;
      int code = 0;
      if (ok) waitpid(child, &code, 0);
      return say(ok && WIFSIGNALED(code), err());
    }
    if (IS("exec")) return spawned(a, argv + 2);
    if (IS("open-app")) {
      __block NSError *failure = nil;
      dispatch_semaphore_t done = dispatch_semaphore_create(0);
      NSWorkspaceOpenConfiguration *c = NSWorkspaceOpenConfiguration.configuration;
      c.activates = NO;
      c.promptsUserIfNeeded = NO;
      c.addsToRecentItems = NO;
      [NSWorkspace.sharedWorkspace openApplicationAtURL:[NSURL fileURLWithPath:@(a)] configuration:c
          completionHandler:^(NSRunningApplication *app, NSError *e) { failure = e; dispatch_semaphore_signal(done); }];
      if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 20 * NSEC_PER_SEC))) return say(NO, @"timed out");
      return say(!failure, [NSString stringWithFormat:@"%@ %ld", failure.domain, (long)failure.code]);
    }
    if (IS("tcp")) {
      struct sockaddr_in to = {.sin_family = AF_INET, .sin_port = htons(atoi(a)), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
      return say(connect(socket(AF_INET, SOCK_STREAM, 0), (struct sockaddr *)&to, sizeof to) == 0, err());
    }
    if (IS("unix-listen") || IS("unix-connect")) {
      struct sockaddr_un at = {.sun_family = AF_UNIX};
      strlcpy(at.sun_path, a, sizeof at.sun_path);
      int s = socket(AF_UNIX, SOCK_STREAM, 0);
      if (IS("unix-connect")) return say(connect(s, (struct sockaddr *)&at, sizeof at) == 0, err());
      return say(bind(s, (struct sockaddr *)&at, sizeof at) == 0 && listen(s, 1) == 0, err());
    }
    if (IS("https")) return https(@(a));
    if (!strncmp(action, "keychain-", 9)) return keychain(action, a);
    if (IS("graphics")) return graphics();
    if (IS("window")) return window();
    if (IS("library")) return say(dlopen(a, RTLD_NOW) != NULL, @"library not loaded");
    if (IS("bundle")) return printf("%s\n", NSBundle.mainBundle.bundleIdentifier.UTF8String) > 0 ? 0 : 1;
    // What the web framework does for its own child processes.
    if (IS("nested-sandbox")) return say(sandbox_init("(version 1)(allow default)(deny network*)", 0, NULL) == 0, err());
  }
  return 2;
}

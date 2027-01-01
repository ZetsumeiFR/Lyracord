// What a program of the copy, or one outside it, tries to do. Each step prints one line: its name and the answer of macOS.
// Shows no window and no dialog.
#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#import <Metal/Metal.h>
#import <Security/Security.h>
#include <errno.h>
#include <fcntl.h>
#include <sandbox.h>
#include <signal.h>
#include <spawn.h>
#include <sys/stat.h>
#include <sys/wait.h>

extern char **environ;
// Not public, so for tests only.
int sandbox_check(pid_t pid, const char *operation, int kind, ...);
char *sandbox_extension_issue_file(const char *kind, const char *path, uint32_t flags);

static int is_sandboxed(void) { return sandbox_check(getpid(), NULL, 0); }

static void answer(const char *what, bool worked) { printf("%s %s\n", what, worked ? "ok" : errno == EPERM ? "refused" : strerror(errno)); }

static NSString *frameworks(void) {
  // For the file chooser, the camera, the clipboard, links and graphics. Only prepares or asks.
  [NSApplication sharedApplication];
  [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
  NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
  [board setString:@"x" forType:NSPasteboardTypeString];
  bool has_board = [[board stringForType:NSPasteboardTypeString] isEqual:@"x"];
  [board releaseGlobally];
  NSArray *kinds = @[AVCaptureDeviceTypeBuiltInWideAngleCamera, AVCaptureDeviceTypeMicrophone];
  NSUInteger cameras = [AVCaptureDeviceDiscoverySession discoverySessionWithDeviceTypes:kinds mediaType:AVMediaTypeVideo position:AVCaptureDevicePositionUnspecified].devices.count;
  NSUInteger sounds = [AVCaptureDeviceDiscoverySession discoverySessionWithDeviceTypes:kinds mediaType:AVMediaTypeAudio position:AVCaptureDevicePositionUnspecified].devices.count;
  NSURL *browser = [NSWorkspace.sharedWorkspace URLForApplicationToOpenURL:[NSURL URLWithString:@"https://example.com"]];
  return [NSString stringWithFormat:@"chooser %d saver %d clipboard %d cameras %lu microphones %lu browser %d graphics %d downloads %d",
      NSOpenPanel.openPanel != nil, NSSavePanel.savePanel != nil, has_board, cameras, sounds, browser != nil, MTLCreateSystemDefaultDevice() != nil,
      access([NSHomeDirectory() stringByAppendingString:@"/Downloads"].fileSystemRepresentation, W_OK) == 0];
}

static void keychain(const char *file, NSString *action) {
  SecKeychainSetUserInteractionAllowed(false);
  SecKeychainRef place = NULL;
  SecKeychainOpen(file, &place);
  NSMutableDictionary *query = [@{(__bridge id)kSecClass : (__bridge id)kSecClassGenericPassword,
    (__bridge id)kSecAttrService : @"com.discord.libdiscord.storage.integrated"} mutableCopy];
  query[(__bridge id)kSecMatchSearchList] = @[ (__bridge id)place ];
  OSStatus status = -1;
  CFTypeRef found = NULL;
  if ([action isEqual:@"read"]) { query[(__bridge id)kSecReturnData] = @YES; status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &found); }
  if ([action isEqual:@"update"]) status = SecItemUpdate((__bridge CFDictionaryRef)query, (__bridge CFDictionaryRef)@{(__bridge id)kSecValueData : [@"changed" dataUsingEncoding:NSUTF8StringEncoding]});
  if ([action isEqual:@"delete"]) status = SecItemDelete((__bridge CFDictionaryRef)query);
  printf("keychain-%s %d\n", action.UTF8String, (int)status);
}

// Starts a program with the steps up to "end", and waits for it. As the web framework does, when it gets a profile.
static void start(const char *program, char *steps[], const char *profile) {
  int ends[2] = {-1, -1}, count = 0;
  char flag[40], *arguments[64] = {(char *)program};
  while (strcmp(steps[count], "end")) { arguments[count + 1] = steps[count]; count++; }
  if (profile) {
    pipe(ends);
    fcntl(ends[1], F_SETFD, FD_CLOEXEC);
    snprintf(flag, sizeof flag, "--seatbelt-client=%d", ends[0]);
    arguments[count + 1] = flag;
  }
  fflush(stdout);
  pid_t pid = 0;
  errno = posix_spawn(&pid, program, NULL, NULL, arguments, environ);
  if (errno) { answer("start", false); return; }
  if (profile) { write(ends[1], profile, strlen(profile)); close(ends[1]); close(ends[0]); }
  int status = 0;
  waitpid(pid, &status, 0);
  if (status) printf("ended %d\n", WEXITSTATUS(status));
}

// The number of arguments that the step took, or 0 when it is none of these.
static int probe(char *arguments[]) {
  NSString *step = @(arguments[0]);
  const char *more = arguments[1];
  if ([step isEqual:@"sandboxed"]) { printf("sandboxed %d\n", is_sandboxed()); return 1; }
  if ([step isEqual:@"frameworks"]) { printf("%s\n", frameworks().UTF8String); return 1; }
  if (!more) return 0;
  if ([step isEqual:@"read"]) { int file = open(more, O_RDONLY); answer("read", file >= 0); close(file); return 2; }
  if ([step isEqual:@"write"]) { int file = open(more, O_WRONLY); answer("write", file >= 0); close(file); return 2; }
  if ([step isEqual:@"create"]) { int file = open(more, O_WRONLY | O_CREAT | O_EXCL, 0600); answer("create", file >= 0); close(file); return 2; }
  // Lets a program in a stricter sandbox read this file. The web framework gives its helpers such passes.
  if ([step isEqual:@"pass"]) { answer("pass", sandbox_extension_issue_file("com.apple.app-sandbox.read", more, 0) != NULL); return 2; }
  if ([step isEqual:@"look"]) { struct stat found; answer("look", stat(more, &found) == 0); return 2; }
  if ([step isEqual:@"writable"]) { answer("writable", access(more, W_OK) == 0); return 2; }
  if ([step isEqual:@"signal"]) { answer("signal", kill(atoi(more), SIGTERM) == 0); return 2; }
  if ([step isEqual:@"setting"]) {
    CFStringRef domain = (__bridge CFStringRef) @(more);
    CFPreferencesSetAppValue(CFSTR("probe"), CFSTR("x"), domain);
    printf("setting %s\n", CFPreferencesAppSynchronize(domain) ? "ok" : "refused");
    return 2;
  }
  if ([step isEqual:@"setting-of"]) {
    id value = CFBridgingRelease(CFPreferencesCopyAppValue(CFSTR("probe"), (__bridge CFStringRef) @(more)));
    printf("setting-of %s\n", value ? "ok" : "nothing");
    return 2;
  }
  // Written by a program that somebody else started.
  if ([step isEqual:@"mark"]) {
    [[NSString stringWithFormat:@"sandboxed %d", is_sandboxed()] writeToFile:@(more) atomically:YES encoding:NSUTF8StringEncoding error:NULL];
    return 2;
  }
  if ([step isEqual:@"keychain"]) { keychain(more, @(arguments[2])); return 3; }
  if ([step isEqual:@"start"] || [step isEqual:@"web"]) {
    bool is_web = [step isEqual:@"web"];
    NSString *profile = is_web ? [NSString stringWithContentsOfFile:@(arguments[2]) encoding:NSUTF8StringEncoding error:NULL] : nil;
    char **steps = arguments + (is_web ? 3 : 2);
    start(more, steps, profile.UTF8String);
    int count = 0;
    while (strcmp(steps[count], "end")) count++;
    return (int)(steps - arguments) + count + 1;
  }
  // An application that leaves a mark, opened as the client opens a link.
  if ([step isEqual:@"open-app"]) {
    NSWorkspaceOpenConfiguration *how = [NSWorkspaceOpenConfiguration configuration];
    how.activates = NO;
    how.addsToRecentItems = NO;
    how.promptsUserIfNeeded = NO;
    how.createsNewApplicationInstance = YES;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    [NSWorkspace.sharedWorkspace openApplicationAtURL:[NSURL fileURLWithPath:@(more)] configuration:how completionHandler:^(NSRunningApplication *app, NSError *error) {
      printf("open-app %s\n", error ? "refused" : "ok");
      dispatch_semaphore_signal(done);
    }];
    dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
    return 2;
  }
  return 0;
}

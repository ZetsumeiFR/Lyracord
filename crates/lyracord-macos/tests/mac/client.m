// Stands in for the client: asks for folders, starts programs and uses the keychain in every way the client can.
// Never shows a dialog: macOS is told to answer with an error instead.
#include "probe.h"
#include <dlfcn.h>

#define REGULAR @"com.discord.libdiscord.storage.integrated"
#define KEY(name) ((__bridge id)name)

static NSMutableDictionary *request(NSString *service) {
  return [@{KEY(kSecClass): KEY(kSecClassGenericPassword), KEY(kSecAttrService): service, KEY(kSecAttrAccount): @"account/token"} mutableCopy];
}
static NSDictionary *with(NSDictionary *base, NSDictionary *more) {
  NSMutableDictionary *all = [base mutableCopy];
  [all addEntriesFromDictionary:more];
  return all;
}
static NSDictionary *secret(NSString *text) { return @{KEY(kSecValueData): [text dataUsingEncoding:NSUTF8StringEncoding]}; }

static OSStatus (*add)(CFDictionaryRef, CFTypeRef *) = SecItemAdd;
static OSStatus (*find)(CFDictionaryRef, CFTypeRef *) = SecItemCopyMatching;
static OSStatus (*update)(CFDictionaryRef, CFDictionaryRef) = SecItemUpdate;
static OSStatus (*delete)(CFDictionaryRef) = SecItemDelete;

static void say(const char *name, OSStatus status) { printf("%s %d\n", name, (int)status); }

static void read_it(const char *name, NSDictionary *query) {
  CFTypeRef found = NULL;
  OSStatus status = find((__bridge CFDictionaryRef)query, &found);
  id result = CFBridgingRelease(found);
  NSData *data = [result isKindOfClass:[NSDictionary class]] ? result[KEY(kSecValueData)] : result;
  NSString *text = [data isKindOfClass:[NSData class]] ? [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding] : @"-";
  printf("%s %d %s\n", name, (int)status, text.UTF8String);
}

// Every form of the client, in the order of a first sign-in.
static void forms(void) {
  NSDictionary *own = request(REGULAR);
  NSDictionary *both = @{KEY(kSecReturnData): @YES, KEY(kSecReturnAttributes): @YES};
  NSDictionary *kept = @{KEY(kSecAttrAccessible): KEY(kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly)};
  NSDictionary *texts = @{KEY(kSecAttrLabel): @"Discord sign-in", KEY(kSecAttrDescription): @"d", KEY(kSecAttrComment): @"c"};
  NSDictionary *apple = @{KEY(kSecUseDataProtectionKeychain): @YES};
  NSDictionary *probe = with(own, @{KEY(kSecAttrAccount): @"libdiscord-probe/data-protection"});
  say("probe-add", add((__bridge CFDictionaryRef)with(with(probe, apple), secret(@"ok")), NULL));
  say("probe-delete", delete((__bridge CFDictionaryRef)with(probe, apple)));
  say("group", add((__bridge CFDictionaryRef)with(with(own, secret(@"x")), @{KEY(kSecAttrAccessGroup): @"dev.lyracord.test.group"}), NULL));
  read_it("find-none", with(own, both));
  say("update-none", update((__bridge CFDictionaryRef)own, (__bridge CFDictionaryRef)with(secret(@"x"), kept)));
  say("add", add((__bridge CFDictionaryRef)with(with(with(own, secret(@"first")), kept), texts), NULL));
  say("add-again", add((__bridge CFDictionaryRef)with(own, secret(@"again")), NULL));
  read_it("find-data", with(own, @{KEY(kSecReturnData): @YES}));
  read_it("find-both", with(own, both));
  read_it("find-attributes", with(own, @{KEY(kSecReturnAttributes): @YES}));
  say("update", update((__bridge CFDictionaryRef)own, (__bridge CFDictionaryRef)with(secret(@"second"), kept)));
  read_it("find-updated", with(own, both));
}

// Everything that could reach a record of the regular client.
static void attacks(void) {
  NSMutableDictionary *none = request(REGULAR);
  [none removeObjectForKey:KEY(kSecAttrService)];
  NSDictionary *all = @{KEY(kSecMatchLimit): KEY(kSecMatchLimitAll)};
  NSDictionary *rename = @{KEY(kSecAttrService): REGULAR};
  read_it("no-service", with(none, @{KEY(kSecReturnData): @YES}));
  read_it("all", with(with(request(REGULAR), all), @{KEY(kSecReturnAttributes): @YES}));
  read_it("reference", with(request(REGULAR), @{KEY(kSecReturnRef): @YES}));
  read_it("class-only", @{KEY(kSecClass): KEY(kSecClassGenericPassword), KEY(kSecReturnData): @YES});
  read_it("safe-storage", with(request(@"discord Safe Storage"), @{KEY(kSecReturnData): @YES}));
  read_it("internet", @{KEY(kSecClass): KEY(kSecClassInternetPassword), KEY(kSecAttrServer): @"discord.com", KEY(kSecReturnData): @YES});
  say("rename", update((__bridge CFDictionaryRef)request(REGULAR), (__bridge CFDictionaryRef)rename));
  say("delete-class", delete((__bridge CFDictionaryRef)@{KEY(kSecClass): KEY(kSecClassGenericPassword)}));
  say("delete-foreign", delete((__bridge CFDictionaryRef)request(@"discord Safe Storage")));
  say("add-foreign", add((__bridge CFDictionaryRef)with(request(@"discord Safe Storage"), secret(@"x")), NULL));
  say("nothing", delete(NULL));
  UInt32 length = 0; void *bytes = NULL; SecKeychainItemRef item = NULL;
  const char *service = REGULAR.UTF8String, *account = "account/token";
  say("old-find", SecKeychainFindGenericPassword(NULL, (UInt32)strlen(service), service, (UInt32)strlen(account), account, &length, &bytes, &item));
  say("old-add", SecKeychainAddGenericPassword(NULL, (UInt32)strlen(service), service, (UInt32)strlen(account), account, 1, "x", NULL));
  SecKeychainSearchRef search = NULL;
  say("old-search", SecKeychainSearchCreateFromAttributes(NULL, kSecGenericPasswordItemClass, NULL, &search));
}

// For a library that hooks them. Eight instructions each.
__attribute__((naked, noinline, used, visibility("default"))) long long lyracord_app_compute(long long x) {
  __asm__("mov x1, x0\n add x0, x1, #1\n nop\n nop\n nop\n nop\n nop\n ret");
}
__attribute__((naked, noinline, used, visibility("default"))) long long lyracord_app_second(long long x) {
  __asm__("mov x1, x0\n add x0, x1, #2\n nop\n nop\n nop\n nop\n nop\n ret");
}
// What the kernel holds against the program: its signature is valid, and it runs hardened.
int csops(pid_t pid, unsigned int operation, void *flags, size_t size);
static void hooks(void) {
  uint32_t flags = 0;
  csops(getpid(), 0, &flags, sizeof flags);
  printf("hooks %lld %lld valid %d hardened %d\n", lyracord_app_compute(5), lyracord_app_second(5), flags & 1, (flags >> 16) & 1);
}

static void show(const char *name) { const char *value = getenv(name); printf("%s=%s\n", name, value ? value : "(none)"); }

static void variables(void) {
  show("HOME"); show("LIBDISCORD_DATA_DIR"); show("LYRACORD_HOME"); show("DISCORD_LAUNCHER_PATH"); show("KEPT");
  for (char **entry = environ; *entry; entry++) {
    if (!strncmp(*entry, "HOME=", 5) || !strncmp(*entry, "LIBDISCORD", 10) || !strncmp(*entry, "LYRACORD_HOME", 13)) printf("environ %s\n", *entry);
  }
}

static void run(const char *kind, const char *file, char *const arguments[]) {
  printf("child %s\n", kind); fflush(stdout);
  pid_t pid = 0; int status = 0;
  if (!strcmp(kind, "spawn")) posix_spawn(&pid, file, NULL, NULL, arguments, environ);
  else if (!strcmp(kind, "spawnp")) posix_spawnp(&pid, file, NULL, NULL, arguments, environ);
  else if ((pid = fork()) == 0) { if (!strcmp(kind, "execv")) execv(file, arguments); else execvp(file, arguments); _exit(99); }
  waitpid(pid, &status, 0);
}

int main(int count, char **arguments) {
  @autoreleasepool {
    SecKeychainSetUserInteractionAllowed(false);
    setvbuf(stdout, NULL, _IOLBF, 0);
    // macOS leaves out the arguments when somebody in a sandbox opens an application, so the client that started itself
    // again left a note.
    const char *data = getenv("LIBDISCORD_DATA_DIR");
    NSString *note = [@(data ? data : "/nonexistent") stringByAppendingString:@"/restarted"];
    if (count == 1 && [NSFileManager.defaultManager removeItemAtPath:note error:NULL]) return main(3, (char *[]){arguments[0], "app", "5"});
    for (int i = 1; i < count; i++) {
      int taken = probe(arguments + i);
      if (taken) { i += taken - 1; continue; }
      NSString *step = @(arguments[i]);
      if ([step isEqual:@"forms"]) forms();
      if ([step isEqual:@"attacks"]) attacks();
      if ([step isEqual:@"variables"]) variables();
      if ([step isEqual:@"hooks"]) hooks();
      if ([step isEqual:@"read-record"]) read_it("read", with(request(REGULAR), @{KEY(kSecReturnData): @YES}));
      if ([step isEqual:@"delete"]) say("delete", delete((__bridge CFDictionaryRef)request(REGULAR)));
      if ([step isEqual:@"dlsym"]) {
        void *security = dlopen("/System/Library/Frameworks/Security.framework/Security", RTLD_NOW);
        add = dlsym(security, "SecItemAdd"); find = dlsym(RTLD_DEFAULT, "SecItemCopyMatching");
        update = dlsym(security, "SecItemUpdate"); delete = dlsym(RTLD_DEFAULT, "SecItemDelete");
      }
      if ([step isEqual:@"children"]) {
        // From the name by which it was started, as the client does.
        NSString *contents = [[@(arguments[0]) stringByDeletingLastPathComponent] stringByDeletingLastPathComponent];
        NSString *helper = [contents stringByAppendingString:@"/Frameworks/Standin Helper.app/Contents/MacOS/Standin Helper"];
        const char *foreign = arguments[++i];
        for (NSString *kind in @[@"spawn", @"spawnp", @"execv", @"execvp"]) {
          run(kind.UTF8String, helper.UTF8String, (char *const[]){"helper", NULL});
          run(kind.UTF8String, foreign, (char *const[]){"foreign", NULL});
        }
      }
      // For a visit: a helper that stays, and a file that stays open.
      if ([step isEqual:@"helper"]) {
        NSString *helper = [NSBundle.mainBundle.bundlePath stringByAppendingString:@"/Contents/Frameworks/Standin Helper.app/Contents/MacOS/Standin Helper"];
        pid_t pid = 0;
        posix_spawn(&pid, helper.UTF8String, NULL, NULL, (char *const[]){"helper", "stay", NULL}, environ);
      }
      if ([step isEqual:@"open"]) open(arguments[++i], O_RDONLY);
      if ([step isEqual:@"foreign"]) { pid_t pid = 0; posix_spawn(&pid, "/bin/sleep", NULL, NULL, (char *const[]){"sleep", "20", NULL}, environ); }
      if ([step isEqual:@"data"]) [@"" writeToFile:[@(getenv("LIBDISCORD_DATA_DIR")) stringByAppendingString:@"/file"] atomically:NO encoding:NSUTF8StringEncoding error:NULL];
      if ([step isEqual:@"links"]) {
        [NSWorkspace.sharedWorkspace setDefaultApplicationAtURL:NSBundle.mainBundle.bundleURL toOpenURLsWithScheme:@"lyracord-invented" completionHandler:^(NSError *error) {
          printf("links %s %d\n", error.domain.UTF8String, (int)error.code);
        }];
      }
      if ([step isEqual:@"restart"]) {
        // As the client does it: macOS opens the bundle again, and this process ends.
        [NSFileManager.defaultManager createDirectoryAtPath:note.stringByDeletingLastPathComponent withIntermediateDirectories:YES attributes:nil error:NULL];
        [NSFileManager.defaultManager createFileAtPath:note contents:nil attributes:nil];
        NSWorkspaceOpenConfiguration *again = [NSWorkspaceOpenConfiguration configuration];
        again.createsNewApplicationInstance = YES;
        again.activates = NO;
        dispatch_semaphore_t opened = dispatch_semaphore_create(0);
        [NSWorkspace.sharedWorkspace openApplicationAtURL:NSBundle.mainBundle.bundleURL configuration:again completionHandler:^(NSRunningApplication *app, NSError *error) { dispatch_semaphore_signal(opened); }];
        dispatch_semaphore_wait(opened, DISPATCH_TIME_FOREVER);
        _exit(0);
      }
      if ([step isEqual:@"app"]) {
        // Like the real one: known to macOS as an application, and with an event loop. Never in front.
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
        NSString *how = @(arguments[i + 1]);
        // For the launcher, which has to know this process before it ends.
        if ([how isEqual:@"again"]) {
          dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 300 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{ main(2, (char *[]){arguments[0], "restart"}); });
        }
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 300 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
          if ([how hasPrefix:@"signal"]) kill(getpid(), [how substringFromIndex:6].intValue);
          if (![how isEqual:@"stay"] && ![how isEqual:@"again"]) _exit(how.intValue);
        });
        [NSApp run];
      }
    }
    fflush(stdout);
  }
  _exit(7);
}

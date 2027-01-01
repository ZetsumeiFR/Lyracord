// Stands in for the regular client: a program with another signature that owns a record under the regular name.
#import <Foundation/Foundation.h>
#import <Security/Security.h>
#define KEY(name) ((__bridge id)name)

int main(int count, char **arguments) {
  @autoreleasepool {
    SecKeychainSetUserInteractionAllowed(false);
    SecKeychainRef keychain = NULL;
    if (count != 3 || SecKeychainOpen(arguments[1], &keychain)) return 1;
    NSDictionary *base = @{KEY(kSecClass): KEY(kSecClassGenericPassword), KEY(kSecAttrService): @"com.discord.libdiscord.storage.integrated", KEY(kSecAttrAccount): @"account/token"};
    NSMutableDictionary *request = [base mutableCopy];
    if (!strcmp(arguments[2], "add")) {
      request[KEY(kSecUseKeychain)] = (__bridge id)keychain;
      request[KEY(kSecValueData)] = [@"the regular one" dataUsingEncoding:NSUTF8StringEncoding];
      return SecItemAdd((__bridge CFDictionaryRef)request, NULL) ? 1 : 0;
    }
    request[KEY(kSecMatchSearchList)] = @[(__bridge id)keychain];
    request[KEY(kSecReturnAttributes)] = @YES;
    request[KEY(kSecReturnData)] = @YES;
    request[KEY(kSecReturnPersistentRef)] = @YES;
    CFTypeRef found = NULL;
    if (SecItemCopyMatching((__bridge CFDictionaryRef)request, &found)) return 1;
    // Everything that macOS knows about it, with both dates.
    printf("%s\n", [CFBridgingRelease(found) description].UTF8String);
  }
  return 0;
}

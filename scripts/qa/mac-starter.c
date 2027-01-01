// TEST SCRIPTS ONLY, never for the product: this uses a macOS function that is not public,
// responsibility_spawnattrs_setdisclaim. See docs/qa-mac.md, "The starter".
//
// Becomes the given program and makes it responsible for itself. Without this, macOS counts the program
// as part of whatever started this shell, asks for permissions in that name and applies its permissions.
#include <spawn.h>
#include <stdio.h>
#include <string.h>

extern char **environ;
int responsibility_spawnattrs_setdisclaim(posix_spawnattr_t *attributes, int disclaim);

int main(int argc, char *argv[]) {
  if (argc < 2) return 2;
  posix_spawnattr_t attributes;
  int error = posix_spawnattr_init(&attributes);
  // SETEXEC replaces this process, so the caller keeps the process id it waits for.
  if (!error) error = posix_spawnattr_setflags(&attributes, POSIX_SPAWN_SETEXEC);
  if (!error) error = responsibility_spawnattrs_setdisclaim(&attributes, 1);
  if (!error) error = posix_spawn(NULL, argv[1], NULL, &attributes, argv + 1, environ);
  fprintf(stderr, "mac-starter: %s\n", strerror(error));
  return 1;
}

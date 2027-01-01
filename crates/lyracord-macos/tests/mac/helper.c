// A helper of the stand-in client, and outside its bundle a program of somebody else. Prints what it learns about
// folders, by name: the rest of an environment is nobody's business.
#include <stdio.h>
#include <stdlib.h>

int main(void) {
  const char *names[] = {"HOME", "LIBDISCORD_DATA_DIR", "DISCORD_LAUNCHER_PATH", "KEPT"};
  for (int i = 0; i < 4; i++) {
    const char *value = getenv(names[i]);
    printf("%s=%s\n", names[i], value ? value : "(none)");
  }
  return 0;
}

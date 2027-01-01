// A helper of the stand-in client, and outside its bundle a program of somebody else. Prints what it learns about
// folders, by name: the rest of an environment is nobody's business.
#include <stdio.h>
#include <stdlib.h>

#include <unistd.h>

int main(int count, char **arguments) {
  (void)arguments;
  // As the client's crash handler does: runs beside the client and ends after it.
  if (count > 1) {
    while (getppid() != 1) usleep(50000);
    return 0;
  }
  const char *names[] = {"HOME", "LIBDISCORD_DATA_DIR", "DISCORD_LAUNCHER_PATH", "KEPT"};
  for (int i = 0; i < 4; i++) {
    const char *value = getenv(names[i]);
    printf("%s=%s\n", names[i], value ? value : "(none)");
  }
  return 0;
}

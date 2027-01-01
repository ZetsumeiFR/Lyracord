// A program that tries things: a helper of the stand-in client, a web helper of it, or a program of somebody else.
#include "probe.h"

int main(int count, char *arguments[]) {
  @autoreleasepool {
    setvbuf(stdout, NULL, _IOLBF, 0);
    // A web helper sets up a sandbox of its own before anything else. It gets the profile through a pipe.
    const char *flag = count > 1 ? arguments[count - 1] : "";
    if (!strncmp(flag, "--seatbelt-client=", 18)) {
      printf("web helper sandboxed %d\n", is_sandboxed());
      if (getenv("LYRACORD_TASK") || getenv("LYRACORD_HELPER")) printf("variables are left\n");
      static char profile[1 << 16];
      size_t length = 0;
      ssize_t more;
      int from = atoi(flag + 18);
      while ((more = read(from, profile + length, sizeof profile - 1 - length)) > 0) length += more;
      char *error = NULL;
      printf("own sandbox %d\n", sandbox_init(profile, 0, &error));
      count--;
    }
    // Opened by somebody in a sandbox, for whom macOS leaves the arguments out.
    if (count == 1) probe((char *[]){"mark", (char *)[NSBundle.mainBundle.bundlePath stringByAppendingString:@".opened"].fileSystemRepresentation});
    for (int i = 1; i < count;) i += MAX(probe(arguments + i), 1);
  }
  return 0;
}

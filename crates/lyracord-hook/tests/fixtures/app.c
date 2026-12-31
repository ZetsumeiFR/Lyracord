// A small program whose compiled function the injected test library hooks before main runs.
#include <stdio.h>
#include <stdlib.h>

__attribute__((noinline)) long long lyracord_app_compute(long long x) {
    return x * 3 + 1;
}

int main(int argc, char **argv) {
    long long x = argc > 1 ? atoll(argv[1]) : 0;
    printf("%lld\n", lyracord_app_compute(x));
    return 0;
}

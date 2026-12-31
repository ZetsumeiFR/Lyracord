// Compiled functions for the calling-convention tests, loaded as a shared library.
#include <stdint.h>

struct lhc_big {
    int64_t v[8];
};

// Returned through memory the caller provides.
struct lhc_big lhc_big(int64_t x) {
    struct lhc_big result;
    for (int i = 0; i < 8; i++) {
        result.v[i] = x * (i + 1);
    }
    return result;
}

// i and j exceed the eight vector argument registers and are passed on the stack.
double lhc_many(double a, double b, double c, double d, double e, double f, double g, double h,
                double i, double j, int64_t k) {
    return a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f + 7 * g + 8 * h + 9 * i + 10 * j + (double)k;
}

typedef float lhc_v4 __attribute__((vector_size(16)));

// Vector arguments and result in vector registers.
lhc_v4 lhc_vector(lhc_v4 a, lhc_v4 b) {
    return a * b + a;
}

// Aligned vector stores to the stack fault when the stack is misaligned.
__attribute__((noinline)) int64_t lhc_aligned(int64_t x) {
    volatile lhc_v4 slots[2];
    slots[0] = (lhc_v4){(float)x, 1, 2, 3};
    slots[1] = slots[0] * 2;
    return (int64_t)slots[1][0];
}

// Not a leaf: with branch protection its entry has a landing pad and signs the return address.
int64_t lhc_caller(int64_t x) {
    return lhc_aligned(x) + 1;
}

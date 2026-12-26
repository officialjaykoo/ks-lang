// Watches the values of a generated program (`value_programs.py`). Each value of its type `D` has a
// number from `fz_new`. A use or a drop of one that was dropped, or that has other bytes than it was
// made with, stops the program at once. `fz_end` prints how many were made, how many are left, and a
// hash of the order in which they were dropped.
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#define VALUES (4 << 20)

static int64_t is_of[VALUES];
static unsigned char state[VALUES]; // 1: made, 2: dropped
static int64_t next = 1, dropped;
static uint64_t order = 14695981039346656037ull;

static void fail(const char *what, int64_t id, int64_t n) {
    fflush(stdout);
    fprintf(stderr, "value oracle: %s (number %lld, value %lld)\n", what, (long long)id, (long long)n);
    fflush(stderr);
    _Exit(78);
}

static void check(const char *what, const char *twice, int64_t id, int64_t n) {
    if (id <= 0 || id >= next || is_of[id] != n) fail(what, id, n);
    if (state[id] != 1) fail(twice, id, n);
}

int64_t fz_new(int64_t n) {
    if (next == VALUES) fail("too many values", next, n);
    is_of[next] = n;
    state[next] = 1;
    return next++;
}

void fz_use(int64_t id, int64_t n) { check("use of what is no value", "use after the drop", id, n); }

void fz_drop(int64_t id, int64_t n) {
    check("drop of what is no value", "second drop", id, n);
    state[id] = 2;
    dropped++;
    order = (order ^ (uint64_t)id) * 1099511628211ull;
}

void fz_out(int64_t x) { printf("%lld\n", (long long)x); }

void fz_end(int64_t blocks) {
    printf("made %lld left %lld blocks %lld\norder %llx\n", (long long)(next - 1), (long long)(next - 1 - dropped), (long long)blocks,
           (unsigned long long)order);
    fflush(stdout);
}

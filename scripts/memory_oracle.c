// A malloc for tests: a use of memory after it is freed stops the program at once.
//
// Linked before the C library (`pado build -L DIR -l ksmem`), it replaces malloc, calloc, realloc
// and free. Each block has pages of its own and ends where they end, with an unmapped page behind
// it. `free` unmaps the pages and nothing gets their addresses again, so every later read or write
// of the block faults, and so does one behind its end (after the padding to 16 bytes). A new block
// is full of 0xCD. `realloc` always moves the block.
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <windows.h>

#define PAGE 4096ull
#define PAGES (16ull << 20)
#define FREED UINT32_MAX

static char *base;
static uint32_t *sizes; // by first page: the size + 1, or FREED
static volatile LONG64 next_page;
static INIT_ONCE once = INIT_ONCE_STATIC_INIT;

static void fail(const char *what, const void *at) {
    char text[160];
    DWORD n = (DWORD)snprintf(text, sizeof text, "memory oracle: %s at %p\n", what, at), out;
    WriteFile(GetStdHandle(STD_ERROR_HANDLE), text, n, &out, NULL);
    TerminateProcess(GetCurrentProcess(), 77);
}

static LONG CALLBACK on_fault(EXCEPTION_POINTERS *e) {
    const EXCEPTION_RECORD *r = e->ExceptionRecord;
    if (r->ExceptionCode == EXCEPTION_ACCESS_VIOLATION) {
        char *at = (char *)r->ExceptionInformation[1];
        int ours = at >= base && at < base + PAGES * PAGE;
        const char *write = ours ? "write to memory that is freed or behind a block" : "write to a bad address";
        const char *read = ours ? "read of memory that is freed or behind a block" : "read of a bad address";
        fail(r->ExceptionInformation[0] ? write : read, at);
    }
    return EXCEPTION_CONTINUE_SEARCH;
}

static BOOL CALLBACK start(INIT_ONCE *o, void *p, void **c) {
    base = VirtualAlloc(NULL, PAGES * PAGE, MEM_RESERVE, PAGE_NOACCESS);
    sizes = VirtualAlloc(NULL, PAGES * sizeof *sizes, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    if (!base || !sizes) fail("no address space", NULL);
    AddVectoredExceptionHandler(1, on_fault);
    return TRUE;
}

static uint64_t pages_of(size_t size) { return (size + 15) / 16 * 16 / PAGE + ((size + 15) / 16 * 16 % PAGE != 0); }

void *malloc(size_t size) {
    InitOnceExecuteOnce(&once, start, NULL, NULL);
    size_t n = size ? size : 1;
    if (n >= PAGES * PAGE / 4) return NULL;
    uint64_t count = pages_of(n), first = (uint64_t)InterlockedExchangeAdd64(&next_page, (LONG64)count + 1);
    if (first + count >= PAGES) fail("out of address space", NULL);
    char *pages = VirtualAlloc(base + first * PAGE, count * PAGE, MEM_COMMIT, PAGE_READWRITE);
    if (!pages) return NULL;
    sizes[first] = (uint32_t)n + 1;
    memset(pages, 0xCD, count * PAGE);
    return pages + count * PAGE - (n + 15) / 16 * 16;
}

static uint64_t first_page(void *p) {
    if ((char *)p < base || (char *)p >= base + PAGES * PAGE) fail("free of a pointer that malloc did not return", p);
    uint64_t first = (uint64_t)((char *)p - base) / PAGE;
    uint32_t size = sizes[first];
    if (size == FREED) fail("second free", p);
    if (!size || base + (first + pages_of(size - 1)) * PAGE - (size - 1ull + 15) / 16 * 16 != p)
        fail("free of a pointer into a block", p);
    return first;
}

void free(void *p) {
    if (!p) return;
    uint64_t first = first_page(p);
    uint64_t count = pages_of(sizes[first] - 1);
    sizes[first] = FREED;
    VirtualFree(base + first * PAGE, count * PAGE, MEM_DECOMMIT);
}

void *calloc(size_t n, size_t size) {
    if (size && n > SIZE_MAX / size) return NULL;
    void *p = malloc(n * size);
    return p ? memset(p, 0, n * size) : NULL;
}

void *realloc(void *p, size_t size) {
    if (!p) return malloc(size);
    size_t old = sizes[first_page(p)] - 1;
    void *q = malloc(size);
    if (!q) return NULL;
    memcpy(q, p, old < size ? old : size);
    free(p);
    return q;
}

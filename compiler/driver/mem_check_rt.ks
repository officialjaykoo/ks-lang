// Windows memory checker runtime for `ksc run|test|build --check-memory`.
// MSYS2 MINGW64 (`x86_64-w64-windows-gnu`) does not ship LLVM's ASan runtime
// (`libclang_rt.asan_dynamic.dll.a` / `libclang_rt.asan_dynamic_runtime_thunk.a`),
// so on Windows `--check-memory` uses a guard-page + quarantine checked allocator
// covering both KS allocations and `[c]` C allocations:
//   - right-aligned allocations before a `PAGE_NOACCESS` guard page (immediate fault on OOB write/read)
//   - leading/trailing redzone canaries checked on `free` (catches 1-byte OOB on non-16B-aligned sizes)
//   - metadata table detecting double free and invalid free with full call path
//   - `PAGE_NOACCESS` quarantine on `free` (immediate fault on use-after-free read/write)

use base.sha256
use code.target.SystemKind
use driver.c_build
use driver.system.System

comptime let MEM_CHECK_C: Str = "
#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <malloc.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern void __ks_print_trace(void);

static int ks_is_crt_block(void *ptr) {
    HANDLE h = (HANDLE)_get_heap_handle();
    return h != NULL && HeapValidate(h, 0, ptr) != 0;
}

#define KS_PAGE_SIZE 4096ULL
#define KS_STATE_EMPTY 0
#define KS_STATE_LIVE  1
#define KS_STATE_FREED 2
#define KS_REDZONE_PRE 0xAB
#define KS_REDZONE_POST 0xCD

typedef struct {
    uintptr_t user_ptr;
    void *base;
    size_t total_bytes;
    size_t req_size;
    size_t post_bytes;
    uint32_t state;
} KsAllocRec;

static SRWLOCK ks_mem_lock = SRWLOCK_INIT;
static KsAllocRec *ks_table = NULL;
static size_t ks_table_cap = 0;
static size_t ks_table_used = 0;

static void ks_mem_fail(const char *kind, const void *ptr, size_t size) {
    fflush(stdout);
    if (size > 0) {
        fprintf(stderr, \"memory error: %s at %p (size %zu)\\n\", kind, ptr, size);
    } else {
        fprintf(stderr, \"memory error: %s at %p\\n\", kind, ptr);
    }
    fflush(stderr);
    __ks_print_trace();
    TerminateProcess(GetCurrentProcess(), 0xC0000374UL);
}

static size_t ks_hash_ptr(uintptr_t p) {
    uint64_t x = (uint64_t)p;
    x ^= x >> 33;
    x *= 0xff51afd7ed558ccdULL;
    x ^= x >> 33;
    return (size_t)x;
}

static void ks_table_grow(void) {
    size_t new_cap = ks_table_cap ? ks_table_cap * 2 : 4096;
    KsAllocRec *nt = (KsAllocRec *)HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, new_cap * sizeof(KsAllocRec));
    if (!nt) return;
    if (ks_table) {
        for (size_t i = 0; i < ks_table_cap; ++i) {
            if (ks_table[i].state != KS_STATE_EMPTY) {
                size_t idx = ks_hash_ptr(ks_table[i].user_ptr) & (new_cap - 1);
                while (nt[idx].state != KS_STATE_EMPTY) idx = (idx + 1) & (new_cap - 1);
                nt[idx] = ks_table[i];
            }
        }
        HeapFree(GetProcessHeap(), 0, ks_table);
    }
    ks_table = nt;
    ks_table_cap = new_cap;
}

static void ks_table_insert(KsAllocRec rec) {
    if (ks_table_used * 2 >= ks_table_cap) ks_table_grow();
    if (!ks_table) return;
    size_t idx = ks_hash_ptr(rec.user_ptr) & (ks_table_cap - 1);
    while (ks_table[idx].state != KS_STATE_EMPTY) {
        if (ks_table[idx].user_ptr == rec.user_ptr) {
            ks_table[idx] = rec;
            return;
        }
        idx = (idx + 1) & (ks_table_cap - 1);
    }
    ks_table[idx] = rec;
    ks_table_used++;
}

static KsAllocRec *ks_table_find(uintptr_t ptr) {
    if (!ks_table || ks_table_cap == 0) return NULL;
    size_t idx = ks_hash_ptr(ptr) & (ks_table_cap - 1);
    for (size_t step = 0; step < ks_table_cap; ++step) {
        if (ks_table[idx].state == KS_STATE_EMPTY) return NULL;
        if (ks_table[idx].user_ptr == ptr) return &ks_table[idx];
        idx = (idx + 1) & (ks_table_cap - 1);
    }
    return NULL;
}

void *__ks_chk_malloc(size_t size) {
    size_t req = size == 0 ? 1 : size;
    if (req > SIZE_MAX - 16 - KS_PAGE_SIZE * 2) return NULL;
    // Reserve 16-byte pre-redzone + payload rounded up to pages + 1 trailing guard page.
    size_t need = req + 16;
    size_t data_pages = (need + KS_PAGE_SIZE - 1) / KS_PAGE_SIZE;
    size_t data_bytes = data_pages * KS_PAGE_SIZE;
    size_t total_bytes = data_bytes + KS_PAGE_SIZE;
    uint8_t *base = (uint8_t *)VirtualAlloc(NULL, total_bytes, MEM_RESERVE, PAGE_NOACCESS);
    if (!base) return NULL;
    if (!VirtualAlloc(base, data_bytes, MEM_COMMIT, PAGE_READWRITE)) {
        VirtualFree(base, 0, MEM_RELEASE);
        return NULL;
    }

    // Right-align user pointer to the end of `data_bytes`, keeping 16-byte alignment.
    size_t aligned_req = (req + 15) & ~(size_t)15;
    uint8_t *user = base + data_bytes - aligned_req;
    size_t post_bytes = aligned_req - req;

    // Fill leading 16-byte redzone and trailing slack redzone with canary bytes.
    if (user >= base + 16) memset(user - 16, KS_REDZONE_PRE, 16);
    if (post_bytes > 0) memset(user + req, KS_REDZONE_POST, post_bytes);

    KsAllocRec rec;
    rec.user_ptr = (uintptr_t)user;
    rec.base = base;
    rec.total_bytes = total_bytes;
    rec.req_size = req;
    rec.post_bytes = post_bytes;
    rec.state = KS_STATE_LIVE;

    AcquireSRWLockExclusive(&ks_mem_lock);
    ks_table_insert(rec);
    ReleaseSRWLockExclusive(&ks_mem_lock);
    return user;
}

void *__ks_chk_calloc(size_t count, size_t size) {
    if (count != 0 && size > SIZE_MAX / count) return NULL;
    size_t total = count * size;
    void *p = __ks_chk_malloc(total);
    if (p && total > 0) memset(p, 0, total);
    return p;
}

void __ks_chk_free(void *ptr) {
    if (!ptr) return;
    AcquireSRWLockExclusive(&ks_mem_lock);
    KsAllocRec *rec = ks_table_find((uintptr_t)ptr);
    if (!rec) {
        ReleaseSRWLockExclusive(&ks_mem_lock);
        if (ks_is_crt_block(ptr)) {
            free(ptr);
            return;
        }
        ks_mem_fail(\"invalid free\", ptr, 0);
        return;
    }
    if (rec->state == KS_STATE_FREED) {
        size_t sz = rec->req_size;
        ReleaseSRWLockExclusive(&ks_mem_lock);
        ks_mem_fail(\"double free\", ptr, sz);
        return;
    }
    uint8_t *user = (uint8_t *)ptr;
    uint8_t *base = (uint8_t *)rec->base;
    size_t req = rec->req_size;
    size_t post_bytes = rec->post_bytes;
    size_t total_bytes = rec->total_bytes;

    // Check trailing redzone (catches 1-byte OOB write on non-16B-aligned sizes).
    for (size_t i = 0; i < post_bytes; ++i) {
        if (user[req + i] != KS_REDZONE_POST) {
            ReleaseSRWLockExclusive(&ks_mem_lock);
            ks_mem_fail(\"heap buffer overflow (write past end)\", ptr, req);
            return;
        }
    }
    // Check leading 16-byte redzone.
    if (user >= base + 16) {
        for (size_t i = 0; i < 16; ++i) {
            if (user[-16 + (ptrdiff_t)i] != KS_REDZONE_PRE) {
                ReleaseSRWLockExclusive(&ks_mem_lock);
                ks_mem_fail(\"heap buffer underflow (write before start)\", ptr, req);
                return;
            }
        }
    }

    rec->state = KS_STATE_FREED;
    ReleaseSRWLockExclusive(&ks_mem_lock);

    // Decommit pages while keeping the range reserved so use-after-free still faults without holding commit charge.
    VirtualFree(base, total_bytes, MEM_DECOMMIT);
}

void *__ks_chk_realloc(void *ptr, size_t new_size) {
    if (!ptr) return __ks_chk_malloc(new_size);
    if (new_size == 0) {
        __ks_chk_free(ptr);
        return NULL;
    }
    AcquireSRWLockExclusive(&ks_mem_lock);
    KsAllocRec *rec = ks_table_find((uintptr_t)ptr);
    if (!rec) {
        ReleaseSRWLockExclusive(&ks_mem_lock);
        if (ks_is_crt_block(ptr)) {
            return realloc(ptr, new_size);
        }
        ks_mem_fail(\"invalid realloc\", ptr, 0);
        return NULL;
    }
    if (rec->state == KS_STATE_FREED) {
        size_t sz = rec->req_size;
        ReleaseSRWLockExclusive(&ks_mem_lock);
        ks_mem_fail(\"use after free in realloc\", ptr, sz);
        return NULL;
    }
    size_t old_size = rec->req_size;
    ReleaseSRWLockExclusive(&ks_mem_lock);

    void *fresh = __ks_chk_malloc(new_size);
    if (!fresh) return NULL;
    size_t copy_n = old_size < new_size ? old_size : new_size;
    memcpy(fresh, ptr, copy_n);
    __ks_chk_free(ptr);
    return fresh;
}
#endif
"

pub fn object[S: System + Sync](os: S, io: BlockingIo, sys: SystemKind) -> Result[String, String] {
    let key = sha256.hex(f"mem_check_rt_v1 {sys.platform().triple} {MEM_CHECK_C}".to_string().as_bytes())
    let base = os.inside(os.temporary_folder().as_str(), "ksc_rt_cache")
    os.make_folder(base.as_str())
    let obj = os.inside(base.as_str(), f"memchk_{key[checked ..16]}.o".to_string().as_str())
    if io.read_file_bytes(obj.as_str()).is_ok() {
        return Ok(obj)
    }
    let src = os.inside(base.as_str(), f"memchk_{key[checked ..16]}.c".to_string().as_str())
    if io.write_file(src.as_str(), MEM_CHECK_C).is_err() {
        return Err(f"cannot write `{src}`".to_string())
    }
    let tmp_obj = f"{obj}.{os.process()}.tmp".to_string()
    var args = List[String].new()
    args.push("cc".to_string())
    for a in c_build.system_include_args(os).into_iter() { args.push(move a) }
    args.push("-O2".to_string())
    args.push("-c".to_string())
    args.push(f"--target={sys.platform().triple}".to_string())
    args.push(src.clone())
    args.push("-o".to_string())
    args.push(tmp_obj.clone())
    let code = os.run(os.own_path().as_str(), args).unwrap_or(1)
    os.remove(src.as_str())
    if code != 0 {
        os.remove(tmp_obj.as_str())
        return Err("failed to compile Windows memory-check runtime".to_string())
    }
    if !os.rename(tmp_obj.as_str(), obj.as_str()) {
        os.remove(tmp_obj.as_str())
    }
    Ok(obj)
}

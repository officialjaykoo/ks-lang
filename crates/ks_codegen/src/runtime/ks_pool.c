/*
 * KS-Lang Shared Work-Stealing Thread Pool Runtime (Stage 2, Milestone 7)
 *
 * Implements a lazily-started Chase-Lev work-stealing pool backing `par for`,
 * parallel reductions, and `task_group`. Portable across Windows x64 (Win32
 * SRWLOCK + CONDITION_VARIABLE + CreateThread) and Linux x64 (POSIX pthreads).
 */

#include <stdatomic.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#else
#include <pthread.h>
#include <sched.h>
#include <unistd.h>
#endif

#define KS_MAX_WORKERS 128
#define KS_DEQUE_CAP 4096
#define KS_DEQUE_MASK (KS_DEQUE_CAP - 1)

typedef struct {
    void (*fn)(void *);
    void *arg;
} KsTask;

typedef struct {
    _Alignas(64) atomic_int_fast64_t top;
    _Alignas(64) atomic_int_fast64_t bottom;
    KsTask slots[KS_DEQUE_CAP];
} KsDeque;

static int ks_deque_push(KsDeque *d, KsTask t) {
    int64_t b = atomic_load_explicit(&d->bottom, memory_order_relaxed);
    int64_t top = atomic_load_explicit(&d->top, memory_order_acquire);
    if (b - top >= KS_DEQUE_CAP - 1) {
        return 0; /* full */
    }
    d->slots[b & KS_DEQUE_MASK] = t;
    atomic_thread_fence(memory_order_release);
    atomic_store_explicit(&d->bottom, b + 1, memory_order_relaxed);
    return 1;
}

static int ks_deque_pop(KsDeque *d, KsTask *out) {
    int64_t b = atomic_load_explicit(&d->bottom, memory_order_relaxed) - 1;
    atomic_store_explicit(&d->bottom, b, memory_order_relaxed);
    atomic_thread_fence(memory_order_seq_cst);
    int64_t top = atomic_load_explicit(&d->top, memory_order_relaxed);
    if (top <= b) {
        *out = d->slots[b & KS_DEQUE_MASK];
        if (top == b) {
            int64_t expected = top;
            if (!atomic_compare_exchange_strong_explicit(
                    &d->top, &expected, top + 1,
                    memory_order_seq_cst, memory_order_relaxed)) {
                atomic_store_explicit(&d->bottom, b + 1, memory_order_relaxed);
                return 0;
            }
            atomic_store_explicit(&d->bottom, b + 1, memory_order_relaxed);
        }
        return 1;
    } else {
        atomic_store_explicit(&d->bottom, b + 1, memory_order_relaxed);
        return 0;
    }
}

static int ks_deque_steal(KsDeque *d, KsTask *out) {
    int64_t top = atomic_load_explicit(&d->top, memory_order_acquire);
    atomic_thread_fence(memory_order_seq_cst);
    int64_t b = atomic_load_explicit(&d->bottom, memory_order_acquire);
    if (top < b) {
        *out = d->slots[top & KS_DEQUE_MASK];
        int64_t expected = top;
        if (!atomic_compare_exchange_strong_explicit(
                &d->top, &expected, top + 1,
                memory_order_seq_cst, memory_order_relaxed)) {
            return 0;
        }
        return 1;
    }
    return 0;
}

typedef struct {
    KsDeque deques[KS_MAX_WORKERS];
    uint64_t num_workers; /* total participants including main thread = worker 0 */
    atomic_int started;
    atomic_int_fast64_t queued_tasks;
    atomic_uint_fast64_t configured_threads;
#ifdef _WIN32
    SRWLOCK init_lock;
    SRWLOCK wake_lock;
    CONDITION_VARIABLE wake_cv;
#else
    pthread_mutex_t init_lock;
    pthread_mutex_t wake_lock;
    pthread_cond_t wake_cv;
#endif
} KsPool;

static KsPool g_pool
#ifndef _WIN32
    = {
        .init_lock = PTHREAD_MUTEX_INITIALIZER,
        .wake_lock = PTHREAD_MUTEX_INITIALIZER,
        .wake_cv = PTHREAD_COND_INITIALIZER,
    }
#endif
;

static _Thread_local int64_t t_worker_id = 0;
static _Thread_local uint64_t t_rng = 0x9e3779b97f4a7c15ULL;

static uint64_t ks_hw_threads(void) {
#ifdef _WIN32
    SYSTEM_INFO si;
    GetSystemInfo(&si);
    uint64_t n = (uint64_t)si.dwNumberOfProcessors;
#else
    long r = sysconf(_SC_NPROCESSORS_ONLN);
    uint64_t n = r > 0 ? (uint64_t)r : 1;
#endif
    if (n < 1) n = 1;
    if (n > KS_MAX_WORKERS) n = KS_MAX_WORKERS;
    return n;
}

static uint64_t ks_effective_threads(void) {
    uint64_t cfg = atomic_load_explicit(&g_pool.configured_threads, memory_order_acquire);
    if (cfg > 0) {
        return cfg > KS_MAX_WORKERS ? KS_MAX_WORKERS : cfg;
    }
    const char *env = getenv("KS_THREADS");
    if (env && env[0] != '\0') {
        long v = strtol(env, NULL, 10);
        if (v > 0) {
            uint64_t n = (uint64_t)v;
            return n > KS_MAX_WORKERS ? KS_MAX_WORKERS : n;
        }
    }
    return ks_hw_threads();
}

void __ks_pool_set_threads(uint64_t n) {
    if (n > KS_MAX_WORKERS) n = KS_MAX_WORKERS;
    atomic_store_explicit(&g_pool.configured_threads, n, memory_order_release);
}

uint64_t __ks_pool_num_threads(void) {
    return ks_effective_threads();
}

static void ks_pool_wake_one(void) {
#ifdef _WIN32
    AcquireSRWLockExclusive(&g_pool.wake_lock);
    WakeConditionVariable(&g_pool.wake_cv);
    ReleaseSRWLockExclusive(&g_pool.wake_lock);
#else
    pthread_mutex_lock(&g_pool.wake_lock);
    pthread_cond_signal(&g_pool.wake_cv);
    pthread_mutex_unlock(&g_pool.wake_lock);
#endif
}

static void ks_pool_wake_all(void) {
#ifdef _WIN32
    AcquireSRWLockExclusive(&g_pool.wake_lock);
    WakeAllConditionVariable(&g_pool.wake_cv);
    ReleaseSRWLockExclusive(&g_pool.wake_lock);
#else
    pthread_mutex_lock(&g_pool.wake_lock);
    pthread_cond_broadcast(&g_pool.wake_cv);
    pthread_mutex_unlock(&g_pool.wake_lock);
#endif
}

static int ks_pool_try_pop_or_steal(int64_t self_id, KsTask *out) {
    if (self_id >= 0 && (uint64_t)self_id < g_pool.num_workers) {
        if (ks_deque_pop(&g_pool.deques[self_id], out)) {
            atomic_fetch_sub_explicit(&g_pool.queued_tasks, 1, memory_order_relaxed);
            return 1;
        }
    }
    uint64_t nw = g_pool.num_workers;
    if (nw <= 1) return 0;
    t_rng ^= t_rng << 13;
    t_rng ^= t_rng >> 7;
    t_rng ^= t_rng << 17;
    uint64_t start = t_rng % nw;
    for (uint64_t i = 0; i < nw; i++) {
        uint64_t victim = (start + i) % nw;
        if ((int64_t)victim == self_id) continue;
        if (ks_deque_steal(&g_pool.deques[victim], out)) {
            atomic_fetch_sub_explicit(&g_pool.queued_tasks, 1, memory_order_relaxed);
            return 1;
        }
    }
    return 0;
}

static void ks_pool_submit(KsTask t) {
    int64_t wid = t_worker_id;
    if (wid < 0 || (uint64_t)wid >= g_pool.num_workers) wid = 0;
    if (ks_deque_push(&g_pool.deques[wid], t)) {
        atomic_fetch_add_explicit(&g_pool.queued_tasks, 1, memory_order_release);
        ks_pool_wake_one();
    } else {
        /* Deque full: execute inline so we never drop work or deadlock. */
        t.fn(t.arg);
    }
}

static void ks_worker_loop(int64_t id) {
    t_worker_id = id;
    t_rng = 0x9e3779b97f4a7c15ULL ^ ((uint64_t)id * 0xbf58476d1ce4e5b9ULL);
    for (;;) {
        KsTask task;
        int spun = 0;
        while (!ks_pool_try_pop_or_steal(id, &task)) {
            if (spun < 64) {
                spun++;
#ifdef _WIN32
                SwitchToThread();
#else
                sched_yield();
#endif
                continue;
            }
#ifdef _WIN32
            AcquireSRWLockExclusive(&g_pool.wake_lock);
            while (atomic_load_explicit(&g_pool.queued_tasks, memory_order_acquire) <= 0) {
                SleepConditionVariableSRW(&g_pool.wake_cv, &g_pool.wake_lock, INFINITE, 0);
            }
            ReleaseSRWLockExclusive(&g_pool.wake_lock);
#else
            pthread_mutex_lock(&g_pool.wake_lock);
            while (atomic_load_explicit(&g_pool.queued_tasks, memory_order_acquire) <= 0) {
                pthread_cond_wait(&g_pool.wake_cv, &g_pool.wake_lock);
            }
            pthread_mutex_unlock(&g_pool.wake_lock);
#endif
            spun = 0;
        }
        task.fn(task.arg);
    }
}

#ifdef _WIN32
static DWORD WINAPI ks_win_worker(LPVOID arg) {
    ks_worker_loop((int64_t)(intptr_t)arg);
    return 0;
}
#else
static void *ks_posix_worker(void *arg) {
    ks_worker_loop((int64_t)(intptr_t)arg);
    return NULL;
}
#endif

static void ks_pool_ensure_started(void) {
    if (atomic_load_explicit(&g_pool.started, memory_order_acquire)) {
        return;
    }
#ifdef _WIN32
    AcquireSRWLockExclusive(&g_pool.init_lock);
#else
    pthread_mutex_lock(&g_pool.init_lock);
#endif
    if (!atomic_load_explicit(&g_pool.started, memory_order_relaxed)) {
        uint64_t nw = ks_effective_threads();
        if (nw < 1) nw = 1;
        g_pool.num_workers = nw;
        for (uint64_t i = 0; i < nw; i++) {
            atomic_store_explicit(&g_pool.deques[i].top, 0, memory_order_relaxed);
            atomic_store_explicit(&g_pool.deques[i].bottom, 0, memory_order_relaxed);
        }
        for (uint64_t i = 1; i < nw; i++) {
#ifdef _WIN32
            HANDLE h = CreateThread(NULL, 0, ks_win_worker, (LPVOID)(intptr_t)i, 0, NULL);
            if (h) CloseHandle(h);
#else
            pthread_t tid;
            if (pthread_create(&tid, NULL, ks_posix_worker, (void *)(intptr_t)i) == 0) {
                pthread_detach(tid);
            }
#endif
        }
        atomic_store_explicit(&g_pool.started, 1, memory_order_release);
    }
#ifdef _WIN32
    ReleaseSRWLockExclusive(&g_pool.init_lock);
#else
    pthread_mutex_unlock(&g_pool.init_lock);
#endif
}

static void ks_help_until_zero(atomic_int_fast64_t *pending) {
    int64_t self_id = t_worker_id;
    while (atomic_load_explicit(pending, memory_order_acquire) > 0) {
        KsTask task;
        if (ks_pool_try_pop_or_steal(self_id, &task)) {
            task.fn(task.arg);
        } else {
#ifdef _WIN32
            SwitchToThread();
#else
            sched_yield();
#endif
        }
    }
}

/* -------------------------------------------------------------------------
 * par for (range)
 * ------------------------------------------------------------------------- */

typedef struct {
    int64_t lo;
    int64_t hi;
    void (*chunk_fn)(int64_t, int64_t, void *);
    void *env;
    atomic_int_fast64_t *pending;
} KsParChunk;

static void ks_par_chunk_run(void *p) {
    KsParChunk *c = (KsParChunk *)p;
    c->chunk_fn(c->lo, c->hi, c->env);
    atomic_fetch_sub_explicit(c->pending, 1, memory_order_release);
}

void __ks_par_for(
    int64_t start,
    int64_t end,
    int64_t grain,
    void (*chunk_fn)(int64_t, int64_t, void *),
    void *env
) {
    if (end <= start) return;
    int64_t total = end - start;
    uint64_t nt = ks_effective_threads();
    if (nt <= 1 || total <= 1 || (grain > 0 && total <= grain)) {
        chunk_fn(start, end, env);
        return;
    }
    ks_pool_ensure_started();
    int64_t g = grain > 0 ? grain : (total / (int64_t)(nt * 4));
    if (g < 1) g = 1;
    int64_t num_chunks = (total + g - 1) / g;
    int64_t max_chunks = (int64_t)(nt * 8);
    if (num_chunks > max_chunks) {
        num_chunks = max_chunks;
        g = (total + num_chunks - 1) / num_chunks;
    }

    KsParChunk stack_chunks[256];
    KsParChunk *chunks = num_chunks <= 256
        ? stack_chunks
        : (KsParChunk *)malloc((size_t)num_chunks * sizeof(KsParChunk));
    atomic_int_fast64_t pending;
    atomic_init(&pending, num_chunks - 1);

    /* Submit chunks 1..num_chunks-1 to the pool; run chunk 0 on the calling thread. */
    for (int64_t k = 1; k < num_chunks; k++) {
        int64_t lo = start + k * g;
        int64_t hi = lo + g;
        if (hi > end) hi = end;
        chunks[k].lo = lo;
        chunks[k].hi = hi;
        chunks[k].chunk_fn = chunk_fn;
        chunks[k].env = env;
        chunks[k].pending = &pending;
        KsTask t = { ks_par_chunk_run, &chunks[k] };
        ks_pool_submit(t);
    }
    if (num_chunks > 2) {
        ks_pool_wake_all();
    }

    int64_t hi0 = start + g;
    if (hi0 > end) hi0 = end;
    chunk_fn(start, hi0, env);
    ks_help_until_zero(&pending);

    if (chunks != stack_chunks) free(chunks);
}

/* -------------------------------------------------------------------------
 * par for reduce
 * ------------------------------------------------------------------------- */

typedef struct {
    int64_t lo;
    int64_t hi;
    void (*chunk_fn)(int64_t, int64_t, void *, void *);
    void *env;
    void *acc_slot;
    atomic_int_fast64_t *pending;
} KsReduceChunk;

static void ks_reduce_chunk_run(void *p) {
    KsReduceChunk *c = (KsReduceChunk *)p;
    c->chunk_fn(c->lo, c->hi, c->env, c->acc_slot);
    atomic_fetch_sub_explicit(c->pending, 1, memory_order_release);
}

void __ks_par_reduce(
    int64_t start,
    int64_t end,
    int64_t grain,
    void (*chunk_fn)(int64_t, int64_t, void *, void *),
    void (*combine_fn)(void *, void *),
    void *env,
    void *out_acc,
    uint64_t acc_size
) {
    if (end <= start) return;
    int64_t total = end - start;
    uint64_t nt = ks_effective_threads();
    if (nt <= 1 || total <= 1 || (grain > 0 && total <= grain)) {
        chunk_fn(start, end, env, out_acc);
        return;
    }
    ks_pool_ensure_started();
    int64_t g = grain > 0 ? grain : (total / (int64_t)(nt * 4));
    if (g < 1) g = 1;
    int64_t num_chunks = (total + g - 1) / g;
    int64_t max_chunks = (int64_t)(nt * 8);
    if (num_chunks > max_chunks) {
        num_chunks = max_chunks;
        g = (total + num_chunks - 1) / num_chunks;
    }

    uint64_t stride = acc_size < 8 ? 8 : ((acc_size + 7) & ~7ULL);
    uint8_t *acc_buf = (uint8_t *)malloc((size_t)num_chunks * (size_t)stride);
    KsReduceChunk stack_chunks[256];
    KsReduceChunk *chunks = num_chunks <= 256
        ? stack_chunks
        : (KsReduceChunk *)malloc((size_t)num_chunks * sizeof(KsReduceChunk));
    atomic_int_fast64_t pending;
    atomic_init(&pending, num_chunks - 1);

    for (int64_t k = 1; k < num_chunks; k++) {
        int64_t lo = start + k * g;
        int64_t hi = lo + g;
        if (hi > end) hi = end;
        chunks[k].lo = lo;
        chunks[k].hi = hi;
        chunks[k].chunk_fn = chunk_fn;
        chunks[k].env = env;
        chunks[k].acc_slot = acc_buf + (size_t)k * (size_t)stride;
        chunks[k].pending = &pending;
        KsTask t = { ks_reduce_chunk_run, &chunks[k] };
        ks_pool_submit(t);
    }
    if (num_chunks > 2) {
        ks_pool_wake_all();
    }

    int64_t hi0 = start + g;
    if (hi0 > end) hi0 = end;
    chunk_fn(start, hi0, env, acc_buf);
    ks_help_until_zero(&pending);

    /* Deterministic left-to-right combine into out_acc. */
    for (int64_t k = 0; k < num_chunks; k++) {
        combine_fn(out_acc, acc_buf + (size_t)k * (size_t)stride);
    }

    free(acc_buf);
    if (chunks != stack_chunks) free(chunks);
}

/* -------------------------------------------------------------------------
 * task_group
 * ------------------------------------------------------------------------- */

typedef struct {
    atomic_int_fast64_t pending;
} KsTaskGroup;

typedef struct {
    void (*fn)(void *);
    void *arg;
    KsTaskGroup *tg;
} KsTgItem;

static void ks_tg_item_run(void *p) {
    KsTgItem *item = (KsTgItem *)p;
    void (*fn)(void *) = item->fn;
    void *arg = item->arg;
    KsTaskGroup *tg = item->tg;
    free(item);
    fn(arg);
    atomic_fetch_sub_explicit(&tg->pending, 1, memory_order_release);
}

uint64_t __ks_tg_create(void) {
    KsTaskGroup *tg = (KsTaskGroup *)malloc(sizeof(KsTaskGroup));
    atomic_init(&tg->pending, 0);
    return (uint64_t)(uintptr_t)tg;
}

void __ks_tg_spawn(uint64_t tg_addr, void (*fn)(void *), void *arg) {
    uint64_t nt = ks_effective_threads();
    if (nt <= 1) {
        fn(arg);
        return;
    }
    ks_pool_ensure_started();
    KsTaskGroup *tg = (KsTaskGroup *)(uintptr_t)tg_addr;
    KsTgItem *item = (KsTgItem *)malloc(sizeof(KsTgItem));
    item->fn = fn;
    item->arg = arg;
    item->tg = tg;
    atomic_fetch_add_explicit(&tg->pending, 1, memory_order_release);
    KsTask t = { ks_tg_item_run, item };
    ks_pool_submit(t);
}

void __ks_tg_wait(uint64_t tg_addr) {
    KsTaskGroup *tg = (KsTaskGroup *)(uintptr_t)tg_addr;
    if (!tg) return;
    ks_help_until_zero(&tg->pending);
    free(tg);
}

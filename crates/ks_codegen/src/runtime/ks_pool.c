/*
 * KS-Lang Shared Work-Stealing Thread Pool Runtime (Stage 2)
 *
 * Implements a lazily-started Chase-Lev work-stealing pool backing `par for`,
 * parallel reductions, and `task_group`, with Rayon/Tzannes-style adaptive
 * lazy binary splitting and fast spin-before-sleep wakeups.
 * Portable across Windows x64 (Win32 SRWLOCK + CONDITION_VARIABLE + CreateThread)
 * and Linux x64 (POSIX pthreads).
 */

#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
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

static inline void ks_cpu_relax(void) {
#if defined(__x86_64__) || defined(_M_X64) || defined(__i386__) || defined(_M_IX86)
    __asm__ __volatile__("pause" ::: "memory");
#elif defined(__aarch64__)
    __asm__ __volatile__("yield" ::: "memory");
#endif
}

static inline void ks_thread_yield(void) {
#ifdef _WIN32
    SwitchToThread();
#else
    sched_yield();
#endif
}

/*
 * One running `par for` or `task_group`. A thread that waits for one may only help with tasks
 * inside it: the code around the wait may hold a lock that any other task needs, and that task
 * would then block the thread that has to release it.
 *
 * A thief reads the scope of a task before it owns the task, so the memory stays valid for good
 * (`g_scopes`). What it read counts only if the steal succeeds; then the scope was alive.
 */
typedef struct KsScope {
    _Atomic(struct KsScope *) parent;
    atomic_int_fast64_t depth;
} KsScope;

typedef struct {
    void (*fn)(void *);
    void *arg;
    KsScope *scope;
} KsTask;

/* True if a task of `scope` lies in `within`. Everything does if that is NULL. */
static int ks_is_within(KsScope *scope, const KsScope *within) {
    if (!within || scope == within) return 1;
    int64_t steps = atomic_load_explicit(&scope->depth, memory_order_relaxed)
        - atomic_load_explicit(&within->depth, memory_order_relaxed);
    for (; steps > 0 && scope; steps--) {
        scope = atomic_load_explicit(&scope->parent, memory_order_relaxed);
    }
    return scope == within;
}

static void *ks_alloc(size_t size) {
    void *p = malloc(size);
    if (!p) {
        fputs("the runtime: stopped: out of memory\n", stderr);
        abort();
    }
    return p;
}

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

static int ks_deque_pop(KsDeque *d, const KsScope *within, KsTask *out) {
    int64_t b = atomic_load_explicit(&d->bottom, memory_order_relaxed) - 1;
    if (within) {
        /* Only this thread writes the slots, so a task at the bottom can be looked at first. */
        if (atomic_load_explicit(&d->top, memory_order_relaxed) > b
            || !ks_is_within(d->slots[b & KS_DEQUE_MASK].scope, within)) {
            return 0;
        }
    }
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

static int ks_deque_steal(KsDeque *d, const KsScope *within, KsTask *out) {
    int64_t top = atomic_load_explicit(&d->top, memory_order_acquire);
    atomic_thread_fence(memory_order_seq_cst);
    int64_t b = atomic_load_explicit(&d->bottom, memory_order_acquire);
    if (top < b) {
        *out = d->slots[top & KS_DEQUE_MASK];
        if (!ks_is_within(out->scope, within)) {
            return 0;
        }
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
    uint64_t num_workers; /* total participants including external owner = worker 0 */
    atomic_int started;
    atomic_int worker0_busy;
    _Alignas(64) atomic_int_fast64_t queued_tasks;
    _Alignas(64) atomic_int_fast64_t idle_workers;
    _Alignas(64) atomic_int_fast64_t sleeping_workers;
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

/* Loops and groups nested deeper than this on one worker run without the pool. */
#define KS_MAX_SCOPES 1024

/* The scopes each worker has opened, innermost last. */
static struct {
    _Alignas(64) int64_t open;
    KsScope scopes[KS_MAX_SCOPES];
} g_scopes[KS_MAX_WORKERS];

/* -1 in a thread that is no worker. It runs its loops and groups as worker 0, one thread at a time,
 * and touches no deque otherwise. */
static _Thread_local int64_t t_worker_id = -1;
/* The scope of the task that this thread runs. */
static _Thread_local KsScope *t_scope = NULL;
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

/* Fast-path wake: skip kernel CV/mutex entirely when no workers are sleeping. */
static inline void ks_pool_wake_one_if_sleeping(void) {
    atomic_thread_fence(memory_order_seq_cst);
    if (atomic_load_explicit(&g_pool.sleeping_workers, memory_order_relaxed) <= 0) {
        return;
    }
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

static void ks_run(const KsTask *task) {
    KsScope *outer = t_scope;
    t_scope = task->scope;
    task->fn(task->arg);
    t_scope = outer;
}

/* Takes a task that lies in `within`, or any if that is NULL. */
static int ks_pool_try_pop_or_steal(int64_t self_id, const KsScope *within, KsTask *out) {
    if (ks_deque_pop(&g_pool.deques[self_id], within, out)) {
        atomic_fetch_sub_explicit(&g_pool.queued_tasks, 1, memory_order_relaxed);
        return 1;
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
        if (ks_deque_steal(&g_pool.deques[victim], within, out)) {
            atomic_fetch_sub_explicit(&g_pool.queued_tasks, 1, memory_order_relaxed);
            return 1;
        }
    }
    return 0;
}

/* 0 if the deque of this worker is full. */
static int ks_pool_try_submit(KsTask t) {
    if (!ks_deque_push(&g_pool.deques[t_worker_id], t)) return 0;
    atomic_fetch_add_explicit(&g_pool.queued_tasks, 1, memory_order_release);
    ks_pool_wake_one_if_sleeping();
    return 1;
}

/* For a part of a loop, which the caller waits for anyway: runs it if the deque is full. */
static void ks_pool_submit(KsTask t) {
    if (!ks_pool_try_submit(t)) ks_run(&t);
}

static void ks_worker_loop(int64_t id) {
    t_worker_id = id;
    t_rng = 0x9e3779b97f4a7c15ULL ^ ((uint64_t)id * 0xbf58476d1ce4e5b9ULL);
    for (;;) {
        KsTask task;
        if (ks_pool_try_pop_or_steal(id, NULL, &task)) {
            ks_run(&task);
            continue;
        }

        /* Mark worker idle so active workers can adaptively split work for us. */
        atomic_fetch_add_explicit(&g_pool.idle_workers, 1, memory_order_relaxed);
        int found = 0;

        /* Phase 1: short PAUSE spin (absorbs short inter-barrier gaps with zero syscalls). */
        for (int spin = 0; spin < 128; spin++) {
            ks_cpu_relax();
            if (ks_pool_try_pop_or_steal(id, NULL, &task)) {
                found = 1;
                break;
            }
        }
        /* Phase 2: brief yield spin before sleeping on the OS condition variable. */
        if (!found) {
            for (int y = 0; y < 32; y++) {
                ks_thread_yield();
                if (ks_pool_try_pop_or_steal(id, NULL, &task)) {
                    found = 1;
                    break;
                }
            }
        }
        /* Phase 3: park on condition variable (Dekker-ordered against submit). */
        while (!found) {
            atomic_fetch_add_explicit(&g_pool.sleeping_workers, 1, memory_order_seq_cst);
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
            atomic_fetch_sub_explicit(&g_pool.sleeping_workers, 1, memory_order_relaxed);
            if (ks_pool_try_pop_or_steal(id, NULL, &task)) {
                found = 1;
            }
        }

        atomic_fetch_sub_explicit(&g_pool.idle_workers, 1, memory_order_relaxed);
        ks_run(&task);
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

/* Opens a scope in the current one, as worker 0 if the thread is no worker. NULL if another thread
 * is worker 0, or if too many are open; the caller then does the work itself. */
static KsScope *ks_scope_open(int *claimed_w0) {
    ks_pool_ensure_started();
    *claimed_w0 = 0;
    if (t_worker_id < 0) {
        if (atomic_exchange_explicit(&g_pool.worker0_busy, 1, memory_order_acquire) != 0) {
            return NULL;
        }
        t_worker_id = 0;
        *claimed_w0 = 1;
    }
    int64_t at = g_scopes[t_worker_id].open;
    if (at == KS_MAX_SCOPES) {
        return NULL; /* never the first one, so worker 0 was not claimed here */
    }
    g_scopes[t_worker_id].open = at + 1;
    KsScope *scope = &g_scopes[t_worker_id].scopes[at];
    int64_t depth = t_scope ? atomic_load_explicit(&t_scope->depth, memory_order_relaxed) + 1 : 0;
    atomic_store_explicit(&scope->parent, t_scope, memory_order_relaxed);
    atomic_store_explicit(&scope->depth, depth, memory_order_relaxed);
    return scope;
}

/* Closes the scope that this thread opened last. */
static void ks_scope_close(int claimed_w0) {
    g_scopes[t_worker_id].open--;
    if (claimed_w0) {
        t_worker_id = -1;
        atomic_store_explicit(&g_pool.worker0_busy, 0, memory_order_release);
    }
}

static void ks_help_until_done(atomic_int *done, const KsScope *within) {
    int64_t self_id = t_worker_id;
    int spin = 0;
    while (!atomic_load_explicit(done, memory_order_acquire)) {
        KsTask task;
        if (ks_pool_try_pop_or_steal(self_id, within, &task)) {
            ks_run(&task);
            spin = 0;
        } else if (spin < 64) {
            ks_cpu_relax();
            spin++;
        } else {
            ks_thread_yield();
        }
    }
}

/* -------------------------------------------------------------------------
 * par for (adaptive lazy binary splitting — Rayon / Tzannes et al.)
 * ------------------------------------------------------------------------- */

typedef struct {
    int64_t lo;
    int64_t hi;
    int64_t min_grain;
    int64_t splits;
    void (*chunk_fn)(int64_t, int64_t, void *);
    void *env;
    atomic_int done;
} KsParSplit;

static void ks_par_split_exec(
    int64_t lo,
    int64_t hi,
    int64_t min_grain,
    int64_t splits,
    void (*chunk_fn)(int64_t, int64_t, void *),
    void *env
);

static void ks_par_split_run(void *p) {
    KsParSplit *s = (KsParSplit *)p;
    /* Stolen by another worker: refresh split budget if more workers are idle. */
    int64_t sp = s->splits;
    if (sp < (int64_t)g_pool.num_workers) {
        sp = (int64_t)g_pool.num_workers;
    }
    ks_par_split_exec(s->lo, s->hi, s->min_grain, sp, s->chunk_fn, s->env);
    atomic_store_explicit(&s->done, 1, memory_order_release);
}

static void ks_par_split_exec(
    int64_t lo,
    int64_t hi,
    int64_t min_grain,
    int64_t splits,
    void (*chunk_fn)(int64_t, int64_t, void *),
    void *env
) {
    while ((uint64_t)hi - (uint64_t)lo > (uint64_t)min_grain) {
        if (splits <= 0) {
            if (atomic_load_explicit(&g_pool.idle_workers, memory_order_relaxed) > 0) {
                splits = (int64_t)g_pool.num_workers;
            } else {
                break;
            }
        }
        int64_t mid = (int64_t)((uint64_t)lo + ((uint64_t)hi - (uint64_t)lo) / 2);
        KsParSplit right;
        right.lo = mid;
        right.hi = hi;
        right.min_grain = min_grain;
        right.splits = splits / 2;
        right.chunk_fn = chunk_fn;
        right.env = env;
        atomic_init(&right.done, 0);

        int64_t wid = t_worker_id;
        KsTask t = { ks_par_split_run, &right, t_scope };
        if (ks_deque_push(&g_pool.deques[wid], t)) {
            atomic_fetch_add_explicit(&g_pool.queued_tasks, 1, memory_order_release);
            ks_pool_wake_one_if_sleeping();

            ks_par_split_exec(lo, mid, min_grain, splits / 2, chunk_fn, env);

            KsTask popped;
            if (ks_deque_pop(&g_pool.deques[wid], NULL, &popped)) {
                atomic_fetch_sub_explicit(&g_pool.queued_tasks, 1, memory_order_relaxed);
                if (popped.arg == &right) {
                    /* Right half was not stolen: continue iteratively on [mid, hi). */
                    lo = mid;
                    splits = splits / 2;
                    continue;
                }
                ks_run(&popped);
            }
            /* Right half was stolen: help-steal until thief finishes it. */
            ks_help_until_done(&right.done, t_scope);
            return;
        } else {
            break;
        }
    }
    chunk_fn(lo, hi, env);
}

void __ks_par_for(
    int64_t start,
    int64_t end,
    int64_t grain,
    void (*chunk_fn)(int64_t, int64_t, void *),
    void *env
) {
    if (end == start) return; /* the caller makes this so for every empty range */
    uint64_t total = (uint64_t)end - (uint64_t)start;
    uint64_t nt = ks_effective_threads();
    int64_t min_grain = grain > 0 ? grain : 1;
    if (nt <= 1 || total <= (uint64_t)min_grain) {
        chunk_fn(start, end, env);
        return;
    }
    int claimed_w0;
    KsScope *scope = ks_scope_open(&claimed_w0);
    if (!scope) {
        chunk_fn(start, end, env);
        return;
    }
    KsScope *outer = t_scope;
    t_scope = scope;
    int64_t init_splits = (int64_t)(nt * 2);
    ks_par_split_exec(start, end, min_grain, init_splits, chunk_fn, env);
    t_scope = outer;
    ks_scope_close(claimed_w0);
}

/* -------------------------------------------------------------------------
 * par for reduce (adaptive lazy binary splitting with deterministic combine)
 * ------------------------------------------------------------------------- */

typedef struct {
    int64_t lo;
    int64_t hi;
    int64_t min_grain;
    int64_t splits;
    void (*chunk_fn)(int64_t, int64_t, void *, void *);
    void (*combine_fn)(void *, void *);
    void *env;
    void *acc_slot;
    uint64_t acc_size;
    uint64_t acc_align;
    atomic_int done;
} KsReduceSplit;

static void ks_reduce_split_exec(
    int64_t lo,
    int64_t hi,
    int64_t min_grain,
    int64_t splits,
    void (*chunk_fn)(int64_t, int64_t, void *, void *),
    void (*combine_fn)(void *, void *),
    void *env,
    void *out_acc,
    uint64_t acc_size,
    uint64_t acc_align
);

static void ks_reduce_split_run(void *p) {
    KsReduceSplit *s = (KsReduceSplit *)p;
    int64_t sp = s->splits;
    if (sp < (int64_t)g_pool.num_workers) {
        sp = (int64_t)g_pool.num_workers;
    }
    ks_reduce_split_exec(
        s->lo, s->hi, s->min_grain, sp,
        s->chunk_fn, s->combine_fn, s->env, s->acc_slot, s->acc_size, s->acc_align
    );
    atomic_store_explicit(&s->done, 1, memory_order_release);
}

static void ks_reduce_split_exec(
    int64_t lo,
    int64_t hi,
    int64_t min_grain,
    int64_t splits,
    void (*chunk_fn)(int64_t, int64_t, void *, void *),
    void (*combine_fn)(void *, void *),
    void *env,
    void *out_acc,
    uint64_t acc_size,
    uint64_t acc_align
) {
    if ((uint64_t)hi - (uint64_t)lo > (uint64_t)min_grain) {
        if (splits <= 0 && atomic_load_explicit(&g_pool.idle_workers, memory_order_relaxed) > 0) {
            splits = (int64_t)g_pool.num_workers;
        }
        if (splits > 0) {
            int64_t mid = (int64_t)((uint64_t)lo + ((uint64_t)hi - (uint64_t)lo) / 2);
            _Alignas(64) uint8_t stack_acc[64];
            void *heap_acc = NULL;
            void *right_acc = stack_acc; /* a size is a multiple of the alignment */
            if (acc_size > sizeof(stack_acc)) {
                heap_acc = ks_alloc((size_t)(acc_size + acc_align));
                uintptr_t end = (uintptr_t)heap_acc + acc_align - 1;
                right_acc = (void *)(end - end % acc_align);
            }

            KsReduceSplit right;
            right.lo = mid;
            right.hi = hi;
            right.min_grain = min_grain;
            right.splits = splits / 2;
            right.chunk_fn = chunk_fn;
            right.combine_fn = combine_fn;
            right.env = env;
            right.acc_slot = right_acc;
            right.acc_size = acc_size;
            right.acc_align = acc_align;
            atomic_init(&right.done, 0);

            int64_t wid = t_worker_id;
            KsTask t = { ks_reduce_split_run, &right, t_scope };
            if (ks_deque_push(&g_pool.deques[wid], t)) {
                atomic_fetch_add_explicit(&g_pool.queued_tasks, 1, memory_order_release);
                ks_pool_wake_one_if_sleeping();

                ks_reduce_split_exec(
                    lo, mid, min_grain, splits / 2,
                    chunk_fn, combine_fn, env, out_acc, acc_size, acc_align
                );

                KsTask popped;
                if (ks_deque_pop(&g_pool.deques[wid], NULL, &popped)) {
                    atomic_fetch_sub_explicit(&g_pool.queued_tasks, 1, memory_order_relaxed);
                    if (popped.arg == &right) {
                        ks_reduce_split_exec(
                            mid, hi, min_grain, splits / 2,
                            chunk_fn, combine_fn, env, right_acc, acc_size, acc_align
                        );
                    } else {
                        ks_run(&popped);
                        ks_help_until_done(&right.done, t_scope);
                    }
                } else {
                    ks_help_until_done(&right.done, t_scope);
                }

                /* Deterministic left-to-right combine. */
                combine_fn(out_acc, right_acc);
                free(heap_acc);
                return;
            }
            free(heap_acc);
        }
    }
    chunk_fn(lo, hi, env, out_acc);
}

void __ks_par_reduce(
    int64_t start,
    int64_t end,
    int64_t grain,
    void (*chunk_fn)(int64_t, int64_t, void *, void *),
    void (*combine_fn)(void *, void *),
    void *env,
    void *out_acc,
    uint64_t acc_size,
    uint64_t acc_align
) {
    if (end == start) return; /* the caller makes this so for every empty range */
    uint64_t total = (uint64_t)end - (uint64_t)start;
    uint64_t nt = ks_effective_threads();
    int64_t min_grain = grain > 0 ? grain : 1;
    if (nt <= 1 || total <= (uint64_t)min_grain) {
        chunk_fn(start, end, env, out_acc);
        return;
    }
    int claimed_w0;
    KsScope *scope = ks_scope_open(&claimed_w0);
    if (!scope) {
        chunk_fn(start, end, env, out_acc);
        return;
    }
    KsScope *outer = t_scope;
    t_scope = scope;
    int64_t init_splits = (int64_t)(nt * 2);
    ks_reduce_split_exec(
        start, end, min_grain, init_splits,
        chunk_fn, combine_fn, env, out_acc, acc_size, acc_align
    );
    t_scope = outer;
    ks_scope_close(claimed_w0);
}

/* -------------------------------------------------------------------------
 * task_group
 * ------------------------------------------------------------------------- */

typedef struct KsTgItem KsTgItem;

/* The body of a group may hold a lock that a task takes, so `__ks_tg_spawn` never runs a task. */
typedef struct {
    atomic_int_fast64_t pending;
    /* Tasks that no deque took, the last one first. `__ks_tg_wait` sees to them. */
    _Atomic(KsTgItem *) later;
    KsScope *scope; /* NULL with one thread, or if none could be opened: all tasks are in `later` */
    int claimed_w0;
} KsTaskGroup;

struct KsTgItem {
    void (*fn)(void *);
    void *arg;
    KsTaskGroup *tg;
    KsTgItem *next;
};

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
    KsTaskGroup *tg = (KsTaskGroup *)ks_alloc(sizeof(KsTaskGroup));
    atomic_init(&tg->pending, 0);
    atomic_init(&tg->later, NULL);
    tg->claimed_w0 = 0;
    tg->scope = ks_effective_threads() > 1 ? ks_scope_open(&tg->claimed_w0) : NULL;
    return (uint64_t)(uintptr_t)tg;
}

void __ks_tg_spawn(uint64_t tg_addr, void (*fn)(void *), void *arg) {
    KsTaskGroup *tg = (KsTaskGroup *)(uintptr_t)tg_addr;
    KsTgItem *item = (KsTgItem *)ks_alloc(sizeof(KsTgItem));
    item->fn = fn;
    item->arg = arg;
    item->tg = tg;
    atomic_fetch_add_explicit(&tg->pending, 1, memory_order_release);
    if (tg->scope && ks_pool_try_submit((KsTask){ ks_tg_item_run, item, tg->scope })) return;
    item->next = atomic_load_explicit(&tg->later, memory_order_relaxed);
    while (!atomic_compare_exchange_weak_explicit(
            &tg->later, &item->next, item, memory_order_release, memory_order_relaxed)) {
    }
}

/* Runs the tasks in `later` in the order they started, or gives them to the pool. */
static void ks_tg_run_later(KsTaskGroup *tg) {
    KsTgItem *item = atomic_exchange_explicit(&tg->later, NULL, memory_order_acquire);
    KsTgItem *first = NULL;
    while (item) {
        KsTgItem *next = item->next;
        item->next = first;
        first = item;
        item = next;
    }
    while (first) {
        KsTgItem *next = first->next;
        KsTask t = { ks_tg_item_run, first, tg->scope };
        if (!tg->scope) {
            ks_tg_item_run(first);
        } else if (!ks_pool_try_submit(t)) {
            ks_run(&t);
        }
        first = next;
    }
}

void __ks_tg_wait(uint64_t tg_addr) {
    KsTaskGroup *tg = (KsTaskGroup *)(uintptr_t)tg_addr;
    if (!tg) return;
    int spin = 0;
    while (atomic_load_explicit(&tg->pending, memory_order_acquire) > 0) {
        KsTask task;
        if (atomic_load_explicit(&tg->later, memory_order_relaxed)) {
            ks_tg_run_later(tg);
            spin = 0;
        } else if (tg->scope && ks_pool_try_pop_or_steal(t_worker_id, tg->scope, &task)) {
            ks_run(&task);
            spin = 0;
        } else if (spin < 64) {
            ks_cpu_relax();
            spin++;
        } else {
            ks_thread_yield();
        }
    }
    if (tg->scope) ks_scope_close(tg->claimed_w0);
    free(tg);
}

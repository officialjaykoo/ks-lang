// Runtime call-path / crash-backtrace helper compiled and linked ONLY when `-g` or `-g1` is passed.
// Without `-g`, none of this is compiled, linked, or called (zero runtime overhead).

use base.sha256
use code.target.SystemKind
use driver.c_build
use driver.system.System

comptime let TRACE_C: Str = "
#ifndef _WIN32
#define _GNU_SOURCE
#endif
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static volatile int ks_trace_stopping = 0;

static int ks_skip_func(const char *fn) {
    if (!fn || !fn[0] || strcmp(fn, \"??\") == 0) return 1;
    if (strncmp(fn, \"__ks_\", 5) == 0) return 1;
    if (strncmp(fn, \"ks_trace_\", 9) == 0) return 1;
    if (strncmp(fn, \"ks_veh_\", 7) == 0) return 1;
    if (strncmp(fn, \"ks_sig_\", 7) == 0) return 1;
    if (strncmp(fn, \"ks_emit_\", 8) == 0) return 1;
    if (strcmp(fn, \"__tmainCRTStartup\") == 0 || strcmp(fn, \"mainCRTStartup\") == 0) return 1;
    if (strcmp(fn, \"_start\") == 0 || strcmp(fn, \"__libc_start_main\") == 0) return 1;
    return 0;
}

static void ks_format_symbolizer_out(const char *buf, size_t len) {
    const char header[] = \"call path:\\n\";
    int printed_header = 0;
    size_t i = 0;
    while (i < len) {
        size_t fstart = i;
        while (i < len && buf[i] != '\\n' && buf[i] != '\\r') i++;
        size_t fend = i;
        while (i < len && (buf[i] == '\\n' || buf[i] == '\\r')) i++;
        if (fstart == fend) continue;
        if (i >= len) break;
        size_t lstart = i;
        while (i < len && buf[i] != '\\n' && buf[i] != '\\r') i++;
        size_t lend = i;
        while (i < len && (buf[i] == '\\n' || buf[i] == '\\r')) i++;

        char fn[256];
        char loc[512];
        size_t flen = fend - fstart;
        if (flen >= sizeof(fn)) flen = sizeof(fn) - 1;
        memcpy(fn, buf + fstart, flen);
        fn[flen] = 0;

        size_t llen = lend - lstart;
        if (llen >= sizeof(loc)) llen = sizeof(loc) - 1;
        memcpy(loc, buf + lstart, llen);
        loc[llen] = 0;

        char *disc = strstr(loc, \" (discriminator\");
        if (disc) *disc = 0;
        char *last_colon = strrchr(loc, ':');
        if (last_colon && last_colon > loc + 2) {
            char *prev_colon = last_colon - 1;
            while (prev_colon > loc + 2 && *prev_colon != ':' && *prev_colon != '/' && *prev_colon != '\\\\') prev_colon--;
            if (*prev_colon == ':') *last_colon = 0;
        }

        if (ks_skip_func(fn)) continue;
        if (strstr(loc, \"??:0\") || strstr(loc, \"?:0\") || strstr(loc, \"<invalid>:0\")) continue;
        if (!printed_header) {
            fwrite(header, 1, sizeof(header) - 1, stderr);
            printed_header = 1;
        }
        const char *shown = (strncmp(fn, \".L\", 2) == 0) ? fn + 2 : fn;
        if (strcmp(shown, \"main.1\") == 0) shown = \"main\";
        fprintf(stderr, \"  at %s (%s)\\n\", shown, loc);
    }
    fflush(stderr);
}

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <windows.h>

static int ks_run_symbolizer_win(const char *prefix, const char *exe, const uint64_t *addrs, int count) {
    char cmd[8192];
    int pos = snprintf(cmd, sizeof(cmd), \"%s \\\"%s\\\"\", prefix, exe);
    for (int i = 0; i < count && pos < (int)sizeof(cmd) - 32; ++i) {
        pos += snprintf(cmd + pos, sizeof(cmd) - pos, \" 0x%llx\", (unsigned long long)addrs[i]);
    }
    SECURITY_ATTRIBUTES sa;
    memset(&sa, 0, sizeof(sa));
    sa.nLength = sizeof(sa);
    sa.bInheritHandle = TRUE;
    HANDLE rd = NULL, wr = NULL;
    if (!CreatePipe(&rd, &wr, &sa, 0)) return 0;
    SetHandleInformation(rd, HANDLE_FLAG_INHERIT, 0);

    HANDLE nul = CreateFileA(\"NUL\", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, &sa, OPEN_EXISTING, 0, NULL);
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    memset(&si, 0, sizeof(si));
    memset(&pi, 0, sizeof(pi));
    si.cb = sizeof(si);
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdOutput = wr;
    si.hStdError = nul;
    si.hStdInput = nul;

    BOOL ok = CreateProcessA(NULL, cmd, NULL, NULL, TRUE, CREATE_NO_WINDOW, NULL, NULL, &si, &pi);
    CloseHandle(wr);
    if (nul && nul != INVALID_HANDLE_VALUE) CloseHandle(nul);
    if (!ok) {
        CloseHandle(rd);
        return 0;
    }
    char *buf = (char *)malloc(65536);
    size_t total = 0;
    DWORD start_ms = GetTickCount();
    while (buf && total < 65535) {
        DWORD avail = 0;
        if (!PeekNamedPipe(rd, NULL, 0, NULL, &avail, NULL)) {
            DWORD n = 0;
            while (total < 65535 && ReadFile(rd, buf + total, (DWORD)(65535 - total), &n, NULL) && n > 0) {
                total += n;
            }
            break;
        }
        if (avail > 0) {
            DWORD want = (DWORD)(65535 - total);
            if (avail < want) want = avail;
            DWORD n = 0;
            if (!ReadFile(rd, buf + total, want, &n, NULL) || n == 0) break;
            total += n;
            continue;
        }
        if (WaitForSingleObject(pi.hProcess, 10) == WAIT_OBJECT_0) {
            DWORD n = 0;
            while (total < 65535 && ReadFile(rd, buf + total, (DWORD)(65535 - total), &n, NULL) && n > 0) {
                total += n;
            }
            break;
        }
        if (GetTickCount() - start_ms > 3000) {
            TerminateProcess(pi.hProcess, 1);
            break;
        }
    }
    if (buf) buf[total] = 0;
    CloseHandle(rd);
    if (WaitForSingleObject(pi.hProcess, 200) != WAIT_OBJECT_0) {
        TerminateProcess(pi.hProcess, 1);
    }
    DWORD exit_code = 1;
    GetExitCodeProcess(pi.hProcess, &exit_code);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    int good = (exit_code == 0 && buf && total > 0);
    if (good) ks_format_symbolizer_out(buf, total);
    free(buf);
    return good;
}

static uint64_t ks_disk_image_base(const char *exe, uint64_t fallback) {
    FILE *f = fopen(exe, \"rb\");
    if (!f) return fallback;
    IMAGE_DOS_HEADER dos;
    if (fread(&dos, sizeof(dos), 1, f) != 1 || dos.e_magic != IMAGE_DOS_SIGNATURE) { fclose(f); return fallback; }
    if (fseek(f, dos.e_lfanew, SEEK_SET) != 0) { fclose(f); return fallback; }
    IMAGE_NT_HEADERS64 nt;
    if (fread(&nt, sizeof(nt), 1, f) != 1 || nt.Signature != IMAGE_NT_SIGNATURE) { fclose(f); return fallback; }
    fclose(f);
    return nt.OptionalHeader.ImageBase;
}

static void ks_emit_win_addrs(const uint64_t *addrs, int count) {
    if (count == 0) return;
    HMODULE mod = GetModuleHandleA(NULL);
    if (!mod) return;
    char exe[1024];
    DWORD elen = GetModuleFileNameA(mod, exe, sizeof(exe) - 1);
    if (elen == 0) return;
    exe[elen] = 0;
    if (!ks_run_symbolizer_win(\"ksc.exe symbolize\", exe, addrs, count)) {
        if (!ks_run_symbolizer_win(\"llvm-symbolizer.exe --inlines --no-demangle --output-style=GNU -e\", exe, addrs, count)) {
            ks_run_symbolizer_win(\"addr2line.exe -i -f -e\", exe, addrs, count);
        }
    }
}

static void ks_trace_walk_ctx(CONTEXT *ctx, int is_crash) {
    HMODULE mod = GetModuleHandleA(NULL);
    if (!mod) return;
    char exe[1024];
    DWORD elen = GetModuleFileNameA(mod, exe, sizeof(exe) - 1);
    if (elen == 0) return;
    exe[elen] = 0;
    IMAGE_DOS_HEADER *dos = (IMAGE_DOS_HEADER *)mod;
    IMAGE_NT_HEADERS64 *nt = (IMAGE_NT_HEADERS64 *)((uint8_t *)mod + dos->e_lfanew);
    uint64_t image_base = ks_disk_image_base(exe, nt->OptionalHeader.ImageBase);
    uint64_t image_size = nt->OptionalHeader.SizeOfImage;
    uint64_t mod_base = (uint64_t)(uintptr_t)mod;

    uint64_t addrs[64];
    int count = 0;
    for (int frame = 0; frame < 64; ++frame) {
        DWORD64 rip = ctx->Rip;
        DWORD64 rsp = ctx->Rsp;
        if (rip == 0) break;
        if (rip >= mod_base && rip < mod_base + image_size) {
            uint64_t adj = (frame == 0 && is_crash) ? rip : (rip > mod_base ? rip - 1 : rip);
            addrs[count++] = (adj - mod_base) + image_base;
        }
        DWORD64 img_base = 0;
        PRUNTIME_FUNCTION rf = RtlLookupFunctionEntry(rip, &img_base, NULL);
        if (!rf) break;
        void *handler_data = NULL;
        DWORD64 establisher = 0;
        RtlVirtualUnwind(UNW_FLAG_NHANDLER, img_base, rip, rf, ctx, &handler_data, &establisher, NULL);
        if (ctx->Rip == rip && ctx->Rsp == rsp) break;
    }
    ks_emit_win_addrs(addrs, count);
}

static LONG WINAPI ks_veh_handler(EXCEPTION_POINTERS *ep) {
    if (ks_trace_stopping) return EXCEPTION_CONTINUE_SEARCH;
    DWORD code = ep->ExceptionRecord->ExceptionCode;
    const char *label = NULL;
    if (code == EXCEPTION_ACCESS_VIOLATION) label = \"access violation\";
    else if (code == EXCEPTION_IN_PAGE_ERROR) label = \"in-page error\";
    else if (code == EXCEPTION_ILLEGAL_INSTRUCTION) label = \"illegal instruction\";
    else if (code == EXCEPTION_PRIV_INSTRUCTION) label = \"privileged instruction\";
    else if (code == EXCEPTION_INT_DIVIDE_BY_ZERO) label = \"integer divide by zero\";
    else if (code == EXCEPTION_STACK_OVERFLOW) label = \"stack overflow\";
    else if (code == EXCEPTION_BREAKPOINT) label = \"trap\";
    else return EXCEPTION_CONTINUE_SEARCH;

    ks_trace_stopping = 1;
    fflush(stdout);
    fprintf(stderr, \"crash: %s (0x%08lx)\\n\", label, (unsigned long)code);
    fflush(stderr);
    CONTEXT ctx = *ep->ContextRecord;
    ks_trace_walk_ctx(&ctx, 1);
    TerminateProcess(GetCurrentProcess(), code);
    return EXCEPTION_CONTINUE_SEARCH;
}

void __ks_trace_init(void) {
    AddVectoredExceptionHandler(1, ks_veh_handler);
}

void __ks_print_trace(void) {
    ks_trace_stopping = 1;
    HMODULE mod = GetModuleHandleA(NULL);
    if (!mod) return;
    char exe[1024];
    DWORD elen = GetModuleFileNameA(mod, exe, sizeof(exe) - 1);
    if (elen == 0) return;
    exe[elen] = 0;
    IMAGE_DOS_HEADER *dos = (IMAGE_DOS_HEADER *)mod;
    IMAGE_NT_HEADERS64 *nt = (IMAGE_NT_HEADERS64 *)((uint8_t *)mod + dos->e_lfanew);
    uint64_t image_base = ks_disk_image_base(exe, nt->OptionalHeader.ImageBase);
    uint64_t image_size = nt->OptionalHeader.SizeOfImage;
    uint64_t mod_base = (uint64_t)(uintptr_t)mod;

    void *raw[64];
    USHORT n = RtlCaptureStackBackTrace(0, 64, raw, NULL);
    uint64_t addrs[64];
    int count = 0;
    for (USHORT i = 0; i < n; ++i) {
        uint64_t rip = (uint64_t)(uintptr_t)raw[i];
        if (rip >= mod_base && rip < mod_base + image_size) {
            uint64_t adj = rip > mod_base ? rip - 1 : rip;
            addrs[count++] = (adj - mod_base) + image_base;
        }
    }
    ks_emit_win_addrs(addrs, count);
}

#else
#include <dlfcn.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <sys/wait.h>
#include <unistd.h>
#include <unwind.h>

void __ks_trace_init(void);

typedef struct {
    uint64_t addrs[64];
    int count;
    int is_pie;
} KsUnwindState;

static _Unwind_Reason_Code ks_unwind_cb(struct _Unwind_Context *ctx, void *arg) {
    KsUnwindState *st = (KsUnwindState *)arg;
    if (st->count >= 64) return _URC_END_OF_STACK;
    // After a signal the address is the instruction that failed, not the one after a call.
    int before = 0;
    uintptr_t ip = _Unwind_GetIPInfo(ctx, &before);
    if (ip == 0) return _URC_END_OF_STACK;
    // Only code of the program itself: the symbolizer reads no other file.
    Dl_info info, own;
    if (dladdr((void *)ip, &info) && info.dli_fbase && dladdr((void *)__ks_trace_init, &own) && info.dli_fbase == own.dli_fbase) {
        uintptr_t adj = before ? ip : ip - 1;
        uint64_t sym = st->is_pie ? (uint64_t)(adj - (uintptr_t)info.dli_fbase) : (uint64_t)adj;
        st->addrs[st->count++] = sym;
    }
    return _URC_NO_REASON;
}

static int ks_is_pie_elf(const char *exe) {
    FILE *f = fopen(exe, \"rb\");
    if (!f) return 1;
    unsigned char hdr[20];
    size_t n = fread(hdr, 1, sizeof(hdr), f);
    fclose(f);
    if (n < 18) return 1;
    return hdr[16] == 3;
}

static int ks_run_symbolizer_posix(const char *tool, int mode, const char *exe, const uint64_t *addrs, int count) {
    int pfd[2];
    if (pipe(pfd) != 0) return 0;
    pid_t pid = fork();
    if (pid < 0) {
        close(pfd[0]); close(pfd[1]);
        return 0;
    }
    if (pid == 0) {
        close(pfd[0]);
        dup2(pfd[1], STDOUT_FILENO);
        close(pfd[1]);
        int dn = open(\"/dev/null\", O_RDWR);
        if (dn >= 0) {
            dup2(dn, STDIN_FILENO);
            dup2(dn, STDERR_FILENO);
            close(dn);
        }
        char *argv[80];
        char hex[64][24];
        int k = 0;
        argv[k++] = (char *)tool;
        if (mode == 0) {
            argv[k++] = (char *)\"symbolize\";
        } else if (mode == 1) {
            argv[k++] = (char *)\"--inlines\";
            argv[k++] = (char *)\"--no-demangle\";
            argv[k++] = (char *)\"--output-style=GNU\";
            argv[k++] = (char *)\"-e\";
        } else {
            argv[k++] = (char *)\"-i\";
            argv[k++] = (char *)\"-f\";
            argv[k++] = (char *)\"-e\";
        }
        argv[k++] = (char *)exe;
        for (int i = 0; i < count && k < 78; ++i) {
            snprintf(hex[i], sizeof(hex[i]), \"0x%llx\", (unsigned long long)addrs[i]);
            argv[k++] = hex[i];
        }
        argv[k] = NULL;
        execvp(tool, argv);
        _exit(127);
    }
    close(pfd[1]);
    char *buf = (char *)malloc(65536);
    size_t total = 0;
    int waited_ms = 0;
    while (buf && total < 65535 && waited_ms < 3000) {
        struct pollfd p;
        p.fd = pfd[0];
        p.events = POLLIN;
        int pr = poll(&p, 1, 100);
        if (pr > 0) {
            ssize_t n = read(pfd[0], buf + total, 65535 - total);
            if (n <= 0) break;
            total += (size_t)n;
        } else if (pr == 0) {
            waited_ms += 100;
        } else {
            break;
        }
    }
    if (buf) buf[total] = 0;
    close(pfd[0]);
    int status = 0;
    if (waitpid(pid, &status, WNOHANG) == 0) {
        if (waited_ms >= 3000) kill(pid, SIGKILL);
        waitpid(pid, &status, 0);
    }
    int good = (WIFEXITED(status) && WEXITSTATUS(status) == 0 && buf && total > 0);
    if (good) ks_format_symbolizer_out(buf, total);
    free(buf);
    return good;
}

static void ks_trace_emit_posix(void) {
    char exe[1024];
    ssize_t elen = readlink(\"/proc/self/exe\", exe, sizeof(exe) - 1);
    if (elen <= 0) return;
    exe[elen] = 0;
    KsUnwindState st;
    st.count = 0;
    st.is_pie = ks_is_pie_elf(exe);
    _Unwind_Backtrace(ks_unwind_cb, &st);
    if (st.count == 0) return;
    if (!ks_run_symbolizer_posix(\"ksc\", 0, exe, st.addrs, st.count)) {
        if (!ks_run_symbolizer_posix(\"llvm-symbolizer-23\", 1, exe, st.addrs, st.count)) {
            if (!ks_run_symbolizer_posix(\"llvm-symbolizer\", 1, exe, st.addrs, st.count)) {
                ks_run_symbolizer_posix(\"addr2line\", 2, exe, st.addrs, st.count);
            }
        }
    }
}

static char ks_alt_stack[65536];

static void ks_sig_handler(int sig, siginfo_t *info, void *ucontext) {
    (void)info; (void)ucontext;
    if (!ks_trace_stopping) {
        ks_trace_stopping = 1;
        const char *label = \"signal\";
        if (sig == SIGSEGV) label = \"SIGSEGV (segmentation fault)\";
        else if (sig == SIGBUS) label = \"SIGBUS (bus error)\";
        else if (sig == SIGFPE) label = \"SIGFPE (arithmetic error)\";
        else if (sig == SIGILL) label = \"SIGILL (illegal instruction)\";
        else if (sig == SIGABRT) label = \"SIGABRT (abort)\";
        fprintf(stderr, \"crash: %s\\n\", label);
        fflush(stderr);
        ks_trace_emit_posix();
    }
    signal(sig, SIG_DFL);
    raise(sig);
}

void __ks_trace_init(void) {
    stack_t ss;
    ss.ss_sp = ks_alt_stack;
    ss.ss_size = sizeof(ks_alt_stack);
    ss.ss_flags = 0;
    sigaltstack(&ss, NULL);
    struct sigaction sa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_sigaction = ks_sig_handler;
    sa.sa_flags = SA_SIGINFO | SA_ONSTACK | SA_RESETHAND;
    sigaction(SIGSEGV, &sa, NULL);
    sigaction(SIGBUS, &sa, NULL);
    sigaction(SIGFPE, &sa, NULL);
    sigaction(SIGILL, &sa, NULL);
    sigaction(SIGABRT, &sa, NULL);
}

void __ks_print_trace(void) {
    ks_trace_stopping = 1;
    ks_trace_emit_posix();
}
#endif
"

// Compiles `TRACE_C` once into a cached `.o` file using the embedded Clang driver (`ksc cc`).
pub fn object[S: System + Sync](os: S, io: BlockingIo, sys: SystemKind) -> Result[String, String] {
    let key = sha256.hex(f"trace_rt_v7 {sys.platform().triple} {TRACE_C}".to_string().as_bytes())
    let base = os.inside(os.temporary_folder().as_str(), "ksc_rt_cache")
    os.make_folder(base.as_str())
    let obj = os.inside(base.as_str(), f"trace_{key[checked ..16]}.o".to_string().as_str())
    if io.read_file_bytes(obj.as_str()).is_ok() {
        return Ok(obj)
    }
    let src = os.inside(base.as_str(), f"trace_{key[checked ..16]}.c".to_string().as_str())
    if io.write_file(src.as_str(), TRACE_C).is_err() {
        return Err(f"cannot write `{src}`".to_string())
    }
    let tmp_obj = f"{obj}.{os.process()}.tmp".to_string()
    var args = List[String].new()
    args.push("cc".to_string())
    for a in c_build.system_include_args(os).into_iter() { args.push(move a) }
    args.push("-O2".to_string())
    args.push("-c".to_string())
    if sys != SystemKind.Windows { args.push("-fPIC".to_string()) }
    args.push(f"--target={sys.platform().triple}".to_string())
    args.push(src.clone())
    args.push("-o".to_string())
    args.push(tmp_obj.clone())
    let code = os.run(os.own_path().as_str(), args).unwrap_or(1)
    os.remove(src.as_str())
    if code != 0 {
        os.remove(tmp_obj.as_str())
        return Err("failed to compile debug call-path runtime".to_string())
    }
    if !os.rename(tmp_obj.as_str(), obj.as_str()) {
        os.remove(tmp_obj.as_str())
    }
    Ok(obj)
}

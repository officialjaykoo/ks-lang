//! The C functions that LLVM knows by their names. It computes a call of `sqrt` or `pow` itself, also if
//! the function of that name is one of the program and does something else.

/// From `llvm/Analysis/TargetLibraryInfo.td` of LLVM 23.1: all that a KS function can be called.
const NAMES: &str = "
    abort abs access acos acosf acosh acoshf acoshl acosl aligned_alloc asin asinf asinh asinhf asinhl asinl
    atan atan2 atan2f atan2l atanf atanh atanhf atanhl atanl atexit atof atoi atol atoll bcmp bcopy bzero
    cabs cabsf cabsl calloc cbrt cbrtf cbrtl ceil ceilf ceill chmod chown clearerr closedir copysign
    copysignf copysignl cos cosf cosh coshf coshl cosl ctermid erf erff erfl execl execle execlp execv
    execve execvp execvpe exit exp exp10 exp10f exp10l exp2 exp2f exp2l expf expl expm1 expm1f expm1l fabs
    fabsf fabsl fclose fdim fdimf fdiml fdopen feof ferror fflush ffs ffsl ffsll fgetc fgetc_unlocked
    fgetpos fgets fgets_unlocked fileno fiprintf flockfile floor floorf floorl fls flsl flsll fmax fmaxf
    fmaximum_num fmaximum_numf fmaximum_numl fmaxl fmin fminf fminimum_num fminimum_numf fminimum_numl fminl
    fmod fmodf fmodl fopen fopen64 fork fprintf fputc fputc_unlocked fputs fputs_unlocked fread
    fread_unlocked free frexp frexpf frexpl fscanf fseek fseeko fseeko64 fsetpos fstat fstat64 fstatvfs
    fstatvfs64 ftell ftello ftello64 ftrylockfile funlockfile fwrite fwrite_unlocked getc getc_unlocked
    getchar getchar_unlocked getenv getitimer getlogin_r getpwnam gets gettimeofday htonl htons hypot hypotf
    hypotl ilogb ilogbf ilogbl iprintf isascii isdigit labs lchown ldexp ldexpf ldexpl llabs log log10
    log10f log10l log1p log1pf log1pl log2 log2f log2l logb logbf logbl logf logl lstat lstat64 malloc
    memalign memccpy memchr memcmp memcpy memmove mempcpy memrchr memset memset_pattern16 memset_pattern4
    memset_pattern8 mkdir mktime modf modff modfl nan nanf nanl nearbyint nearbyintf nearbyintl nextafter
    nextafterf nextafterl nexttoward nexttowardf nexttowardl ntohl ntohs open open64 opendir pclose perror
    popen posix_memalign pow powf powl pread printf putc putc_unlocked putchar putchar_unlocked puts pvalloc
    pwrite qsort read readlink realloc reallocarray reallocf realpath remainder remainderf remainderl remove
    remquo remquof remquol rename rewind rint rintf rintl rmdir round roundeven roundevenf roundevenl roundf
    roundl scalbln scalblnf scalblnl scalbn scalbnf scalbnl scanf setbuf setitimer setvbuf sin sincos
    sincosf sincosl sinf sinh sinhf sinhl sinl siprintf snprintf sprintf sqrt sqrtf sqrtl sscanf stat stat64
    statvfs statvfs64 stpcpy stpncpy strcasecmp strcat strchr strcmp strcoll strcpy strcspn strdup strlcat
    strlcpy strlen strncasecmp strncat strncmp strncpy strndup strnlen strpbrk strrchr strspn strstr strtod
    strtof strtok strtok_r strtol strtold strtoll strtoul strtoull strxfrm system tan tanf tanh tanhf tanhl
    tanl tgamma tgammaf tgammal times tmpfile tmpfile64 toascii trunc truncf truncl uname ungetc unlink
    unsetenv utime utimes valloc vec_calloc vec_free vec_malloc vec_realloc vfprintf vfscanf vprintf vscanf
    vsnprintf vsprintf vsscanf wcslen write
";

pub(super) fn is_known_to_llvm(name: &str) -> bool {
    NAMES.split_ascii_whitespace().any(|n| n == name)
}

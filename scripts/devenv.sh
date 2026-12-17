# Source in Git Bash before building:  . scripts/devenv.sh
# Puts MSYS2 MINGW64 (LLVM 23, clang, gcc, ld) first on PATH for this shell only.
KS_MINGW="${KS_MINGW:-C:/msys64/mingw64}"
if [ ! -x "$(cygpath -u "$KS_MINGW")/bin/llvm-config.exe" ]; then
    echo "llvm-config not found under $KS_MINGW/bin; see docs/SETUP.md" >&2
    return 1 2>/dev/null || exit 1
fi
export PATH="$(cygpath -u "$KS_MINGW")/bin:$PATH"
export LLVM_SYS_231_PREFIX="$KS_MINGW"
echo "KS dev env: $(llvm-config --version) at $KS_MINGW"

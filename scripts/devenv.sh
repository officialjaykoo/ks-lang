# Source in Git Bash before building:  . scripts/devenv.sh
# Puts MSYS2 MINGW64 (LLVM 23, clang, gcc, ld) first on PATH for this shell only.
PADO_MINGW="${PADO_MINGW:-C:/msys64/mingw64}"
if [ ! -x "$(cygpath -u "$PADO_MINGW")/bin/llvm-config.exe" ]; then
    echo "llvm-config not found under $PADO_MINGW/bin; see docs/SETUP.md" >&2
    return 1 2>/dev/null || exit 1
fi
export PATH="$(cygpath -u "$PADO_MINGW")/bin:$PATH"
echo "Pado dev env: $(llvm-config --version) at $PADO_MINGW"

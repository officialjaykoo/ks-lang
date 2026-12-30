// The linker inside of `ksc` for Windows, so that a released one needs no other program. `scripts/release.py` builds it with `KS_LLD`; without
// that there is none, and `ksc` calls a C compiler.

#ifdef KS_LLD
// Its value is a file with empty functions for the CPUs that `ksc` does not have.
#include KS_LLD
#include "lld/Common/Driver.h"
#include "llvm/Support/MemoryBuffer.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/WindowsManifest/WindowsManifestMerger.h"

// Merging manifests would need libxml2. `ksc` never asks for it.
namespace llvm::windows_manifest {
class WindowsManifestMerger::WindowsManifestMergerImpl {};
bool isAvailable() { return false; }
WindowsManifestMerger::WindowsManifestMerger() = default;
WindowsManifestMerger::~WindowsManifestMerger() = default;
Error WindowsManifestMerger::merge(MemoryBufferRef) { return createStringError("no manifests"); }
std::unique_ptr<MemoryBuffer> WindowsManifestMerger::getMergedManifest() { return nullptr; }
} // namespace llvm::windows_manifest

LLD_HAS_DRIVER(mingw)

// Links with these arguments, the first of which is the name of the program, and gives the exit code. Only for a process of its own.
extern "C" int ks_link(const char *const *Args, size_t Count) {
  return lld::lldMain({Args, Count}, llvm::outs(), llvm::errs(), {{lld::MinGW, &lld::mingw::link}}).retCode;
}
#else
#include <cstddef>
#include <cstdio>

extern "C" int ks_link(const char *const *, size_t) {
  std::fputs("this `ksc` has no linker of its own\n", stderr);
  return 1;
}
#endif

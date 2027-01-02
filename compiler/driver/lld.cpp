// The linker inside of `pado` for Windows, and DWARF symbolizer (`pado symbolize`) for `-g`/`-g1` call paths.
// `scripts/release.py` builds the linker with `PADO_LLD`; without that there is none, and `pado` calls a C compiler.

#include "llvm/DebugInfo/Symbolize/Symbolize.h"
#include "llvm/Support/Error.h"
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <string>

// Symbolizes a list of hex addresses in an executable, including inlined frames, in GNU `func\nfile:line\n` format.
extern "C" int pado_symbolize(const char *const *Args, size_t Count) {
  if (Count < 2) return 1;
  std::string Exe = Args[1];
  llvm::symbolize::LLVMSymbolizer::Options Opts;
  Opts.Demangle = false;
  llvm::symbolize::LLVMSymbolizer Sym(Opts);
  for (size_t i = 2; i < Count; ++i) {
    uint64_t Addr = std::strtoull(Args[i], nullptr, 0);
    auto Res = Sym.symbolizeInlinedCode(Exe, {Addr, llvm::object::SectionedAddress::UndefSection});
    if (!Res) {
      llvm::consumeError(Res.takeError());
      continue;
    }
    uint32_t N = Res->getNumberOfFrames();
    for (uint32_t f = 0; f < N; ++f) {
      const auto &F = Res->getFrame(f);
      std::printf("%s\n%s:%u\n", F.FunctionName.c_str(), F.FileName.c_str(), F.Line);
    }
  }
  std::fflush(stdout);
  return 0;
}

#ifdef PADO_LLD
// Its value is a file with empty functions for the CPUs that `pado` does not have.
#include PADO_LLD
#include "lld/Common/Driver.h"
#include "llvm/Support/MemoryBuffer.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/WindowsManifest/WindowsManifestMerger.h"

// Merging manifests would need libxml2. `pado` never asks for it.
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
extern "C" int pado_link(const char *const *Args, size_t Count) {
  return lld::lldMain({Args, Count}, llvm::outs(), llvm::errs(), {{lld::MinGW, &lld::mingw::link}}).retCode;
}
#else
extern "C" int pado_link(const char *const *, size_t) {
  std::fputs("this `pado` has no linker of its own\n", stderr);
  return 1;
}
#endif

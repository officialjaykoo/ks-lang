// What LLVM's C API does not have: the pass pipeline with a pass of our own and `PGOOptions`, and the
// merging of raw profiles. rustc's `PassWrapper.cpp` does the same.

#include <cstring>
#include <memory>
#include <optional>
#include <string>

#include "base_cases.h"

#include "llvm-c/Core.h"
#include "llvm-c/TargetMachine.h"
#include "llvm/IR/DiagnosticHandler.h"
#include "llvm/IR/DiagnosticInfo.h"
#include "llvm/IR/DiagnosticPrinter.h"
#include "llvm/IR/LLVMContext.h"
#include "llvm/IR/Module.h"
#include "llvm/Passes/PassBuilder.h"
#include "llvm/ProfileData/InstrProfReader.h"
#include "llvm/ProfileData/InstrProfWriter.h"
#include "llvm/Support/FileSystem.h"
#include "llvm/Support/PGOOptions.h"
#include "llvm/Support/VirtualFileSystem.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Target/TargetMachine.h"

using namespace llvm;

namespace {

// Counts the functions that do not match the profile, and keeps the first error about the profile.
// All else goes to the handler from before.
struct ProfileDiagnostics final : DiagnosticHandler {
  std::unique_ptr<DiagnosticHandler> Before;
  unsigned &Stale;
  std::string &Error;

  ProfileDiagnostics(std::unique_ptr<DiagnosticHandler> Before, unsigned &Stale, std::string &Error)
      : Before(std::move(Before)), Stale(Stale), Error(Error) {}

  bool handleDiagnostics(const DiagnosticInfo &DI) override {
    if (DI.getKind() != DK_PGOProfile)
      return Before->handleDiagnostics(DI);
    if (DI.getSeverity() != DS_Error) {
      ++Stale;
    } else if (Error.empty()) {
      raw_string_ostream OS(Error);
      DiagnosticPrinterRawOStream Printer(OS);
      DI.print(Printer);
    }
    return true;
  }
  bool isAnalysisRemarkEnabled(StringRef P) const override { return Before->isAnalysisRemarkEnabled(P); }
  bool isMissedOptRemarkEnabled(StringRef P) const override { return Before->isMissedOptRemarkEnabled(P); }
  bool isPassedOptRemarkEnabled(StringRef P) const override { return Before->isPassedOptRemarkEnabled(P); }
  bool isAnyRemarkEnabled() const override { return Before->isAnyRemarkEnabled(); }
};

char *text(const std::string &S) { return LLVMCreateMessage(S.c_str()); }

} // namespace

// Runs `Passes`, with a profile if there is a `Path`: the file that the program will write its counters
// to if `Train`, and else a merged profile. Returns an error, for `LLVMDisposeMessage`, or null.
extern "C" char *pado_run_passes(LLVMModuleRef M, const char *Passes, LLVMTargetMachineRef TM,
                               const char *Path, bool Train, unsigned *Stale) {
  Module &Mod = *unwrap(M);
  PipelineTuningOptions PTO;
  PTO.LoopVectorization = PTO.SLPVectorization = PTO.LoopUnrolling = PTO.LoopInterleaving = true;
  // `default<O3>` and `lto<O3>` would each add the module flag for it, and one module may have only one.
  PTO.CallGraphProfile = !Path;
  // Counters are not atomic: those would stay in memory in every loop, and threads would fight for
  // them. Without it threads lose some counts, and only the proportions are of interest.
  std::optional<PGOOptions> PGO;
  if (Path)
    PGO.emplace(Path, "", "", "", Train ? PGOOptions::IRInstr : PGOOptions::IRUse);

  std::string Error;
  LLVMContext &Ctx = Mod.getContext();
  ProfileDiagnostics *Ours = nullptr;
  if (Path) {
    auto Handler = std::make_unique<ProfileDiagnostics>(Ctx.getDiagnosticHandler(), *Stale, Error);
    Ours = Handler.get();
    Ctx.setDiagnosticHandler(std::move(Handler));
  }
  {
    PassBuilder PB(reinterpret_cast<TargetMachine *>(TM), PTO, PGO);
    addBaseCases(PB);
    LoopAnalysisManager LAM;
    FunctionAnalysisManager FAM;
    CGSCCAnalysisManager CGAM;
    ModuleAnalysisManager MAM;
    PB.registerLoopAnalyses(LAM);
    PB.registerFunctionAnalyses(FAM);
    PB.registerCGSCCAnalyses(CGAM);
    PB.registerModuleAnalyses(MAM);
    PB.crossRegisterProxies(LAM, FAM, CGAM, MAM);
    ModulePassManager MPM;
    if (auto E = PB.parsePassPipeline(MPM, Passes))
      Error = toString(std::move(E));
    else
      MPM.run(Mod, MAM);
  }
  if (Ours) {
    std::unique_ptr<DiagnosticHandler> Before = std::move(Ours->Before);
    Ctx.setDiagnosticHandler(std::move(Before));
  }
  return Error.empty() ? nullptr : text(Error);
}

// Merges raw profiles into the file `Out`. `Bad` gets a message about files that cannot be read, or
// null: they are left out. Returns an error, or null.
extern "C" char *pado_merge_profiles(const char *const *Files, size_t Count, const char *Out, char **Bad) {
  InstrProfWriter Writer;
  std::string Problems;
  auto Problem = [&](const char *File, Error E) {
    Problems += (Problems.empty() ? "" : "; ") + std::string(File) + ": " + toString(std::move(E));
  };
  auto FS = vfs::getRealFileSystem();
  size_t Good = 0;
  for (size_t I = 0; I < Count; ++I) {
    auto Reader = InstrProfReader::create(Files[I], *FS);
    if (!Reader) {
      Problem(Files[I], Reader.takeError());
      continue;
    }
    if (Error E = Writer.mergeProfileKind((*Reader)->getProfileKind())) {
      Problem(Files[I], std::move(E));
      continue;
    }
    for (auto &Record : **Reader)
      // A counter that is too large stays at the largest value.
      Writer.addRecord(std::move(Record), [](Error E) { consumeError(std::move(E)); });
    if ((*Reader)->hasError()) {
      Problem(Files[I], (*Reader)->getError());
      continue;
    }
    ++Good;
  }
  *Bad = Problems.empty() ? nullptr : text(Problems);
  if (!Good)
    return text("no file could be read");
  std::error_code EC;
  raw_fd_ostream OS(Out, EC, sys::fs::OF_None);
  if (EC)
    return text(EC.message());
  if (Error E = Writer.write(OS))
    return text(toString(std::move(E)));
  OS.close();
  if (OS.has_error()) {
    std::string Message = OS.error().message();
    OS.clear_error();
    return text(Message);
  }
  return nullptr;
}

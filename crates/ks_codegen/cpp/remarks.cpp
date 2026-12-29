// For the KS compiler, which cannot give LLVM a function to call: keeps the remarks of the passes as lines of text.

#include <string>

#include "llvm-c/Core.h"

static void keep(LLVMDiagnosticInfoRef Info, void *To) {
  if (LLVMGetDiagInfoSeverity(Info) != LLVMDSRemark)
    return;
  char *Text = LLVMGetDiagInfoDescription(Info);
  for (const char *C = Text; *C; ++C)
    *static_cast<std::string *>(To) += *C == '\n' ? ' ' : *C;
  *static_cast<std::string *>(To) += '\n';
  LLVMDisposeMessage(Text);
}

extern "C" void *ks_keep_remarks(LLVMContextRef Context) {
  auto *To = new std::string;
  LLVMContextSetDiagnosticHandler(Context, keep, To);
  return To;
}

// Gives the lines, for `LLVMDisposeMessage`, and keeps no more.
extern "C" char *ks_take_remarks(LLVMContextRef Context, void *From) {
  LLVMContextSetDiagnosticHandler(Context, nullptr, nullptr);
  auto *Kept = static_cast<std::string *>(From);
  char *Text = LLVMCreateMessage(Kept->c_str());
  delete Kept;
  return Text;
}

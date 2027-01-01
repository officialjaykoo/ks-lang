// Embedded Clang C compiler (codegen only, no static analyzer) and AST/macro inspector
// for `[c]` package sources, C-vs-KS ABI checking, and `ksc bind FILE.h`.
// Compiled with `-DKS_CLANG` when clang static libraries are linked; otherwise provides stubs.

#ifdef KS_CLANG

#include "clang/AST/ASTConsumer.h"
#include "clang/AST/ASTContext.h"
#include "clang/AST/Attr.h"
#include "clang/AST/Decl.h"
#include "clang/AST/RawCommentList.h"
#include "clang/AST/RecordLayout.h"
#include "clang/AST/RecursiveASTVisitor.h"
#include "clang/Basic/Diagnostic.h"
#include "clang/Basic/DiagnosticOptions.h"
#include "clang/Basic/SourceManager.h"
#include "clang/CodeGen/CodeGenAction.h"
#include "clang/Driver/Compilation.h"
#include "clang/Driver/Driver.h"
#include "clang/Driver/Job.h"
#include "clang/Driver/Tool.h"
#include "clang/Frontend/CompilerInstance.h"
#include "clang/Frontend/CompilerInvocation.h"
#include "clang/Frontend/FrontendActions.h"
#include "clang/Frontend/TextDiagnosticPrinter.h"
#include "clang/Lex/MacroInfo.h"
#include "clang/Lex/Preprocessor.h"
#include "llvm/Support/TargetSelect.h"
#include "llvm/Support/VirtualFileSystem.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/TargetParser/Host.h"

// Stubs so `ksc` does not pull in Scalable Static Analysis.
namespace clang::ssaf {
void printAvailableTUSummaryExtractors(llvm::raw_ostream &) {}
void printAvailableFormats(llvm::raw_ostream &) {}
volatile int JSONFormatAnchorSource = 0;
volatile int AnalysisRegistryAnchorSource = 0;
volatile int CallGraphExtractorAnchorSource = 0;
volatile int CallGraphJSONFormatAnchorSource = 0;
volatile int PointerFlowAnalysisAnchorSource = 0;
volatile int PointerFlowExtractorAnchorSource = 0;
volatile int PointerFlowJSONFormatAnchorSource = 0;
volatile int TypeConstrainedPointersAnchorSource = 0;
volatile int SSAFSourceTransformationAnchorSource = 0;
volatile int UnsafeBufferUsageAnalysisAnchorSource = 0;
volatile int UnsafeBufferUsageExtractorAnchorSource = 0;
volatile int UnsafeBufferUsageJSONFormatAnchorSource = 0;
} // namespace clang::ssaf

#include <cstdio>
#include <cstring>
#include <memory>
#include <string>
#include <unordered_set>
#include <vector>

static void init_targets_once() {
  static bool done = false;
  if (done) return;
  done = true;
  LLVMInitializeX86TargetInfo();
  LLVMInitializeX86Target();
  LLVMInitializeX86TargetMC();
  LLVMInitializeX86AsmPrinter();
  LLVMInitializeX86AsmParser();
  LLVMInitializeAArch64TargetInfo();
  LLVMInitializeAArch64Target();
  LLVMInitializeAArch64TargetMC();
  LLVMInitializeAArch64AsmPrinter();
  LLVMInitializeAArch64AsmParser();
}

static bool build_cc1_args(const char *const *Args, size_t Count,
                           std::vector<std::string> &OutArgs,
                           clang::DiagnosticOptions &DiagOpts) {
  auto VFS = llvm::vfs::getRealFileSystem();
  auto *DiagClient = new clang::TextDiagnosticPrinter(llvm::errs(), DiagOpts);
  llvm::IntrusiveRefCntPtr<clang::DiagnosticIDs> DiagID(new clang::DiagnosticIDs());
  clang::DiagnosticsEngine Diags(DiagID, DiagOpts, DiagClient);

  std::string Triple = llvm::sys::getDefaultTargetTriple();
  for (size_t i = 0; i + 1 < Count; ++i) {
    if (std::strcmp(Args[i], "-target") == 0 || std::strcmp(Args[i], "--target") == 0) {
      Triple = Args[i + 1];
    }
  }

  clang::driver::Driver TheDriver(Args[0], Triple, Diags, "ksc clang", VFS);
  TheDriver.setCheckInputsExist(true);

  llvm::SmallVector<const char *, 64> DriverArgs;
  for (size_t i = 0; i < Count; ++i) DriverArgs.push_back(Args[i]);

  std::unique_ptr<clang::driver::Compilation> C(TheDriver.BuildCompilation(DriverArgs));
  if (!C || Diags.hasErrorOccurred()) return false;

  const clang::driver::Command *CC1Cmd = nullptr;
  for (const auto &Job : C->getJobs()) {
    if (const auto *Cmd = llvm::dyn_cast<clang::driver::Command>(&Job)) {
      if (std::strcmp(Cmd->getCreator().getName(), "clang") == 0) {
        CC1Cmd = Cmd;
        break;
      }
    }
  }
  if (!CC1Cmd) {
    llvm::errs() << "ksc cc: driver produced no clang cc1 job\n";
    return false;
  }
  OutArgs.clear();
  for (const char *A : CC1Cmd->getArguments()) OutArgs.emplace_back(A);
  return true;
}

extern "C" int ks_clang_cc(const char *const *Args, size_t Count) {
  if (Count < 2) {
    std::fputs("ksc cc: missing arguments\n", stderr);
    return 1;
  }
  init_targets_once();

  clang::DiagnosticOptions DiagOpts;
  std::vector<std::string> CC1Strings;
  if (!build_cc1_args(Args, Count, CC1Strings, DiagOpts)) return 1;

  std::vector<const char *> CC1Ptrs;
  CC1Ptrs.reserve(CC1Strings.size());
  for (const auto &S : CC1Strings) CC1Ptrs.push_back(S.c_str());

  auto Inv = std::make_shared<clang::CompilerInvocation>();
  clang::CompilerInstance Clang(Inv);
  Clang.createDiagnostics(new clang::TextDiagnosticPrinter(llvm::errs(), Clang.getDiagnosticOpts()));

  if (!clang::CompilerInvocation::CreateFromArgs(*Inv, CC1Ptrs, Clang.getDiagnostics())) {
    return 1;
  }

  bool EmitLLVM = false;
  bool EmitBC = false;
  for (size_t i = 0; i < Count; ++i) {
    if (std::strcmp(Args[i], "-emit-llvm") == 0) EmitLLVM = true;
    if (std::strcmp(Args[i], "-c") == 0) EmitBC = true;
  }
  bool HasDashS = false;
  for (size_t i = 0; i < Count; ++i) {
    if (std::strcmp(Args[i], "-S") == 0) HasDashS = true;
  }

  std::unique_ptr<clang::FrontendAction> Act;
  if (EmitLLVM && HasDashS) {
    Act = std::make_unique<clang::EmitLLVMAction>();
  } else if (EmitLLVM && EmitBC) {
    Act = std::make_unique<clang::EmitBCAction>();
  } else {
    Act = std::make_unique<clang::EmitObjAction>();
  }
  return Clang.ExecuteAction(*Act) ? 0 : 1;
}

// --- AST + Macro Inspector (for Part 2 ABI check & Part 3 `ksc bind`) ---

static std::string escape_field(llvm::StringRef S) {
  std::string Out;
  Out.reserve(S.size());
  for (char c : S) {
    if (c == '\n') Out += "\\n";
    else if (c == '\r') continue;
    else if (c == '\t') Out += " ";
    else Out.push_back(c);
  }
  return Out;
}

static std::string get_doc(clang::ASTContext &Ctx, const clang::Decl *D) {
  const clang::RawComment *RC = Ctx.getRawCommentNoCache(D);
  if (!RC) return "";
  return escape_field(RC->getRawText(Ctx.getSourceManager()));
}

static std::string type_desc(clang::ASTContext &Ctx, clang::QualType QT, int Depth = 0) {
  if (Depth > 12) return "ptr:void";
  QT = QT.getLocalUnqualifiedType();
  // Preserve typedef names for size_t / ssize_t / va_list / stdint / named structs.
  if (const auto *TDT = llvm::dyn_cast<clang::TypedefType>(QT.getTypePtr())) {
    llvm::StringRef N = TDT->getDecl()->getName();
    if (N == "va_list" || N == "__builtin_va_list" || N == "__gnuc_va_list") return "unsupported:va_list";
    if (N == "size_t") return "usize";
    if (N == "ssize_t" || N == "ptrdiff_t") return "isize";
    if (N == "int8_t") return "i8";
    if (N == "uint8_t") return "u8";
    if (N == "int16_t") return "i16";
    if (N == "uint16_t") return "u16";
    if (N == "int32_t") return "i32";
    if (N == "uint32_t") return "u32";
    if (N == "int64_t") return "i64";
    if (N == "uint64_t") return "u64";
    // If typedef aliases an anonymous or named RecordDecl, use the typedef name!
    clang::QualType Canon = QT.getCanonicalType();
    if (const auto *RT = llvm::dyn_cast<clang::RecordType>(Canon.getTypePtr())) {
      const clang::RecordDecl *RD = RT->getDecl();
      if (RD->getName().empty()) {
        return (RD->isUnion() ? "union:" : "struct:") + N.str();
      }
    }
    if (const auto *ET = llvm::dyn_cast<clang::EnumType>(Canon.getTypePtr())) {
      const clang::EnumDecl *ED = ET->getDecl();
      if (ED->getName().empty()) {
        return "enum:" + N.str() + ":" + type_desc(Ctx, ED->getIntegerType(), Depth + 1);
      }
    }
  }

  clang::QualType Desug = QT.getCanonicalType().getUnqualifiedType();
  const clang::Type *T = Desug.getTypePtr();

  if (const auto *BT = llvm::dyn_cast<clang::BuiltinType>(T)) {
    switch (BT->getKind()) {
      case clang::BuiltinType::Void: return "void";
      case clang::BuiltinType::Bool: return "bool";
      case clang::BuiltinType::Char_S:
      case clang::BuiltinType::Char_U: return "c_char";
      case clang::BuiltinType::SChar: return "i8";
      case clang::BuiltinType::UChar: return "u8";
      case clang::BuiltinType::Short: return "i16";
      case clang::BuiltinType::UShort: return "u16";
      case clang::BuiltinType::Int: return "i32";
      case clang::BuiltinType::UInt: return "u32";
      case clang::BuiltinType::Long: return "c_long";
      case clang::BuiltinType::ULong: return "c_ulong";
      case clang::BuiltinType::LongLong: return "i64";
      case clang::BuiltinType::ULongLong: return "u64";
      case clang::BuiltinType::Float: return "f32";
      case clang::BuiltinType::Double: return "f64";
      default: return "unsupported:" + Desug.getAsString();
    }
  }
  if (const auto *PT = llvm::dyn_cast<clang::PointerType>(T)) {
    clang::QualType Pointee = PT->getPointeeType().getCanonicalType().getUnqualifiedType();
    if (const auto *FT = llvm::dyn_cast<clang::FunctionProtoType>(Pointee.getTypePtr())) {
      std::string S = "fn:";
      S += FT->isVariadic() ? "1:" : "0:";
      S += type_desc(Ctx, FT->getReturnType(), Depth + 1);
      S += "(";
      for (unsigned i = 0; i < FT->getNumParams(); ++i) {
        if (i > 0) S += ",";
        S += type_desc(Ctx, FT->getParamType(i), Depth + 1);
      }
      S += ")";
      return S;
    }
    if (llvm::isa<clang::FunctionNoProtoType>(Pointee.getTypePtr())) {
      return "ptr:void";
    }
    return "ptr:" + type_desc(Ctx, PT->getPointeeType(), Depth + 1);
  }
  if (const auto *AT = llvm::dyn_cast<clang::ConstantArrayType>(T)) {
    return "arr:" + std::to_string(AT->getZExtSize()) + ":" + type_desc(Ctx, AT->getElementType(), Depth + 1);
  }
  if (const auto *IAT = llvm::dyn_cast<clang::IncompleteArrayType>(T)) {
    return "ptr:" + type_desc(Ctx, IAT->getElementType(), Depth + 1);
  }
  if (const auto *RT = llvm::dyn_cast<clang::RecordType>(T)) {
    const clang::RecordDecl *RD = RT->getDecl();
    std::string Name = RD->getNameAsString();
    if (Name.empty()) {
      if (const auto *TD = RD->getTypedefNameForAnonDecl()) Name = TD->getNameAsString();
    }
    if (Name.empty()) return "unsupported:anon_record";
    return (RD->isUnion() ? "union:" : "struct:") + Name;
  }
  if (const auto *ET = llvm::dyn_cast<clang::EnumType>(T)) {
    const clang::EnumDecl *ED = ET->getDecl();
    std::string Name = ED->getNameAsString();
    if (Name.empty()) {
      if (const auto *TD = ED->getTypedefNameForAnonDecl()) Name = TD->getNameAsString();
    }
    return "enum:" + Name + ":" + type_desc(Ctx, ED->getIntegerType(), Depth + 1);
  }
  return "unsupported:" + Desug.getAsString();
}

static bool is_ret_nonnull(const clang::FunctionDecl *FD) {
  if (FD->hasAttr<clang::ReturnsNonNullAttr>()) return true;
  clang::QualType RT = FD->getReturnType();
  if (auto Null = RT->getNullability()) {
    if (*Null == clang::NullabilityKind::NonNull) return true;
  }
  return false;
}

class KsInspectConsumer : public clang::ASTConsumer {
  clang::ASTContext &Ctx;
  clang::Preprocessor &PP;
  std::unordered_set<std::string> EmittedRecords;
  std::unordered_set<std::string> EmittedOpaque;
  std::unordered_set<std::string> EmittedFns;

  void emit_record(const clang::RecordDecl *RD, const std::string &Name, bool InMain) {
    if (Name.empty()) return;
    if (!RD->isCompleteDefinition()) {
      if (EmittedRecords.count(Name) || EmittedOpaque.count(Name)) return;
      EmittedOpaque.insert(Name);
      llvm::outs() << "OPAQUE\t" << Name << "\t" << (InMain ? "1" : "0") << "\t" << get_doc(Ctx, RD) << "\n";
      return;
    }
    if (!EmittedRecords.insert(Name).second) return;
    const clang::ASTRecordLayout &Lay = Ctx.getASTRecordLayout(RD);
    bool HasBitfield = false;
    for (const clang::FieldDecl *F : RD->fields()) {
      if (F->isBitField()) HasBitfield = true;
    }
    llvm::outs() << "STRUCT\t" << Name << "\t" << (RD->isUnion() ? "1" : "0")
                 << "\t" << Lay.getSize().getQuantity()
                 << "\t" << Lay.getAlignment().getQuantity()
                 << "\t" << (InMain ? "1" : "0")
                 << "\t" << (HasBitfield ? "1" : "0")
                 << "\t" << get_doc(Ctx, RD) << "\n";
    unsigned Idx = 0;
    for (const clang::FieldDecl *F : RD->fields()) {
      if (F->isBitField()) {
        auto Loc = Ctx.getSourceManager().getPresumedLineNumber(F->getLocation());
        llvm::outs() << "SKIP\t" << Loc << "\tbitfield\t" << Name << "." << F->getNameAsString() << "\tbit fields are not supported\n";
        ++Idx;
        continue;
      }
      uint64_t OffBits = Lay.getFieldOffset(Idx);
      uint64_t SizeBytes = Ctx.getTypeSizeInChars(F->getType()).getQuantity();
      std::string FName = F->getNameAsString();
      if (FName.empty()) FName = "_anon_" + std::to_string(Idx);
      llvm::outs() << "FIELD\t" << Name << "\t" << FName
                   << "\t" << (OffBits / 8)
                   << "\t" << SizeBytes
                   << "\t" << type_desc(Ctx, F->getType()) << "\n";
      ++Idx;
    }
  }

public:
  KsInspectConsumer(clang::ASTContext &C, clang::Preprocessor &P) : Ctx(C), PP(P) {}

  void HandleTranslationUnit(clang::ASTContext &Context) override {
    const clang::SourceManager &SM = Context.getSourceManager();
    for (const clang::Decl *D : Context.getTranslationUnitDecl()->decls()) {
      clang::SourceLocation ExpLoc = SM.getExpansionLoc(D->getLocation());
      bool InMain = ExpLoc.isValid() && !SM.isWrittenInBuiltinFile(ExpLoc) && !SM.isWrittenInCommandLineFile(ExpLoc) && SM.isWrittenInMainFile(ExpLoc);
      if (const auto *TD = llvm::dyn_cast<clang::TypedefDecl>(D)) {
        clang::QualType UT = TD->getUnderlyingType().getCanonicalType().getUnqualifiedType();
        if (const auto *RT = llvm::dyn_cast<clang::RecordType>(UT.getTypePtr())) {
          const clang::RecordDecl *RD = RT->getDecl();
          const clang::RecordDecl *Def = RD->getDefinition();
          std::string Name = RD->getNameAsString();
          if (Name.empty()) Name = TD->getNameAsString();
          emit_record(Def ? Def : RD, Name, InMain);
        } else if (const auto *ET = llvm::dyn_cast<clang::EnumType>(UT.getTypePtr())) {
          const clang::EnumDecl *ED = ET->getDecl();
          if (ED->isCompleteDefinition() && ED->getName().empty()) {
            std::string Name = TD->getNameAsString();
            llvm::outs() << "ENUM\t" << Name << "\t" << type_desc(Ctx, ED->getIntegerType())
                         << "\t" << (InMain ? "1" : "0") << "\t" << get_doc(Ctx, TD) << "\n";
            for (const clang::EnumConstantDecl *EC : ED->enumerators()) {
              llvm::outs() << "ENUM_VAL\t" << Name << "\t" << EC->getNameAsString()
                           << "\t" << EC->getInitVal().getSExtValue() << "\n";
            }
          }
        }
      } else if (const auto *RD = llvm::dyn_cast<clang::RecordDecl>(D)) {
        std::string Name = RD->getNameAsString();
        if (!Name.empty()) {
          const clang::RecordDecl *Def = RD->getDefinition();
          emit_record(Def ? Def : RD, Name, InMain);
        }
      } else if (const auto *ED = llvm::dyn_cast<clang::EnumDecl>(D)) {
        if (ED->isCompleteDefinition() && !ED->getName().empty()) {
          std::string Name = ED->getNameAsString();
          llvm::outs() << "ENUM\t" << Name << "\t" << type_desc(Ctx, ED->getIntegerType())
                       << "\t" << (InMain ? "1" : "0") << "\t" << get_doc(Ctx, ED) << "\n";
          for (const clang::EnumConstantDecl *EC : ED->enumerators()) {
            llvm::outs() << "ENUM_VAL\t" << Name << "\t" << EC->getNameAsString()
                         << "\t" << EC->getInitVal().getSExtValue() << "\n";
          }
        } else if (ED->isCompleteDefinition() && ED->getName().empty() && InMain) {
          for (const clang::EnumConstantDecl *EC : ED->enumerators()) {
            llvm::outs() << "MACRO_INT\t" << EC->getNameAsString() << "\t" << EC->getInitVal().getSExtValue() << "\n";
          }
        }
      } else if (const auto *FD = llvm::dyn_cast<clang::FunctionDecl>(D)) {
        if (FD->getStorageClass() == clang::SC_Static) continue;
        std::string Name = FD->getNameAsString();
        if (Name.empty()) continue;
        bool IsDef = FD->isThisDeclarationADefinition();
        // Prefer definitions over forward declarations, or emit first in-main declaration.
        std::string Key = Name + (IsDef ? "#def" : "#decl");
        if (!EmittedFns.insert(Key).second) continue;
        llvm::outs() << "FN\t" << Name
                     << "\t" << (FD->isVariadic() ? "1" : "0")
                     << "\t" << (IsDef ? "1" : "0")
                     << "\t" << (InMain ? "1" : "0")
                     << "\t" << (is_ret_nonnull(FD) ? "1" : "0")
                     << "\t" << type_desc(Ctx, FD->getReturnType())
                     << "\t" << get_doc(Ctx, FD) << "\n";
        for (unsigned i = 0; i < FD->getNumParams(); ++i) {
          const clang::ParmVarDecl *P = FD->getParamDecl(i);
          std::string PName = P->getNameAsString();
          if (PName.empty()) PName = "arg" + std::to_string(i);
          llvm::outs() << "PARAM\t" << Name << "\t" << PName << "\t" << type_desc(Ctx, P->getType()) << "\n";
        }
      } else if (const auto *VD = llvm::dyn_cast<clang::VarDecl>(D)) {
        if (!InMain) continue;
        if (VD->getStorageClass() == clang::SC_Static) continue;
        std::string Name = VD->getNameAsString();
        if (Name.empty()) continue;
        llvm::outs() << "GLOBAL\t" << Name << "\t1\t" << type_desc(Ctx, VD->getType()) << "\t" << get_doc(Ctx, VD) << "\n";
      }
    }

    // Inspect macros defined in the main file only.
    for (const auto &M : PP.macros(false)) {
      const clang::IdentifierInfo *II = M.first;
      const clang::MacroDirective *MD = M.second.getLatest();
      if (!MD) continue;
      const clang::MacroInfo *MI = MD->getMacroInfo();
      if (!MI || MI->isBuiltinMacro()) continue;
      clang::SourceLocation Loc = SM.getExpansionLoc(MI->getDefinitionLoc());
      if (!Loc.isValid() || SM.isWrittenInBuiltinFile(Loc) || SM.isWrittenInCommandLineFile(Loc) || !SM.isWrittenInMainFile(Loc)) continue;
      std::string Name = II->getName().str();
      unsigned Line = SM.getPresumedLineNumber(Loc);
      if (MI->isFunctionLike()) {
        llvm::outs() << "SKIP\t" << Line << "\tmacro_fn\t" << Name << "\tfunction-like macro\n";
        continue;
      }
      if (MI->getNumTokens() == 0) continue; // include guard or empty marker
      // Check simple integer literal (optional unary +/- or parens) or string literal.
      auto Toks = MI->tokens();
      size_t s = 0, e = Toks.size();
      while (s + 1 < e && Toks[s].is(clang::tok::l_paren) && Toks[e - 1].is(clang::tok::r_paren)) {
        ++s; --e;
      }
      if (s + 1 == e && Toks[s].is(clang::tok::string_literal)) {
        std::string Raw = PP.getSpelling(Toks[s]);
        if (Raw.size() >= 2 && Raw.front() == '"' && Raw.back() == '"') {
          llvm::outs() << "MACRO_STR\t" << Name << "\t" << escape_field(Raw.substr(1, Raw.size() - 2)) << "\n";
          continue;
        }
      }
      bool Neg = false;
      if (s + 1 < e && Toks[s].is(clang::tok::minus)) { Neg = true; ++s; }
      else if (s + 1 < e && Toks[s].is(clang::tok::plus)) { ++s; }
      if (s + 1 == e && Toks[s].is(clang::tok::numeric_constant)) {
        std::string Raw = PP.getSpelling(Toks[s]);
        // Strip integer suffixes (u, U, l, L).
        while (!Raw.empty() && (Raw.back() == 'u' || Raw.back() == 'U' || Raw.back() == 'l' || Raw.back() == 'L')) {
          Raw.pop_back();
        }
        try {
          size_t Pos = 0;
          long long Val = std::stoll(Raw, &Pos, 0);
          if (Pos == Raw.size()) {
            if (Neg) Val = -Val;
            llvm::outs() << "MACRO_INT\t" << Name << "\t" << Val << "\n";
            continue;
          }
        } catch (...) {}
      }
      // Any other non-empty object-like macro: list as untranslated unless it is a pure linkage keyword.
      std::string Spelled;
      for (const auto &Tk : Toks) {
        if (!Spelled.empty()) Spelled += " ";
        Spelled += PP.getSpelling(Tk);
      }
      if (Spelled != "extern" && Spelled.rfind("__declspec", 0) != 0 && Spelled.rfind("__attribute__", 0) != 0) {
        llvm::outs() << "SKIP\t" << Line << "\tmacro_expr\t" << Name << "\tmacro expression: " << escape_field(Spelled) << "\n";
      }
    }
    llvm::outs().flush();
  }
};

class KsInspectAction : public clang::ASTFrontendAction {
public:
  std::unique_ptr<clang::ASTConsumer> CreateASTConsumer(clang::CompilerInstance &CI, llvm::StringRef) override {
    return std::make_unique<KsInspectConsumer>(CI.getASTContext(), CI.getPreprocessor());
  }
};

extern "C" int ks_clang_inspect(const char *const *Args, size_t Count) {
  if (Count < 2) {
    std::fputs("ksc cc-inspect: missing arguments\n", stderr);
    return 1;
  }
  init_targets_once();

  clang::DiagnosticOptions DiagOpts;
  std::vector<std::string> CC1Strings;
  if (!build_cc1_args(Args, Count, CC1Strings, DiagOpts)) return 1;

  std::vector<const char *> CC1Ptrs;
  CC1Ptrs.reserve(CC1Strings.size());
  for (const auto &S : CC1Strings) CC1Ptrs.push_back(S.c_str());

  auto Inv = std::make_shared<clang::CompilerInvocation>();
  clang::CompilerInstance Clang(Inv);
  Clang.createDiagnostics(new clang::TextDiagnosticPrinter(llvm::errs(), Clang.getDiagnosticOpts()));

  if (!clang::CompilerInvocation::CreateFromArgs(*Inv, CC1Ptrs, Clang.getDiagnostics())) {
    return 1;
  }

  KsInspectAction Act;
  return Clang.ExecuteAction(Act) ? 0 : 1;
}

#else

#include <cstddef>
#include <cstdio>

extern "C" int ks_clang_cc(const char *const *, size_t) {
  std::fputs("this `ksc` has no embedded clang C compiler\n", stderr);
  return 1;
}

extern "C" int ks_clang_inspect(const char *const *, size_t) {
  std::fputs("this `ksc` has no embedded clang AST inspector\n", stderr);
  return 1;
}

#endif

// Embedded Clang C compiler (codegen only, no static analyzer) and AST/macro inspector
// for `[c]` package sources, C-vs-Pado ABI checking, and `pado bind FILE.h`.
// Compiled with `-DPADO_CLANG` when clang static libraries are linked; otherwise provides stubs.

#ifdef PADO_CLANG

#include "clang/AST/ASTConsumer.h"
#include "clang/AST/ASTContext.h"
#include "clang/AST/Attr.h"
#include "clang/AST/Decl.h"
#include "clang/AST/Expr.h"
#include "clang/AST/RawCommentList.h"
#include "clang/AST/RecordLayout.h"
#include "clang/AST/RecursiveASTVisitor.h"
#include "clang/AST/Stmt.h"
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
#include "clang/Lex/PreprocessorOptions.h"
#include "llvm/Support/MemoryBuffer.h"
#include "llvm/Support/TargetSelect.h"
#include "llvm/Support/VirtualFileSystem.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/TargetParser/Host.h"

// Stubs so `pado` does not pull in Scalable Static Analysis.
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

#include <cmath>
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

  clang::driver::Driver TheDriver(Args[0], Triple, Diags, "pado clang", VFS);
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
    llvm::errs() << "pado cc: driver produced no clang cc1 job\n";
    return false;
  }
  OutArgs.clear();
  for (const char *A : CC1Cmd->getArguments()) OutArgs.emplace_back(A);
  return true;
}

extern "C" int pado_clang_cc(const char *const *Args, size_t Count) {
  if (Count < 2) {
    std::fputs("pado cc: missing arguments\n", stderr);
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

// --- AST + Macro Inspector (for Part 2 ABI check & Part 3 `pado bind`) ---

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

using AnonMap = std::unordered_map<const clang::RecordDecl *, std::string>;

static bool is_library_loc(const clang::SourceManager &SM, clang::SourceLocation Loc) {
  Loc = SM.getExpansionLoc(Loc);
  if (!Loc.isValid() || SM.isWrittenInBuiltinFile(Loc) || SM.isWrittenInCommandLineFile(Loc)) return false;
  if (SM.isInSystemHeader(Loc)) return false;
  return true;
}

static std::string type_desc(clang::ASTContext &Ctx, clang::QualType QT, int Depth = 0, const AnonMap *Anons = nullptr) {
  if (Depth > 12) return "ptr:void";
  // Desugar outer typedefs/attributes one step at a time so nested typedefs behind pointers,
  // arrays, and function pointers (e.g. `size_t *`, `uint64_t *`) keep their portable names.
  for (int Steps = 0; Steps < 32; ++Steps) {
    QT = QT.getLocalUnqualifiedType();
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
          return "enum:" + N.str() + ":" + type_desc(Ctx, ED->getIntegerType(), Depth + 1, Anons);
        }
      }
    }
    // On x86-64 Linux `va_list` is an array, which a parameter turns into a pointer.
    if (const auto *DT = llvm::dyn_cast<clang::DecayedType>(QT.getTypePtr())) {
      if (type_desc(Ctx, DT->getOriginalType(), Depth + 1, Anons) == "unsupported:va_list") return "unsupported:va_list";
    }
    const clang::Type *Cur = QT.getTypePtr();
    if (llvm::isa<clang::BuiltinType>(Cur) || llvm::isa<clang::PointerType>(Cur) ||
        llvm::isa<clang::ConstantArrayType>(Cur) || llvm::isa<clang::IncompleteArrayType>(Cur) ||
        llvm::isa<clang::RecordType>(Cur) || llvm::isa<clang::EnumType>(Cur) ||
        llvm::isa<clang::FunctionProtoType>(Cur) || llvm::isa<clang::FunctionNoProtoType>(Cur)) {
      break;
    }
    clang::QualType Next = QT.getSingleStepDesugaredType(Ctx);
    if (Next == QT) break;
    QT = Next;
  }

  const clang::Type *T = QT.getTypePtr();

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
      default: return "unsupported:" + QT.getCanonicalType().getAsString();
    }
  }
  if (const auto *PT = llvm::dyn_cast<clang::PointerType>(T)) {
    clang::QualType RawPointee = PT->getPointeeType();
    // Unwrap outer sugar only to check for function pointer without erasing parameter/return typedefs.
    clang::QualType CheckP = RawPointee.getLocalUnqualifiedType();
    for (int s = 0; s < 16; ++s) {
      if (llvm::isa<clang::FunctionProtoType>(CheckP.getTypePtr()) ||
          llvm::isa<clang::FunctionNoProtoType>(CheckP.getTypePtr())) break;
      clang::QualType Next = CheckP.getSingleStepDesugaredType(Ctx).getLocalUnqualifiedType();
      if (Next == CheckP) break;
      CheckP = Next;
    }
    if (const auto *FT = llvm::dyn_cast<clang::FunctionProtoType>(CheckP.getTypePtr())) {
      std::string S = "fn:";
      S += FT->isVariadic() ? "1:" : "0:";
      S += type_desc(Ctx, FT->getReturnType(), Depth + 1, Anons);
      S += "(";
      for (unsigned i = 0; i < FT->getNumParams(); ++i) {
        if (i > 0) S += ",";
        S += type_desc(Ctx, FT->getParamType(i), Depth + 1, Anons);
      }
      S += ")";
      return S;
    }
    if (llvm::isa<clang::FunctionNoProtoType>(CheckP.getTypePtr())) {
      return "ptr:void";
    }
    return "ptr:" + type_desc(Ctx, RawPointee, Depth + 1, Anons);
  }
  if (const auto *AT = llvm::dyn_cast<clang::ConstantArrayType>(T)) {
    return "arr:" + std::to_string(AT->getZExtSize()) + ":" + type_desc(Ctx, AT->getElementType(), Depth + 1, Anons);
  }
  if (const auto *IAT = llvm::dyn_cast<clang::IncompleteArrayType>(T)) {
    return "ptr:" + type_desc(Ctx, IAT->getElementType(), Depth + 1, Anons);
  }
  if (const auto *RT = llvm::dyn_cast<clang::RecordType>(T)) {
    const clang::RecordDecl *RD = RT->getDecl();
    std::string Name = RD->getNameAsString();
    if (Name.empty()) {
      if (const auto *TD = RD->getTypedefNameForAnonDecl()) Name = TD->getNameAsString();
    }
    if (Name.empty() && Anons) {
      auto It = Anons->find(RD->getDefinition() ? RD->getDefinition() : RD);
      if (It != Anons->end()) Name = It->second;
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
    return "enum:" + Name + ":" + type_desc(Ctx, ED->getIntegerType(), Depth + 1, Anons);
  }
  return "unsupported:" + QT.getCanonicalType().getAsString();
}

static bool is_ret_nonnull(const clang::FunctionDecl *FD) {
  if (FD->hasAttr<clang::ReturnsNonNullAttr>()) return true;
  clang::QualType RT = FD->getReturnType();
  if (auto Null = RT->getNullability()) {
    if (*Null == clang::NullabilityKind::NonNull) return true;
  }
  return false;
}

struct CandMacro {
  std::string Name;
  unsigned Line;
  std::string Spelled;
};

class PadoInspectConsumer : public clang::ASTConsumer {
  clang::ASTContext &Ctx;
  clang::Preprocessor &PP;
  std::vector<CandMacro> &Cands;
  llvm::raw_ostream &Out;
  std::unordered_set<std::string> EmittedRecords;
  std::unordered_set<std::string> EmittedOpaque;
  std::unordered_set<std::string> EmittedFns;
  AnonMap Anons;

  void collect_anon_in_type(clang::QualType QT, const std::string &ParentName, unsigned FieldIdx, bool InLib) {
    clang::QualType Desug = QT.getCanonicalType().getUnqualifiedType();
    if (const auto *AT = llvm::dyn_cast<clang::ConstantArrayType>(Desug.getTypePtr())) {
      collect_anon_in_type(AT->getElementType(), ParentName, FieldIdx, InLib);
      return;
    }
    if (const auto *PT = llvm::dyn_cast<clang::PointerType>(Desug.getTypePtr())) {
      collect_anon_in_type(PT->getPointeeType(), ParentName, FieldIdx, InLib);
      return;
    }
    if (const auto *RT = llvm::dyn_cast<clang::RecordType>(Desug.getTypePtr())) {
      const clang::RecordDecl *Sub = RT->getDecl();
      if (Sub->getName().empty() && !Sub->getTypedefNameForAnonDecl()) {
        const clang::RecordDecl *Def = Sub->getDefinition() ? Sub->getDefinition() : Sub;
        if (Anons.find(Def) == Anons.end()) {
          std::string AName = ParentName + "__anon_" + std::to_string(FieldIdx);
          Anons[Def] = AName;
          emit_record(Def, AName, InLib);
        }
      }
    }
  }

  void emit_record(const clang::RecordDecl *RD, const std::string &Name, bool InMain) {
    if (Name.empty()) return;
    if (!RD->isCompleteDefinition()) {
      if (EmittedRecords.count(Name) || EmittedOpaque.count(Name)) return;
      EmittedOpaque.insert(Name);
      Out << "OPAQUE\t" << Name << "\t" << (InMain ? "1" : "0") << "\t" << get_doc(Ctx, RD) << "\n";
      return;
    }
    if (!EmittedRecords.insert(Name).second) return;
    // First emit any anonymous inner structs/unions so they have generated names before the outer struct.
    unsigned PreIdx = 0;
    for (const clang::FieldDecl *F : RD->fields()) {
      collect_anon_in_type(F->getType(), Name, PreIdx, InMain);
      ++PreIdx;
    }
    const clang::ASTRecordLayout &Lay = Ctx.getASTRecordLayout(RD);
    bool HasBitfield = false;
    bool HasFlex = false;
    bool IsPacked = RD->hasAttr<clang::PackedAttr>();
    for (const clang::FieldDecl *F : RD->fields()) {
      if (F->isBitField()) HasBitfield = true;
      if (llvm::isa<clang::IncompleteArrayType>(F->getType().getCanonicalType().getTypePtr())) HasFlex = true;
      if (F->hasAttr<clang::PackedAttr>()) IsPacked = true;
    }
    bool Special = HasBitfield || HasFlex || IsPacked;
    Out << "STRUCT\t" << Name << "\t" << (RD->isUnion() ? "1" : "0")
                 << "\t" << Lay.getSize().getQuantity()
                 << "\t" << Lay.getAlignment().getQuantity()
                 << "\t" << (InMain ? "1" : "0")
                 << "\t" << (Special ? "1" : "0")
                 << "\t" << get_doc(Ctx, RD) << "\n";
    unsigned Idx = 0;
    for (const clang::FieldDecl *F : RD->fields()) {
      if (F->isBitField()) {
        auto Loc = Ctx.getSourceManager().getPresumedLineNumber(F->getLocation());
        Out << "SKIP\t" << Loc << "\tbitfield\t" << Name << "." << F->getNameAsString() << "\tbit fields are not supported\n";
        ++Idx;
        continue;
      }
      if (llvm::isa<clang::IncompleteArrayType>(F->getType().getCanonicalType().getTypePtr())) {
        auto Loc = Ctx.getSourceManager().getPresumedLineNumber(F->getLocation());
        Out << "SKIP\t" << Loc << "\tflex_array\t" << Name << "." << F->getNameAsString() << "\tflexible array member\n";
        ++Idx;
        continue;
      }
      uint64_t OffBits = Lay.getFieldOffset(Idx);
      uint64_t SizeBytes = Ctx.getTypeSizeInChars(F->getType()).getQuantity();
      std::string FName = F->getNameAsString();
      if (FName.empty()) FName = "_anon_" + std::to_string(Idx);
      Out << "FIELD\t" << Name << "\t" << FName
                   << "\t" << (OffBits / 8)
                   << "\t" << SizeBytes
                   << "\t" << type_desc(Ctx, F->getType(), 0, &Anons) << "\n";
      ++Idx;
    }
  }

public:
  PadoInspectConsumer(clang::ASTContext &C, clang::Preprocessor &P, std::vector<CandMacro> &CM, llvm::raw_ostream &OS)
      : Ctx(C), PP(P), Cands(CM), Out(OS) {}

  void HandleTranslationUnit(clang::ASTContext &Context) override {
    const clang::SourceManager &SM = Context.getSourceManager();
    for (const clang::Decl *D : Context.getTranslationUnitDecl()->decls()) {
      bool InMain = is_library_loc(SM, D->getLocation());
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
            Out << "ENUM\t" << Name << "\t" << type_desc(Ctx, ED->getIntegerType(), 0, &Anons)
                         << "\t" << (InMain ? "1" : "0") << "\t" << get_doc(Ctx, TD) << "\n";
            for (const clang::EnumConstantDecl *EC : ED->enumerators()) {
              llvm::SmallString<32> ValStr;
              EC->getInitVal().toString(ValStr, 10);
              Out << "ENUM_VAL\t" << Name << "\t" << EC->getNameAsString()
                           << "\t" << ValStr << "\n";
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
          Out << "ENUM\t" << Name << "\t" << type_desc(Ctx, ED->getIntegerType(), 0, &Anons)
                       << "\t" << (InMain ? "1" : "0") << "\t" << get_doc(Ctx, ED) << "\n";
          for (const clang::EnumConstantDecl *EC : ED->enumerators()) {
            llvm::SmallString<32> ValStr;
            EC->getInitVal().toString(ValStr, 10);
            Out << "ENUM_VAL\t" << Name << "\t" << EC->getNameAsString()
                         << "\t" << ValStr << "\n";
          }
        } else if (ED->isCompleteDefinition() && ED->getName().empty() && InMain) {
          std::string ITy = type_desc(Ctx, ED->getIntegerType(), 0, &Anons);
          for (const clang::EnumConstantDecl *EC : ED->enumerators()) {
            llvm::SmallString<32> ValStr;
            EC->getInitVal().toString(ValStr, 10);
            Out << "MACRO_TYPED_INT\t" << EC->getNameAsString() << "\t" << ITy << "\t" << ValStr << "\n";
          }
        }
      } else if (const auto *FD = llvm::dyn_cast<clang::FunctionDecl>(D)) {
        std::string Name = FD->getNameAsString();
        if (Name.empty()) continue;
        if (FD->getStorageClass() == clang::SC_Static) {
          if (InMain) {
            unsigned Line = SM.getPresumedLineNumber(SM.getExpansionLoc(FD->getLocation()));
            Out << "SKIP\t" << Line << "\tstatic_inline\t" << Name << "\tstatic inline function (no external symbol)\n";
          }
          continue;
        }
        bool IsDef = FD->isThisDeclarationADefinition();
        std::string Key = Name + (IsDef ? "#def" : "#decl");
        if (!EmittedFns.insert(Key).second) continue;
        Out << "FN\t" << Name
                     << "\t" << (FD->isVariadic() ? "1" : "0")
                     << "\t" << (IsDef ? "1" : "0")
                     << "\t" << (InMain ? "1" : "0")
                     << "\t" << (is_ret_nonnull(FD) ? "1" : "0")
                     << "\t" << type_desc(Ctx, FD->getReturnType(), 0, &Anons)
                     << "\t" << get_doc(Ctx, FD) << "\n";
        for (unsigned i = 0; i < FD->getNumParams(); ++i) {
          const clang::ParmVarDecl *P = FD->getParamDecl(i);
          std::string PName = P->getNameAsString();
          if (PName.empty()) PName = "arg" + std::to_string(i);
          Out << "PARAM\t" << Name << "\t" << PName << "\t" << type_desc(Ctx, P->getType(), 0, &Anons) << "\n";
        }
      } else if (const auto *VD = llvm::dyn_cast<clang::VarDecl>(D)) {
        if (!InMain) continue;
        if (VD->getStorageClass() == clang::SC_Static) continue;
        std::string Name = VD->getNameAsString();
        if (Name.empty()) continue;
        Out << "GLOBAL\t" << Name << "\t1\t" << type_desc(Ctx, VD->getType(), 0, &Anons) << "\t" << get_doc(Ctx, VD) << "\n";
      }
    }

    // Collect macros defined in library headers (main header + local/-I headers, not system headers).
    for (const auto &M : PP.macros(false)) {
      const clang::IdentifierInfo *II = M.first;
      const clang::MacroDirective *MD = M.second.getLatest();
      if (!MD) continue;
      const clang::MacroInfo *MI = MD->getMacroInfo();
      if (!MI || MI->isBuiltinMacro()) continue;
      clang::SourceLocation Loc = SM.getExpansionLoc(MI->getDefinitionLoc());
      if (!is_library_loc(SM, Loc)) continue;
      std::string Name = II->getName().str();
      unsigned Line = SM.getPresumedLineNumber(Loc);
      if (MI->isFunctionLike()) {
        Out << "SKIP\t" << Line << "\tmacro_fn\t" << Name << "\tfunction-like macro\n";
        continue;
      }
      if (MI->getNumTokens() == 0) continue; // include guard or empty marker
      std::string Spelled;
      for (const auto &Tk : MI->tokens()) {
        if (!Spelled.empty()) Spelled += " ";
        Spelled += PP.getSpelling(Tk);
      }
      if (Spelled == "extern" || Spelled.rfind("__declspec", 0) == 0 || Spelled.rfind("__attribute__", 0) == 0) {
        continue;
      }
      Cands.push_back(CandMacro{Name, Line, Spelled});
    }
    Out.flush();
  }
};

class PadoInspectAction : public clang::ASTFrontendAction {
  std::vector<CandMacro> &Cands;
  llvm::raw_ostream &Out;
public:
  PadoInspectAction(std::vector<CandMacro> &CM, llvm::raw_ostream &OS) : Cands(CM), Out(OS) {}
  std::unique_ptr<clang::ASTConsumer> CreateASTConsumer(clang::CompilerInstance &CI, llvm::StringRef) override {
    return std::make_unique<PadoInspectConsumer>(CI.getASTContext(), CI.getPreprocessor(), Cands, Out);
  }
};

// Pass 2: evaluate every candidate object-like macro with Clang's constant evaluator.
class PadoMacroEvalConsumer : public clang::ASTConsumer {
  const std::vector<CandMacro> &Cands;
  llvm::raw_ostream &Out;
public:
  PadoMacroEvalConsumer(const std::vector<CandMacro> &CM, llvm::raw_ostream &OS) : Cands(CM), Out(OS) {}

  void HandleTranslationUnit(clang::ASTContext &Ctx) override {
    std::vector<bool> Handled(Cands.size(), false);
    for (const clang::Decl *D : Ctx.getTranslationUnitDecl()->decls()) {
      const auto *FD = llvm::dyn_cast<clang::FunctionDecl>(D);
      if (!FD || !FD->hasBody()) continue;
      llvm::StringRef FN = FD->getName();
      constexpr llvm::StringRef MacroPrefix = "__pado_m_";
      if (!FN.starts_with(MacroPrefix)) continue;
      size_t Idx = 0;
      if (FN.drop_front(MacroPrefix.size()).getAsInteger(10, Idx) || Idx >= Cands.size()) continue;
      const auto *CS = llvm::dyn_cast<clang::CompoundStmt>(FD->getBody());
      if (!CS) continue;
      const clang::VarDecl *VD = nullptr;
      for (const clang::Stmt *S : CS->body()) {
        if (const auto *DS = llvm::dyn_cast<clang::DeclStmt>(S)) {
          if (DS->isSingleDecl()) VD = llvm::dyn_cast<clang::VarDecl>(DS->getSingleDecl());
          break;
        }
      }
      if (!VD || VD->isInvalidDecl() || !VD->getInit()) continue;
      const clang::Expr *Init = VD->getInit();
      const clang::Expr *Stripped = Init->IgnoreParenImpCasts();
      const std::string &Name = Cands[Idx].Name;

      if (const auto *SL = llvm::dyn_cast<clang::StringLiteral>(Stripped)) {
        Out << "MACRO_STR\t" << Name << "\t" << escape_field(SL->getBytes()) << "\n";
        Handled[Idx] = true;
        continue;
      }
      clang::Expr::EvalResult Res;
      if (Init->EvaluateAsConstantExpr(Res, Ctx)) {
        clang::QualType QT = VD->getType();
        if (Res.Val.isInt()) {
          llvm::SmallString<32> NumStr;
          Res.Val.getInt().toString(NumStr, 10);
          Out << "MACRO_TYPED_INT\t" << Name << "\t" << type_desc(Ctx, QT) << "\t" << NumStr << "\n";
          Handled[Idx] = true;
          continue;
        }
        if (Res.Val.isFloat()) {
          double Val = Res.Val.getFloat().convertToDouble();
          if (std::isfinite(Val)) {
            char Buf[64];
            std::snprintf(Buf, sizeof(Buf), "%.17g", Val);
            std::string S(Buf);
            if (S.find('.') == std::string::npos && S.find('e') == std::string::npos && S.find('E') == std::string::npos) {
              S += ".0";
            }
            Out << "MACRO_FLOAT\t" << Name << "\t" << type_desc(Ctx, QT) << "\t" << S << "\n";
            Handled[Idx] = true;
            continue;
          }
        }
        if (Res.Val.isLValue() && Res.Val.getLValueBase().isNull()) {
          uint64_t Addr = static_cast<uint64_t>(Res.Val.getLValueOffset().getQuantity());
          Out << "MACRO_PTR\t" << Name << "\t" << type_desc(Ctx, QT) << "\t" << Addr << "\n";
          Handled[Idx] = true;
          continue;
        }
      }
    }
    for (size_t i = 0; i < Cands.size(); ++i) {
      if (!Handled[i]) {
        Out << "SKIP\t" << Cands[i].Line << "\tmacro_expr\t" << Cands[i].Name
                     << "\tmacro expression: " << escape_field(Cands[i].Spelled) << "\n";
      }
    }
    Out.flush();
  }
};

class PadoMacroEvalAction : public clang::ASTFrontendAction {
  const std::vector<CandMacro> &Cands;
  llvm::raw_ostream &Out;
public:
  PadoMacroEvalAction(const std::vector<CandMacro> &CM, llvm::raw_ostream &OS) : Cands(CM), Out(OS) {}
  std::unique_ptr<clang::ASTConsumer> CreateASTConsumer(clang::CompilerInstance &, llvm::StringRef) override {
    return std::make_unique<PadoMacroEvalConsumer>(Cands, Out);
  }
};

extern "C" int pado_clang_inspect(const char *const *Args, size_t Count) {
  if (Count < 2) {
    std::fputs("pado cc-inspect: missing arguments\n", stderr);
    return 1;
  }
  init_targets_once();

  // Optional `--pado-out <path>` for thread-safe parallel inspection without stdout redirection.
  std::string OutPath;
  std::vector<const char *> Filtered;
  Filtered.reserve(Count);
  for (size_t i = 0; i < Count; ++i) {
    if (std::strcmp(Args[i], "--pado-out") == 0 && i + 1 < Count) {
      OutPath = Args[++i];
    } else {
      Filtered.push_back(Args[i]);
    }
  }

  std::unique_ptr<llvm::raw_fd_ostream> FileOS;
  llvm::raw_ostream *OutPtr = &llvm::outs();
  if (!OutPath.empty()) {
    std::error_code EC;
    FileOS = std::make_unique<llvm::raw_fd_ostream>(OutPath, EC);
    if (EC) {
      llvm::errs() << "pado cc-inspect: cannot open `" << OutPath << "`: " << EC.message() << "\n";
      return 1;
    }
    OutPtr = FileOS.get();
  }

  clang::DiagnosticOptions DiagOpts;
  std::vector<std::string> CC1Strings;
  if (!build_cc1_args(Filtered.data(), Filtered.size(), CC1Strings, DiagOpts)) return 1;

  std::vector<const char *> CC1Ptrs;
  CC1Ptrs.reserve(CC1Strings.size());
  for (const auto &S : CC1Strings) CC1Ptrs.push_back(S.c_str());

  auto Inv = std::make_shared<clang::CompilerInvocation>();
  clang::CompilerInstance Clang(Inv);
  Clang.createDiagnostics(new clang::TextDiagnosticPrinter(llvm::errs(), Clang.getDiagnosticOpts()));

  if (!clang::CompilerInvocation::CreateFromArgs(*Inv, CC1Ptrs, Clang.getDiagnostics())) {
    return 1;
  }

  std::vector<CandMacro> Cands;
  PadoInspectAction Act(Cands, *OutPtr);
  if (!Clang.ExecuteAction(Act)) return 1;

  // Pass 2: evaluate candidate object-like macros with Clang's constant evaluator.
  if (!Cands.empty() && !Inv->getFrontendOpts().Inputs.empty()) {
    std::string MainFile = Inv->getFrontendOpts().Inputs[0].getFile().str();
    if (auto OrigOrErr = llvm::MemoryBuffer::getFile(MainFile)) {
      std::string EvalSrc = (*OrigOrErr)->getBuffer().str();
      EvalSrc += "\n";
      for (size_t i = 0; i < Cands.size(); ++i) {
        EvalSrc += "#ifdef " + Cands[i].Name + "\n";
        EvalSrc += "static void __pado_m_" + std::to_string(i) + "(void) { __typeof__(" + Cands[i].Name + ") __pado_v = (" + Cands[i].Name + "); (void)__pado_v; }\n";
        EvalSrc += "#endif\n";
      }
      auto Inv2 = std::make_shared<clang::CompilerInvocation>();
      clang::CompilerInstance Clang2(Inv2);
      Clang2.createDiagnostics(new clang::IgnoringDiagConsumer());
      if (clang::CompilerInvocation::CreateFromArgs(*Inv2, CC1Ptrs, Clang2.getDiagnostics())) {
        Inv2->getDiagnosticOpts().ErrorLimit = 0;
        auto Buf = llvm::MemoryBuffer::getMemBufferCopy(EvalSrc, MainFile);
        Inv2->getPreprocessorOpts().addRemappedFile(MainFile, Buf.release());
        PadoMacroEvalAction Act2(Cands, *OutPtr);
        Clang2.ExecuteAction(Act2);
      }
    }
  }
  OutPtr->flush();
  return 0;
}

#else

#include <cstddef>
#include <cstdio>

extern "C" int pado_clang_cc(const char *const *, size_t) {
  std::fputs("this `pado` has no embedded clang C compiler\n", stderr);
  return 1;
}

extern "C" int pado_clang_inspect(const char *const *, size_t) {
  std::fputs("this `pado` has no embedded clang AST inspector\n", stderr);
  return 1;
}

#endif

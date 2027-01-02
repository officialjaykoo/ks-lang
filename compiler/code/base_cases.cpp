// LLVM never inlines a function into itself, so a recursive function is called once more for each leaf:
// more than half of all calls in a walk of a binary tree. This pass does the base case where the
// function calls itself:
//
//     fn f(x) { if base(x) { leaf } else { .. f(y) .. } }    ->    .. if base(y) { leaf } else { f(y) } ..
//
// The tests in front of the base case run once more in the call, so they may have no effect.
// To inline the whole function once is not the same: a recursion by two may still end in a call.
//
// The gain is that the work of the leaves joins the work around the calls. So the base case writes to
// memory, or its test reads some. Without that, one more branch costs more than a call: `fib` took 1.6
// times as long. And in a large function a call is a small part of the work: `fib` with a task for each
// step was 3.5% slower.

#include "base_cases.h"

#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/SetVector.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/Analysis/TargetTransformInfo.h"
#include "llvm/IR/CFG.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/InstIterator.h"
#include "llvm/IR/Instructions.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/Module.h"
#include "llvm/Transforms/Utils/Cloning.h"
#include "llvm/Transforms/Utils/Local.h"

#ifdef PADO_DEEP_STACK
// The compiler in Pado calls LLVM on threads of its own, and some passes of LLVM are recursive. So all its threads get 64 MiB, as in Rust: this is
// where the linker reads it.
asm(".section .drectve,\"yn\"\n.ascii \" -stack 67108864\"\n.text\n");
#endif

using namespace llvm;

namespace {

// How many instructions the function may have, the tests, the base case, and all copies in one function.
constexpr unsigned MaxFunction = 120;
constexpr unsigned MaxTests = 16;
constexpr unsigned MaxBase = 60;
constexpr unsigned MaxAdded = 250;

struct Shape {
  // The way through the tests ends with the edge from `Last` to `Rest`, where the recursion starts.
  BasicBlock *Last = nullptr;
  BasicBlock *Rest = nullptr;
  unsigned Size = 0;
};

unsigned sizeOf(const BasicBlock &B) {
  unsigned Size = 0;
  for (const Instruction &I : B)
    Size += !I.isDebugOrPseudoInst() && !isa<PHINode>(I);
  return Size;
}

// Whether to run the block twice is the same as to run it once, and as cheap.
bool isOnlyTest(const BasicBlock &B) {
  for (const Instruction &I : B)
    if (!I.isDebugOrPseudoInst() &&
        (I.mayHaveSideEffects() || I.isVolatile() || I.isAtomic() || (isa<CallBase>(I) && !isa<IntrinsicInst>(I))))
      return false;
  return isa<CondBrInst>(B.getTerminator()) || isa<SwitchInst>(B.getTerminator());
}

std::optional<Shape> shapeOf(Function &F, ArrayRef<CallInst *> Calls) {
  // The blocks from which the function may call itself.
  DenseSet<const BasicBlock *> Recursive;
  SmallVector<BasicBlock *> Work;
  for (CallInst *C : Calls)
    Work.push_back(C->getParent());
  while (!Work.empty()) {
    BasicBlock *B = Work.pop_back_val();
    if (Recursive.insert(B).second)
      append_range(Work, predecessors(B));
  }

  Shape S;
  SetVector<BasicBlock *> Base;
  bool Returns = false, HasWork = false;
  unsigned Tests = 0;
  DenseSet<const BasicBlock *> Seen;
  for (BasicBlock *B = &F.getEntryBlock(); Recursive.contains(B) && isOnlyTest(*B) && Seen.insert(B).second;) {
    Tests += sizeOf(*B);
    if (Tests > MaxTests)
      break;
    HasWork |= any_of(*B, [](const Instruction &I) { return isa<LoadInst>(I); });
    BasicBlock *Next = nullptr;
    unsigned Ways = 0;
    SetVector<BasicBlock *> Found = Base;
    for (BasicBlock *To : successors(B)) {
      if (!Recursive.contains(To))
        Found.insert(To);
      else if (To != Next)
        ++Ways, Next = To;
    }
    if (Ways != 1 || Found.size() == Base.size())
      break;
    // All that may run where no call follows.
    unsigned Size = Tests;
    bool HasReturn = false;
    for (unsigned I = 0; I < Found.size(); ++I) {
      Size += sizeOf(*Found[I]);
      HasReturn |= isa<ReturnInst>(Found[I]->getTerminator());
      // Not what stops the program.
      if (!isa<UnreachableInst>(Found[I]->getTerminator()))
        HasWork |= any_of(*Found[I], [](const Instruction &I) { return !I.isDebugOrPseudoInst() && I.mayWriteToMemory(); });
      if (Size > MaxBase)
        break;
      for (BasicBlock *To : successors(Found[I]))
        Found.insert(To);
    }
    if (Size > MaxBase)
      break;
    Base = std::move(Found);
    // Tests that only stop the program are no base case, but one may follow.
    if (HasReturn && HasWork) {
      S = {B, Next, Size};
      Returns = true;
    }
    B = Next;
  }
  if (!Returns)
    return std::nullopt;
  return S;
}

bool peel(Function &F) {
  if (F.isDeclaration() || F.isVarArg() || F.hasFnAttribute(Attribute::NoInline) || F.hasFnAttribute(Attribute::Cold) ||
      F.hasFnAttribute(Attribute::OptimizeNone) || F.hasPersonalityFn() || F.isPresplitCoroutine() || F.isInterposable())
    return false;
  SmallVector<CallInst *> Calls;
  unsigned Size = 0;
  for (BasicBlock &B : F) {
    Size += sizeOf(B);
    if (Size > MaxFunction)
      return false;
    for (Instruction &I : B) {
      // Each level of the recursion would hold the memory of the base case too.
      if (isa<AllocaInst>(I))
        return false;
      if (auto *C = dyn_cast<CallInst>(&I); C && C->getCalledFunction() == &F) {
        if (C->isMustTailCall() || C->getFunctionType() != F.getFunctionType() || C->hasOperandBundles())
          return false;
        Calls.push_back(C);
      }
    }
  }
  if (Calls.empty())
    return false;
  std::optional<Shape> S = shapeOf(F, Calls);
  if (!S || S->Size * Calls.size() > MaxAdded)
    return false;

  // A copy that does the base case and calls `F` for the rest.
  ValueToValueMapTy Map;
  Function *Copy = CloneFunction(&F, Map);
  Copy->setLinkage(GlobalValue::PrivateLinkage);
  auto *Last = cast<BasicBlock>(Map[S->Last]);
  auto *Rest = cast<BasicBlock>(Map[S->Rest]);
  auto *Model = cast<CallInst>(Map[Calls.front()]);
  BasicBlock *Call = BasicBlock::Create(F.getContext(), "rest", Copy);
  SmallVector<Value *> Args;
  for (Argument &A : Copy->args())
    Args.push_back(&A);
  CallInst *C = CallInst::Create(F.getFunctionType(), &F, Args, "", Call);
  C->setCallingConv(F.getCallingConv());
  C->setDebugLoc(Model->getDebugLoc());
  // One level more, and the calls it brings along would do no test again.
  C->setIsNoInline();
  ReturnInst::Create(F.getContext(), F.getReturnType()->isVoidTy() ? nullptr : C, Call);
  for (BasicBlock *To : to_vector(successors(Last)))
    if (To == Rest)
      Rest->removePredecessor(Last);
  Last->getTerminator()->replaceSuccessorWith(Rest, Call);
  removeUnreachableBlocks(*Copy);

  for (CallInst *C : Calls) {
    C->setCalledFunction(Copy);
    InlineFunctionInfo Info;
    InlineFunction(*C, Info);
  }
  Copy->eraseFromParent();
  return true;
}

struct BaseCases : PassInfoMixin<BaseCases> {
  FunctionPassManager Simplify;
  explicit BaseCases(FunctionPassManager Simplify) : Simplify(std::move(Simplify)) {}

  PreservedAnalyses run(Module &M, ModuleAnalysisManager &MAM) {
    SmallVector<Function *> Changed;
    for (Function &F : make_early_inc_range(M))
      if (peel(F))
        Changed.push_back(&F);
    if (Changed.empty())
      return PreservedAnalyses::all();
    auto &FAM = MAM.getResult<FunctionAnalysisManagerModuleProxy>(M).getManager();
    for (Function *F : Changed) {
      FAM.invalidate(*F, PreservedAnalyses::none());
      FAM.invalidate(*F, Simplify.run(*F, FAM));
    }
    PreservedAnalyses PA;
    PA.preserve<FunctionAnalysisManagerModuleProxy>();
    return PA;
  }
  static bool isRequired() { return true; }
};

// A `<64 x i1>` that another block uses goes there in 64 registers with one byte each if the processor has no registers for masks: LLVM knows
// no better type for more lanes than a vector has bytes. 20 instructions became 360. As one byte for each lane it goes there in vectors.
struct WideMasks : PassInfoMixin<WideMasks> {
  PreservedAnalyses run(Function &F, FunctionAnalysisManager &FAM) {
    const TargetTransformInfo &TTI = FAM.getResult<TargetIRAnalysis>(F);
    uint64_t Most = TTI.getRegisterBitWidth(TargetTransformInfo::RGK_FixedWidthVector).getFixedValue() / 8;
    auto IsWide = [&](Type *T) {
      auto *V = dyn_cast<FixedVectorType>(T);
      return V && V->getElementType()->isIntegerTy(1) && V->getNumElements() > Most && !TTI.isTypeLegal(T);
    };
    auto Bytes = [](Type *T) { return FixedVectorType::get(Type::getInt8Ty(T->getContext()), cast<FixedVectorType>(T)->getNumElements()); };
    auto Mask = [](IRBuilder<> &B, Value *V) { return B.CreateICmpSLT(V, Constant::getNullValue(V->getType())); };
    bool Changed = false;

    SmallVector<PHINode *> Phis;
    for (BasicBlock &B : F)
      for (PHINode &P : B.phis())
        if (IsWide(P.getType()) && B.getFirstInsertionPt() != B.end())
          Phis.push_back(&P);
    for (PHINode *P : Phis) {
      PHINode *Wide = PHINode::Create(Bytes(P->getType()), P->getNumIncomingValues(), "", P->getIterator());
      // A block that comes twice must bring the same value.
      DenseMap<BasicBlock *, Value *> From;
      for (unsigned I = 0; I < P->getNumIncomingValues(); ++I) {
        Value *&V = From[P->getIncomingBlock(I)];
        if (!V) {
          IRBuilder<> B(P->getIncomingBlock(I)->getTerminator());
          V = B.CreateSExt(P->getIncomingValue(I), Wide->getType());
        }
        Wide->addIncoming(V, P->getIncomingBlock(I));
      }
      IRBuilder<> B(P->getParent(), P->getParent()->getFirstInsertionPt());
      P->replaceAllUsesWith(Mask(B, Wide));
      P->eraseFromParent();
      Changed = true;
    }

    // Comparisons are made again where they are used.
    SmallVector<Instruction *> Far;
    for (Instruction &I : instructions(F))
      if (IsWide(I.getType()) && !isa<CmpInst>(I) && I.isUsedOutsideOfBlock(I.getParent()) && I.getInsertionPointAfterDef())
        Far.push_back(&I);
    for (Instruction *I : Far) {
      IRBuilder<> After(I->getParent(), *I->getInsertionPointAfterDef());
      Value *Wide = After.CreateSExt(I, Bytes(I->getType()));
      DenseMap<BasicBlock *, Value *> There;
      for (Use &U : make_early_inc_range(I->uses())) {
        auto *User = cast<Instruction>(U.getUser());
        if (User->getParent() == I->getParent())
          continue;
        Value *&V = There[User->getParent()];
        if (!V) {
          IRBuilder<> B(User->getParent(), User->getParent()->getFirstInsertionPt());
          V = Mask(B, Wide);
        }
        U.set(V);
      }
      Changed = true;
    }
    return Changed ? PreservedAnalyses::none() : PreservedAnalyses::all();
  }
  static bool isRequired() { return true; }
};

} // namespace

void addBaseCases(PassBuilder &PB) {
  PB.registerPipelineParsingCallback([&PB](StringRef Name, ModulePassManager &MPM, ArrayRef<PassBuilder::PipelineElement>) {
    if (Name == "pado-wide-masks") {
      MPM.addPass(createModuleToFunctionPassAdaptor(WideMasks()));
      return true;
    }
    if (Name != "pado-base-cases")
      return false;
    MPM.addPass(BaseCases(PB.buildFunctionSimplificationPipeline(OptimizationLevel::O3, ThinOrFullLTOPhase::None)));
    return true;
  });
}

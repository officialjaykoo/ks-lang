#pragma once

#include "llvm/Passes/PassBuilder.h"

// Adds the pass `ks-base-cases`: see `base_cases.cpp`.
void addBaseCases(llvm::PassBuilder &PB);

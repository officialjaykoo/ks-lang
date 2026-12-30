// What `--why-slow` looks at: the blocks of a module with their calls, stores and places in the source, as plain lists. Only this and `llvm.ks` ask LLVM.

use std.ffi.CString
use std.ffi.cstr_to_string

extern "C" fn LLVMGetFirstFunction(module: *u8) -> *u8
extern "C" fn LLVMGetNextFunction(function: *u8) -> *u8
extern "C" fn LLVMGetFirstBasicBlock(function: *u8) -> *u8
extern "C" fn LLVMGetNextBasicBlock(block: *u8) -> *u8
extern "C" fn LLVMGetFirstInstruction(block: *u8) -> *u8
extern "C" fn LLVMGetNextInstruction(ins: *u8) -> *u8
extern "C" fn LLVMGetBasicBlockTerminator(block: *u8) -> *u8
extern "C" fn LLVMGetNumSuccessors(ins: *u8) -> u32
extern "C" fn LLVMGetSuccessor(ins: *u8, number: u32) -> *u8
extern "C" fn LLVMGetInstructionOpcode(ins: *u8) -> i32
extern "C" fn LLVMGetNumOperands(value: *u8) -> i32
extern "C" fn LLVMGetOperand(value: *u8, number: u32) -> *u8
extern "C" fn LLVMGetCalledValue(ins: *u8) -> *u8
extern "C" fn LLVMGetValueName2(value: *u8, len: *usize) -> *u8
extern "C" fn LLVMIsAInstruction(value: *u8) -> *u8
extern "C" fn LLVMIsAConstantInt(value: *u8) -> *u8
extern "C" fn LLVMConstIntGetZExtValue(value: *u8) -> u64
extern "C" fn LLVMTypeOf(value: *u8) -> *u8
extern "C" fn LLVMGetTypeKind(ty: *u8) -> i32
extern "C" fn LLVMTypeIsSized(ty: *u8) -> i32
extern "C" fn LLVMGetModuleDataLayout(module: *u8) -> *u8
extern "C" fn LLVMStoreSizeOfType(layout: *u8, ty: *u8) -> u64
extern "C" fn LLVMGetEnumAttributeKindForName(name: *u8, len: usize) -> u32
extern "C" fn LLVMGetEnumAttributeAtIndex(function: *u8, index: u32, kind: u32) -> *u8
extern "C" fn LLVMInstructionGetDebugLoc(ins: *u8) -> *u8
extern "C" fn LLVMDILocationGetLine(place: *u8) -> u32
extern "C" fn LLVMDILocationGetColumn(place: *u8) -> u32
extern "C" fn LLVMDILocationGetScope(place: *u8) -> *u8
extern "C" fn LLVMDILocationGetInlinedAt(place: *u8) -> *u8
extern "C" fn LLVMDIScopeGetFile(scope: *u8) -> *u8
extern "C" fn LLVMDIFileGetFilename(file: *u8, len: *u32) -> *u8

// Of `LLVMOpcode` and `LLVMTypeKind`.
comptime let INVOKE: i32 = 5
comptime let UNREACHABLE: i32 = 7
comptime let STORE: i32 = 28
comptime let COMPARE: i32 = 42
comptime let CALL: i32 = 45
comptime let JUMP: i32 = 70
comptime let BRANCH: i32 = 71
comptime let POINTER: i32 = 12
// `LLVMAttributeFunctionIndex`.
comptime let OF_FUNCTION: u32 = 0xFFFF_FFFF

comptime let NO_FILE: u32 = 0xFFFF_FFFF
// How many places can be inside of each other, and how many jumps are followed to where a program stops.
comptime let DEEPEST: usize = 128
comptime let FARTHEST: usize = 3

@derive(Copy, Eq)
pub type Loc {
    // The number in `Module.files`.
    pub file: u32,
    pub line: u32,
    pub column: u32,
}

pub comptime let NOWHERE: Loc = Loc(file: 0xFFFF_FFFF, line: 0, column: 0)

// A call or a store.
pub type Seen {
    // The place of the instruction, and the first one of the program around it. If there is none, both are the same.
    pub inner: Loc,
    pub at: Loc,
    // Nothing for a store.
    pub callee: String,
    // How many it writes, if it is a store, or a copy of a known size.
    pub bytes: u64,
}

pub type BlockSeen {
    // In `FunctionSeen.seen`.
    pub first: usize,
    pub end: usize,
    pub next: List[usize],
    // One of two ways stops the program, and it is not for a pointer. And where that is.
    pub is_check: bool,
    pub check_at: Loc,
    // The files of the instruction at its end, or of what that asks, and of the first instruction that has one.
    pub end_file: u32,
    pub file: u32,
}

pub type FunctionSeen {
    pub name: String,
    pub is_cold: bool,
    pub blocks: List[BlockSeen],
    pub seen: List[Seen],
    // All places of std that are in one of the program.
    pub inlined: List[(Loc, Loc)],
}

pub type Module {
    // Without their folders. Those of the program come first.
    pub files: List[String],
    pub own: u32,
    pub functions: List[FunctionSeen],
}

impl Module {
    pub fn is_own(self, at: Loc) -> bool {
        at.file < self.own
    }

    pub fn file(self, name: Str) -> u32 {
        for (i, of) in self.files.iter().enumerate() { if of.as_str() == name { return i.wrapping_to_u32() } }
        NO_FILE
    }

    fn add_file(inout self, name: String) -> u32 {
        let known = self.file(name.as_str())
        if known != NO_FILE { return known }
        self.files.push(name.clone())
        self.files.len().wrapping_to_u32() - 1
    }

    // The place without those around it.
    fn loc(inout self, place: *u8) -> Loc {
        // SAFETY: the place is one of LLVM or null, and the text of a name ends with a 0.
        unsafe {
            if place.is_null() || LLVMDILocationGetLine(place) == 0 { return NOWHERE }
            let scope = LLVMDILocationGetScope(place)
            if scope.is_null() { return NOWHERE }
            let file = LLVMDIScopeGetFile(scope)
            if file.is_null() { return NOWHERE }
            let len = List[u32].filled(1, 0)
            let name = LLVMDIFileGetFilename(file, len.as_ptr())
            if name.is_null() || len[checked 0] == 0 { return NOWHERE }
            let number = self.add_file(cstr_to_string(name))
            Loc(file: number, line: LLVMDILocationGetLine(place), column: LLVMDILocationGetColumn(place))
        }
    }

    // The place of a value itself, and the first one of the program around it, or else the first that there is.
    fn places(inout self, value: *u8) -> (Loc, Loc) {
        // SAFETY: the value is one of LLVM or null.
        unsafe {
            if value.is_null() || LLVMIsAInstruction(value).is_null() { return (NOWHERE, NOWHERE) }
            var place = LLVMInstructionGetDebugLoc(value)
            let inner = self.loc(place)
            var first = inner
            for _ in 0..DEEPEST {
                if place.is_null() { break }
                let at = self.loc(place)
                if self.is_own(at) { return (inner, at) }
                if first.file == NO_FILE { first = at }
                place = LLVMDILocationGetInlinedAt(place)
            }
            (inner, first)
        }
    }

    fn file_of(inout self, value: *u8) -> u32 {
        // SAFETY: as above.
        unsafe {
            if value.is_null() || LLVMIsAInstruction(value).is_null() { return NO_FILE }
            self.loc(LLVMInstructionGetDebugLoc(value)).file
        }
    }

    fn block(inout self, block: *u8, layout: *u8, numbers: Map[usize, usize], inout to: FunctionSeen) {
        var made = BlockSeen(first: to.seen.len(), end: 0, next: List.new(), is_check: false, check_at: NOWHERE, end_file: NO_FILE, file: NO_FILE)
        // SAFETY: all values are from LLVM, and each is asked only what its kind has.
        unsafe {
            var ins = LLVMGetFirstInstruction(block)
            while !ins.is_null() {
                let (inner, at) = self.places(ins)
                if made.file == NO_FILE { made.file = inner.file }
                if inner.file != NO_FILE && !self.is_own(inner) && self.is_own(at) { to.inlined.push((inner, at)) }
                let op = LLVMGetInstructionOpcode(ins)
                if op == CALL || op == INVOKE {
                    let callee = name_of(LLVMGetCalledValue(ins))
                    let len = if is_copy(callee.as_str()) && LLVMGetNumOperands(ins) >= 3 { LLVMGetOperand(ins, 2) } else { Ptr[u8].null() }
                    let bytes = if !len.is_null() && !LLVMIsAConstantInt(len).is_null() { LLVMConstIntGetZExtValue(len) } else { 0 }
                    if !callee.is_empty() && at.file != NO_FILE { to.seen.push(Seen(inner: inner, at: at, callee: callee, bytes: bytes)) }
                } else if op == STORE && at.file != NO_FILE {
                    let ty = LLVMTypeOf(LLVMGetOperand(ins, 0))
                    if LLVMTypeIsSized(ty) != 0 { to.seen.push(Seen(inner: inner, at: at, callee: String.new(), bytes: LLVMStoreSizeOfType(layout, ty))) }
                }
                ins = LLVMGetNextInstruction(ins)
            }
            let last = LLVMGetBasicBlockTerminator(block)
            if !last.is_null() {
                let count = LLVMGetNumSuccessors(last)
                for i in 0..count {
                    match numbers.get(LLVMGetSuccessor(last, i).addr()) {
                        Some(number) => made.next.push(number),
                        None => {}
                    }
                }
                let asked = if LLVMGetNumOperands(last) > 0 { LLVMGetOperand(last, 0) } else { Ptr[u8].null() }
                made.end_file = self.file_of(last)
                if made.end_file == NO_FILE { made.end_file = self.file_of(asked) }
                if LLVMGetInstructionOpcode(last) == BRANCH && count == 2 && (stops(LLVMGetSuccessor(last, 0)) || stops(LLVMGetSuccessor(last, 1))) && !asks_pointer(asked) {
                    made.is_check = true
                    made.check_at = self.places(last).1
                    if made.check_at.file == NO_FILE { made.check_at = self.places(asked).1 }
                }
            }
        }
        made.end = to.seen.len()
        to.blocks.push(move made)
    }

    // `files` are those of the program.
    pub fn of(module: *u8, files: List[String]) -> Module {
        var made = Module(files: files.clone(), own: files.len().wrapping_to_u32(), functions: List.new())
        let cold = CString.from_str("cold")
        // SAFETY: nobody changes the module now.
        unsafe {
            let layout = LLVMGetModuleDataLayout(module)
            let kind = LLVMGetEnumAttributeKindForName(cold.as_ptr(), 4)
            var function = LLVMGetFirstFunction(module)
            while !function.is_null() {
                var numbers = Map[usize, usize].new()
                var block = LLVMGetFirstBasicBlock(function)
                while !block.is_null() {
                    let _ = numbers.insert(block.addr(), numbers.len())
                    block = LLVMGetNextBasicBlock(block)
                }
                if numbers.len() > 0 {
                    var of = FunctionSeen(name: name_of(function), is_cold: !LLVMGetEnumAttributeAtIndex(function, OF_FUNCTION, kind).is_null(), blocks: List.new(), seen: List.new(), inlined: List.new())
                    block = LLVMGetFirstBasicBlock(function)
                    while !block.is_null() {
                        made.block(block, layout, numbers, &of)
                        block = LLVMGetNextBasicBlock(block)
                    }
                    made.functions.push(move of)
                }
                function = LLVMGetNextFunction(function)
            }
        }
        made
    }
}

pub fn is_copy(callee: Str) -> bool {
    callee.starts_with("llvm.memcpy.") || callee.starts_with("llvm.memmove.") || callee == "memcpy" || callee == "memmove"
}

fn name_of(value: *u8) -> String {
    // SAFETY: the value is one of LLVM or null, and the text of a name ends with a 0.
    unsafe {
        if value.is_null() { return String.new() }
        let len = List[usize].filled(1, 0)
        let name = LLVMGetValueName2(value, len.as_ptr())
        if name.is_null() || len[checked 0] == 0 { String.new() } else { cstr_to_string(name) }
    }
}

// One for memory that is not there is no check of the program.
fn asks_pointer(value: *u8) -> bool {
    // SAFETY: as above.
    unsafe {
        if value.is_null() || LLVMIsAInstruction(value).is_null() || LLVMGetInstructionOpcode(value) != COMPARE { return false }
        LLVMGetTypeKind(LLVMTypeOf(LLVMGetOperand(value, 0))) == POINTER
    }
}

// Whether the program stops in the block, or where that jumps to.
fn stops(start: *u8) -> bool {
    var block = start
    // SAFETY: the block is one of LLVM.
    unsafe {
        for _ in 0..FARTHEST {
            let last = LLVMGetBasicBlockTerminator(block)
            if last.is_null() { return false }
            let op = LLVMGetInstructionOpcode(last)
            if op == UNREACHABLE {
                var ins = LLVMGetFirstInstruction(block)
                while !ins.is_null() {
                    if LLVMGetInstructionOpcode(ins) == CALL {
                        let callee = name_of(LLVMGetCalledValue(ins))
                        if callee.as_str() == "llvm.trap" || callee.as_str() == "__ks_flush_before_trap" { return true }
                    }
                    ins = LLVMGetNextInstruction(ins)
                }
                return false
            }
            if op != JUMP { return false }
            block = LLVMGetSuccessor(last, 0)
        }
    }
    false
}

// The module before and after the passes, and what these said, a line for each.
pub type Remarks {
    pub before: Module,
    pub after: Module,
    pub said: String,
}

// What is wrong in a body: a kind with places, names and types. `reports.ks` makes the text at the end.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.ty.check_types
use parse.tree.NONE

@derive(Copy, Eq, Show)
pub enum Wrong {
    // Literals. `name` is the suffix.
    IntSuffix,
    FloatSuffix,
    TooLarge, // for `ty`; `number` is 1 with a `-` in front
    FStr,
    // Names.
    Undefined,
    Unqualified, // `other` is the enum
    StdVariant,
    Twice,
    // Operators. `number` is that of the operator in `OPERATORS`.
    OpTypes, // `ty` and `ty2`
    Arithmetic,
    Bitwise,
    ShiftLeft,
    ShiftAmount, // `ty`
    Logical,
    // What `if` and `while` test.
    NoBool, // `number`: 0 for `if`, 1 for `while`
    Branches, // `ty` and `ty2`
    // A `ty` is needed, and there is a `ty2`. `number` says where.
    Mismatch,
    ReturnInDefer,
    ReturnNever,
    NoReturnValue,
    FnReturns, // `name` returns `ty2` and not `ty`
    FnEnds,
    Endless, // `name`
    NoTuple, // `ty`
    TupleCount, // `number` names for `other` parts
    // What would quietly do something else.
    Unused, // `ty`; `number` is `IGNORED`, `EQUAL` or 0
    UnusedResult, // the same
    UnusedFn,
    GuardDropped, // `ty`
    NeverRuns,
    SameCondition,
    ComparedWithItself, // `number` is 1 if that is always true
    TooFar, // a shift of `ty` by the value `ty2`
    UselessChecked,
    Hides,
    NeverRead, // `number` is 1 for a `type`
    // Places. `number` of an error with a private field, or with values of a variant, is the row.
    NoPlace,
    NoStruct, // `name` of `ty`
    NoField, // the same
    PrivateField,
    CellField,
    PartOfTemporary, // `ty`
    NoTupleIndex, // `number` of `ty`
    TupleEnds, // `number`, and `other` is the length
    Immutable, // `number` is 1 for a `SliceMut`
    ReadOnlyPlace, // `name` returns `ty`
    ChangesTemporary,
    ReadOnlySlice,
    WholeElement, // of a `@soa` list
    ImmutableTarget,
    NoIndex, // `ty`; `number` is 1 for a value
    BuiltInArgs,
    IndexType, // `ty`
    NoSlice, // `ty`
    BoundType, // `ty`; `number` is 0 for the start and 1 for the end
    IdType, // `ty` is wanted and `ty2` found; `number` is 0 for an index, 1 for the start and 2 for the end of a range
    IdField, // `ty`
    PartOfData, // `name` is the trait, `ty` the type of a part
    // Assignments.
    AssignsItself,
    AssignType, // as `Mismatch`
    CompoundNumber,
    CompoundBits,
    CompoundShift,
    NoCompound, // `ty` lacks the trait `name`
    // Conversions of `ty` to `ty2` with the method `name`.
    CastArgs,
    NoCast,
    CastToChar,
    LossyCast, // `number` is the prefix that is needed
    // Loops, and what leaves something.
    RangeType, // `ty`
    EmptyRange, // from the value `ty` to `ty2`
    NoIter, // `ty`; `number` says what would be an iterator: see `ITERATORS`
    NoTupleItem, // `ty`
    ItemCount, // `number` names for `other` parts
    NoLoopToBreak,
    NoLoopToContinue,
    BreakInDefer,
    ContinueInDefer,
    ErrDeferResult,
    ReadOnlyBinding,
    NoColumnView, // `ty` of an `@soa` list has no `name`
    Columns, // `number` in `columns.TEXTS`
    Pointer, // `number` in `raw.TEXTS`
    Reference, // `number` in `references.TEXTS`
    TryInDefer,
    NoTry, // `ty`, or the enum `name`
    TryOption,
    TryResult,
    TryFailure, // `ty` and not `ty2`
    // `match`. `name` is that in the pattern, and `other` that of the type.
    NoArms,
    Arms, // `ty` and `ty2`
    TwiceInPattern,
    NoBoolValue,
    NoIntValue,
    PatternSuffix, // `ty`, and `name` is the suffix
    NoCharValue,
    PatternRange, // `ty`; `number` and `node` are the halves of the value
    NoTupleValue, // `ty`
    PatternParts, // `number` for `other` parts
    NoEnumValue, // `ty`
    NoModule,
    OtherModule,
    OtherEnum,
    OtherType,
    RestOfVariant,
    NamedInVariant,
    VariantParts, // it has `number`, and the pattern `other`
    NoPatternName,
    FieldTwice,
    LeavesOut, // the names from `number` on in `missing`, `other` of them
    NotCovered, // `ty`; from `number` on in `missing`: the number of variants that no arm names, these, and a value. `name` can grow
    ArmNotReached, // `number` is 1 if one before it matches everything
    // Moves. The names of the fields that lead to a place are in `missing` from `number` on, behind how many there are, and `node` is
    // what `copy_fix` gave.
    UsesMoved, // `name`; `other` is not 0 if it moved in an earlier iteration
    UsesMovedPart, // of the variable `name`; behind its fields are those of the part that moved
    UsesMovedField, // the same
    AssignsMoved, // the same
    MovesPart, // of `name` on some ways; `other` is one from `IN_IF` on
    MovedBeforeDefer, // `other` is 1 for an `errdefer`
    MovesLent, // `name`
    MovesFromDrop, // `ty`; `other` is 1 for a pattern
    MovesCapture, // `name`
    MovesPartOfLent, // `ty`, and `ty2` is that too if it is `Clone`; `other` is one from `OF_LIST` on
    MovesPlace, // `other`: 0 for a value without a name, 1 for an element of a `Deque`, 2 for what the function `name` returned
    MovesIndexed,
    // Loans. `name` is what is used and `other` what it borrows from. `number` has what happened to that, and from the bits `USER` and
    // `SOURCE` on what kind of names they are.
    StaleView,
    StaleLoop,
    DropsStale,
    LeavesView, // out of the function, in `name` if there is one
    SharesArgument,
    SharesWithClosure,
    ParShares,
    TwoClosures,
    ChangesCaptured,
    KeepsParam, // `name` in `other`
    BoxLends,
    BoxBorrowsStr,
    ThreadLends,
    ThreadBorrowsStr,
    // Of `check/body/container_closures.ks`: `name` of the type of std `other`.
    InsideCount,
    NoClosureInside,
    NoCopyInside, // `ty` is in the `other`
    InPlace, // `other` is used in a closure that has it
    TaskSees, // as `StaleView`, in a thread that may still run
    LockedCall, // `name` holds the lock; `number` is 0 for a `Mutex` and 1 for an `RwLock`
    DropWaits,
    // Of `check/body/spawn.ks`. `other` is the function or method.
    RegionCount, RegionTypes, // `name`, `number` is needed, `other` is there
    RegionTypeArg, // `name`
    RegionDrops, // `ty`
    RegionNoId, // `name`
    RegionMoves, // `name`
    RegionLeaves, // `other` is the region
    RegionKeeps, // `name` is outside of the region `other`
    SpawnCount, // `number`
    SpawnNoClosure,
    SpawnInout, // `name`
    SpawnParams, // `number`
    SpawnReturns, // `ty`
    SpawnBorrows,
    SpawnResult, // `ty`
    TaskLends, // `ty`
    // For `name` of type `ty`; `number` is 1 if the threads share it.
    SpawnAddress,
    SpawnInner,
    SpawnCaptures,
    // Of `check/body/check_parallel.ks`.
    ParPair,
    ParBounds,
    ParGrain,
    ParBind,
    ParOver, // `ty`
    ParElement, // `ty`
    ParPartsCount, // of the method `name`, as `FieldCount`
    ParPartsMark,
    ParPartsOf,
    ParPartsFixed,
    ParPartsType, // `ty` for the method `name`
    ParPartsSend, // `ty`
    ParChunkSize, // `ty`
    ParOffsets, // `ty`
    ParOffsetsBind,
    ParPartsUsed, // `name` in place of `other`
    ParReduceSend, // `ty`
    ParReduceCopy, // `ty`; `number` is a fix, as for `NoCopyMethod`
    ParNumeric, // `ty`
    ParOperator, // for `ty`
    ParOperatorTakes,
    ParOperatorKind,
    ParYields, // `ty` and not `ty2`
    ParBreak,
    ParReturn,
    ParTry,
    ParAddress, // `name`
    ParShared, // `name` of type `ty`; `number` is 1 if it is written
    ParEvery, // `name`; here and below `other` is the index
    ParOwn,
    ParNoIndex,
    ParStrides,
    ParReaches, // `number` is 1 for a write
    CapturesElement, // `name`
    // Values of types and variants. `other` is the type.
    NoVariant,
    NeedsValues,
    UnknownArgs,
    UnknownArg, // type parameter `number` of the row `other`; `name` is the variant or `NO_NAME`
    UnknownStruct,
    HidesType, // the type parameter `name`
    CannotMake, // `name` is private
    FieldCount, // `number` are expected, and there are `other`
    ValueCount, // the same
    SomeNamed,
    NoFieldOn,
    NoFieldOnVariant,
    DuplicateField,
    FieldType, // `name` has `ty`, and the value `ty2`
    PartMismatch, // `number` is 0 for a variant and 1 for an array
    EmptyArray,
    // Calls. `node` is the value of an argument.
    UndefinedFn,
    NamedArgs, // `number` is the row, and `node` the call
    ArgCount, // as `FieldCount`
    NeedsInout,
    NeedsMove,
    UnexpectedInout,
    ProgramStart,
    UnsafeCall,
    UnsafeC,
    UnsafeUnion,
    UnsafeGlobal,
    CTypeArgs,
    NoTypeArgs,
    FnTypeArgs, // as `FieldCount`
    UnknownFnArg, // parameter `number` of the function `other`
    PtrOf,
    UselessForCall,
    // Methods. `name` is the method, and `ty` the type of the value.
    CallsDrop,
    NoFunctionOn, // `other` is the head of the type
    OldFromUtf8,
    FilledCount,
    FilledType,
    FilledElement, // `ty` and `ty2`
    MakesIo, // `name` is the type
    UnknownTypeArg, // parameter `number` of the impl `other` for the type `node`
    PrivateMethod, // `number` is its row
    Ambiguous,
    UnknownMethod, // `node` is the call, and `number` 1 for an iterator
    NoLenOfText, // the same
    NotIterator,
    UnsafeMethod,
    MethodCount, // as `FieldCount`
    MethodTypeArgs, // the same
    UnknownMethodArg, // as `UnknownFnArg`; `node` is the type in front of the `.`, or `NONE` for a value
    WholeReceiver,
    ImmutableReceiver, // `name` is the variable, `other` the method, and `number` 1 for a `SliceMut`
    CopyArgs,
    NoCopyMethod, // `ty`; `number` is a fix for `Heads`, or `NONE`
    ReadOnlyElement,
    ReadOnlyLent,
    TakesColumn,
    // Operators that call a method: `ty` lacks the trait `name`.
    NoOperator, // `number` as above
    NoUnary,
    IndexTraitType, // `ty` and `ty2`
    // Functions that return a place.
    NewValueReturned, // `ty`
    PlaceType, // `ty` and `ty2`
    WholeReturned,
    ByValue, // the parameter `name` of type `ty`
    PassedOn,
    // `requires`.
    RequiresBool, // `ty`
    RequiresUsize, // `ty`
    NoProof,
    NoProofNotEqual,
    NoProofValue,
    NoProofElement,
    NoParam,
    NoNumber,
    NoLen,
    TooLargeToProve,
    // Closures. `name` is the parameter or what is captured.
    NeedsParamType,
    ClosureForC,
    TwiceParam,
    TwiceCaptured,
    CapturesUndefined,
    CapturesImmutable,
    CapturesFrozen,
    ReadOnlyCapture,
    MovesBorrowed,
    MovesCaptured, // `number` is a fix for `Heads`, or `NONE`
    CapturesCaptured, // the same
    ClosureReturns, // `ty2` and not `ty`
    // Functions as values. `ty` is the `FnType` that is needed, and `ty2` what there is.
    NoCallable, // `other` is 1 for one that gets a part that stays in its container
    InoutCallable, // `number` is 1 for a function and 0 for a closure
    OtherCallable,
    NoFunction, // `ty`
    BoxedArgCount, // as `FieldCount`
    RequiresValue,
    UnsafeValue,
    NeverValue,
    PlaceValue, // `name` returns `ty`
    CallbackType, // `ty`
    // `Box.new` of a closure.
    BoxesOther, // `ty`
    BoxBorrows,
    BoxInout,
    BoxKeepsIo,
    MayChange,
    NotSureMarker, // `number` is 0 for `Sendable` and 1 for `Sync`
    CapturedNoMarker, // the same, for `name` of type `ty`
    // The methods of iterators. `name` is the method.
    IterCount, // as `FieldCount`
    IterNumber, // `ty`
    IterInout,
    IterParams, // it has `number`, and gets `other`
    IterParamType, // the parameter `name` gets `ty`, and not `ty2`
    NoOtherIter, // `ty`
    ChainItem, // `ty` and `ty2`
    NoSum, // `ty`
    NoOption, // `ty`
    CollectArgs,
    CollectUnknown,
    CollectLent, // `ty`
    CollectNoList,
    VectorLoop, // `number` is that of a text in `vector_loops.ks`
    Lanes, // `number` is that of a text in `lane_reports.ks`
    // At compile time.
    AtComptime, // `number` is that of the text
    OutOfArray, // the index `ty2`, of `number` elements
    OutOfTable, // the same for the constant `name`, or for a part of one
    SaysError, // the text `ty2`
    RuntimeOnly, // the function `name`
    RuntimeVar, // `name`
    ConstantCircle, // `name`; `other` names from `number` on in `missing`, each of which needs the next one
    ConstantType, // `name` has `ty` and not `ty2`
    ParamValue, // `name` needs `ty`, and not `ty2`
    LengthValue, // `name`, or `NO_NAME` for an expression
    AppliedName, // `name[..]`
    CollectOther, // `name` is the type
    // About f-strings, and `show` and `debug` of tuples.
    FStrMethod, // `name`
    FormatCount, // `other` arguments
    FormatArg,
    NotInteger, // `ty`, and the flags of the format in `number`
    NotFloat, // `ty`, and the precision
    NoFormat, // `ty` lacks the trait `name`
    NoFormatTrait, // the same for a type parameter that is printed
    Allocates, // `ty`
    Placeholder, // `number` has a bit for each `{..}`: whether it is one
    FormatTuple, // `other` arguments for method `name`
    FormatInout, // method `name`
    FormatTarget, // `ty` for method `name`
}

// The `what` of a `Mismatch`.
pub comptime let TYPE: u32 = 0
pub comptime let RETURN: u32 = 1
pub comptime let ARGUMENT: u32 = 2

@derive(Copy)
pub type BodyError {
    pub kind: Wrong,
    // The function, and the first and last token of the place, counted from its part.
    pub row: RowId,
    pub first: u32,
    pub last: u32,
    pub name: u32,
    pub other: u32,
    pub ty: u32,
    pub ty2: u32,
    pub number: u32,
    // The expression in the tree with the wrong type, or `NONE`.
    pub node: u32,
    // For a range where one to write in is needed: the type that it is a range of, or `ERROR`, and whether that is a variable that can
    // change.
    pub range_of: u32,
    pub is_mutable: bool,
    // The statement or expression that ends with the error.
    pub from: u32,
    pub to: u32,
    // It is about the types of an instance, and not about what the bounds say.
    pub is_of_instance: bool,
}

impl BodyError {
    pub fn new(kind: Wrong, first: u32, last: u32) -> BodyError {
        BodyError(
            kind: kind, row: NO_ROW, first: first, last: last, name: names.NO_NAME, other: names.NO_NAME, ty: check_types.ERROR, ty2: check_types.ERROR, number: 0,
            node: NONE, range_of: check_types.ERROR, is_mutable: false, from: first, to: last, is_of_instance: false,
        )
    }
}

// What ended a loan.
pub comptime let USED: u32 = 0
pub comptime let CHANGED: u32 = 1
pub comptime let CHANGED_OUTSIDE: u32 = 2
pub comptime let MOVED: u32 = 3
pub comptime let DROPPED: u32 = 4
// Like `CHANGED_OUTSIDE`, but of a value that `[move x]` would copy.
pub comptime let CHANGED_COPY: u32 = 5
// Where the kinds of the two names of an error about loans are in its `number`.
pub comptime let USER: u32 = 4
pub comptime let SOURCE: u32 = 8
// Those kinds. 0 is nothing.
pub comptime let A_NAME: u32 = 1
pub comptime let A_PLACE: u32 = 2 // that the function `name` returned, or `?`
pub comptime let AN_ELEMENT: u32 = 3 // of a `Deque`
pub comptime let A_RECEIVER: u32 = 4
pub comptime let A_HIDDEN: u32 = 5
pub comptime let A_VALUE: u32 = 6
pub comptime let A_PARAM: u32 = 7

pub fn is_of_loans(kind: Wrong) -> bool {
    match kind {
        Wrong.StaleView => true,
        Wrong.StaleLoop => true,
        Wrong.DropsStale => true,
        Wrong.LeavesView => true,
        Wrong.SharesArgument => true,
        Wrong.SharesWithClosure => true,
        Wrong.ParShares => true,
        Wrong.TwoClosures => true,
        Wrong.ChangesCaptured => true,
        Wrong.KeepsParam => true,
        Wrong.BoxLends => true,
        Wrong.BoxBorrowsStr => true,
        Wrong.ThreadLends => true,
        Wrong.ThreadBorrowsStr => true,
        Wrong.InPlace => true,
        Wrong.TaskSees => true,
        Wrong.LockedCall => true,
        Wrong.DropWaits => true,
        _ => false,
    }
}

// Whether the error may only follow from a type that nobody knows. Rust goes by the code: E0006, E0013 and E0014.
pub fn may_follow(kind: Wrong) -> bool {
    match kind {
        Wrong.TooLarge => false,
        Wrong.FStr => false,
        Wrong.FStrMethod => false,
        Wrong.FormatCount => false,
        Wrong.FormatArg => false,
        Wrong.NotInteger => false,
        Wrong.NotFloat => false,
        Wrong.NoFormat => false,
        Wrong.NoFormatTrait => false,
        Wrong.Allocates => false,
        Wrong.Placeholder => false,
        Wrong.FormatInout => false,
        Wrong.Undefined => false,
        Wrong.StdVariant => false,
        Wrong.Twice => false,
        Wrong.Arithmetic => false,
        Wrong.ReturnInDefer => false,
        Wrong.FnEnds => false,
        Wrong.Endless => false,
        Wrong.Unused => false,
        Wrong.UnusedResult => false,
        Wrong.UnusedFn => false,
        Wrong.GuardDropped => false,
        Wrong.NeverRuns => false,
        Wrong.SameCondition => false,
        Wrong.ComparedWithItself => false,
        Wrong.TooFar => false,
        Wrong.UselessChecked => false,
        Wrong.Hides => false,
        Wrong.NeverRead => false,
        Wrong.PrivateField => false,
        Wrong.CellField => false,
        Wrong.Immutable => false,
        Wrong.ReadOnlyPlace => false,
        Wrong.ImmutableTarget => false,
        Wrong.NoIndex => false,
        Wrong.NoSlice => false,
        Wrong.AssignsItself => false,
        Wrong.CompoundNumber => false,
        Wrong.CompoundBits => false,
        Wrong.CompoundShift => false,
        Wrong.NoCompound => false,
        Wrong.NoCast => false,
        Wrong.CastToChar => false,
        Wrong.EmptyRange => false,
        Wrong.NoIter => false,
        Wrong.NoLoopToBreak => false,
        Wrong.NoLoopToContinue => false,
        Wrong.BreakInDefer => false,
        Wrong.ContinueInDefer => false,
        Wrong.ErrDeferResult => false,
        Wrong.NoColumnView => false,
        Wrong.Columns => false,
        Wrong.Pointer => false,
        Wrong.Reference => false,
        Wrong.TryInDefer => false,
        Wrong.NoTry => false,
        Wrong.TryOption => false,
        Wrong.TryResult => false,
        Wrong.TryFailure => false,
        Wrong.NoModule => false,
        Wrong.FieldTwice => false,
        Wrong.TwiceInPattern => false,
        Wrong.NotCovered => false,
        Wrong.ArmNotReached => false,
        Wrong.UnknownStruct => false,
        Wrong.CannotMake => false,
        Wrong.SomeNamed => false,
        Wrong.DuplicateField => false,
        Wrong.UndefinedFn => false,
        Wrong.NamedArgs => false,
        Wrong.NeedsInout => false,
        Wrong.NeedsMove => false,
        Wrong.UnexpectedInout => false,
        Wrong.ProgramStart => false,
        Wrong.UnsafeCall => false,
        Wrong.UnsafeC => false,
        Wrong.UnsafeUnion => false,
        Wrong.UnsafeGlobal => false,
        Wrong.CTypeArgs => false,
        Wrong.CallsDrop => false,
        Wrong.NoFunctionOn => false,
        Wrong.MakesIo => false,
        Wrong.PrivateMethod => false,
        Wrong.UnknownMethod => false,
        Wrong.NoLenOfText => false,
        Wrong.NotIterator => false,
        Wrong.UnsafeMethod => false,
        Wrong.WholeElement => false,
        Wrong.WholeReceiver => false,
        Wrong.ImmutableReceiver => false,
        Wrong.NoCopyMethod => false,
        Wrong.ReadOnlyElement => false,
        Wrong.ReadOnlyLent => false,
        Wrong.TakesColumn => false,
        Wrong.NoOperator => false,
        Wrong.NoUnary => false,
        Wrong.NewValueReturned => false,
        Wrong.WholeReturned => false,
        Wrong.ByValue => false,
        Wrong.PassedOn => false,
        Wrong.NeedsParamType => false,
        Wrong.ClosureForC => false,
        Wrong.TwiceParam => false,
        Wrong.TwiceCaptured => false,
        Wrong.CapturesUndefined => false,
        Wrong.CapturesImmutable => false,
        Wrong.CapturesFrozen => false,
        Wrong.ReadOnlyCapture => false,
        Wrong.UsesMoved => false,
        Wrong.UsesMovedPart => false,
        Wrong.UsesMovedField => false,
        Wrong.AssignsMoved => false,
        Wrong.MovesPart => false,
        Wrong.MovesLent => false,
        Wrong.MovesFromDrop => false,
        Wrong.MovesCapture => false,
        Wrong.MovesPartOfLent => false,
        Wrong.MovesPlace => false,
        Wrong.MovesBorrowed => false,
        Wrong.MovesCaptured => false,
        Wrong.CapturesCaptured => false,
        Wrong.ClosureReturns => false,
        Wrong.RequiresValue => false,
        Wrong.UnsafeValue => false,
        Wrong.CallbackType => false,
        Wrong.PlaceValue => false,
        Wrong.BoxesOther => false,
        Wrong.BoxBorrows => false,
        Wrong.BoxInout => false,
        Wrong.BoxKeepsIo => false,
        Wrong.MayChange => false,
        Wrong.NotSureMarker => false,
        Wrong.CapturedNoMarker => false,
        Wrong.RegionCount => false,
        Wrong.RegionTypes => false,
        Wrong.RegionTypeArg => false,
        Wrong.RegionDrops => false,
        Wrong.RegionNoId => false,
        Wrong.RegionMoves => false,
        Wrong.RegionLeaves => false,
        Wrong.RegionKeeps => false,
        Wrong.SpawnCount => false,
        Wrong.SpawnNoClosure => false,
        Wrong.SpawnInout => false,
        Wrong.SpawnParams => false,
        Wrong.SpawnReturns => false,
        Wrong.SpawnBorrows => false,
        Wrong.SpawnResult => false,
        Wrong.TaskLends => false,
        Wrong.ParPair => false,
        Wrong.ParBounds => false,
        Wrong.ParGrain => false,
        Wrong.ParBind => false,
        Wrong.ParOver => false,
        Wrong.ParElement => false,
        Wrong.ParPartsCount => false,
        Wrong.ParPartsMark => false,
        Wrong.ParPartsOf => false,
        Wrong.ParPartsFixed => false,
        Wrong.ParPartsType => false,
        Wrong.ParPartsSend => false,
        Wrong.ParChunkSize => false,
        Wrong.ParOffsets => false,
        Wrong.ParOffsetsBind => false,
        Wrong.ParPartsUsed => false,
        Wrong.ParReduceSend => false,
        Wrong.ParReduceCopy => false,
        Wrong.ParNumeric => false,
        Wrong.ParOperator => false,
        Wrong.ParOperatorTakes => false,
        Wrong.ParOperatorKind => false,
        Wrong.ParYields => false,
        Wrong.ParBreak => false,
        Wrong.ParReturn => false,
        Wrong.ParTry => false,
        Wrong.ParAddress => false,
        Wrong.ParShared => false,
        Wrong.ParEvery => false,
        Wrong.ParOwn => false,
        Wrong.ParNoIndex => false,
        Wrong.ParStrides => false,
        Wrong.ParReaches => false,
        Wrong.CapturesElement => false,
        Wrong.SpawnAddress => false,
        Wrong.SpawnInner => false,
        Wrong.SpawnCaptures => false,
        Wrong.IterInout => false,
        Wrong.NoOtherIter => false,
        Wrong.CollectLent => false,
        Wrong.VectorLoop => false,
        Wrong.AtComptime => false,
        Wrong.OutOfArray => false,
        Wrong.OutOfTable => false,
        Wrong.SaysError => false,
        Wrong.RuntimeOnly => false,
        Wrong.RuntimeVar => false,
        Wrong.ConstantCircle => false,
        Wrong.ConstantType => false,
        Wrong.ParamValue => false,
        Wrong.LengthValue => false,
        _ => true,
    }
}

// Whether the error is about a value at compile time, and not about its code.
pub fn is_about_values(kind: Wrong) -> bool {
    match kind {
        Wrong.AtComptime => true,
        Wrong.OutOfArray => true,
        Wrong.OutOfTable => true,
        Wrong.SaysError => true,
        Wrong.RuntimeOnly => true,
        Wrong.RuntimeVar => true,
        Wrong.ConstantCircle => true,
        Wrong.ConstantType => true,
        Wrong.ParamValue => true,
        Wrong.LengthValue => true,
        _ => false,
    }
}

// The `number` of an `Unused` that may be meant, and for `==`.
pub comptime let IGNORED: u32 = 1
// The `other` of a `MovesPart`.
pub comptime let IN_IF: u32 = 0
pub comptime let IN_MATCH: u32 = 1
pub comptime let IN_AND: u32 = 2
pub comptime let IN_OR: u32 = 3
pub comptime let IN_LOOP: u32 = 4
pub comptime let LEAVING: u32 = 5
pub comptime let IN_DEFER: u32 = 6
pub comptime let IN_ERRDEFER: u32 = 7
// The `other` of a `MovesPartOfLent`.
pub comptime let OF_LIST: u32 = 0
pub comptime let OF_INDEX: u32 = 1
pub comptime let OF_PATH: u32 = 2
pub comptime let OF_PLACE: u32 = 3
// In front of the number of a part of a tuple.
pub comptime let IS_NUMBER: u32 = 0x8000_0000
pub comptime let EQUAL: u32 = 2

// The `number` of an `AtComptime`.
pub comptime let STEPS: u32 = 0
pub comptime let CALLS: u32 = 1
pub comptime let BORROWED: u32 = 2
pub comptime let DEFERRED: u32 = 3
pub comptime let NO_ARRAY: u32 = 4
pub comptime let PLACE_RESULT: u32 = 5
pub comptime let WRITES_PLACE: u32 = 6
pub comptime let RUNTIME_ONLY: u32 = 7
pub comptime let NO_ARM: u32 = 8
pub comptime let DIVIDED: u32 = 9
pub comptime let REMAINDER: u32 = 10
pub comptime let CALLS_C: u32 = 11
pub comptime let NO_BODY: u32 = 12
pub comptime let INOUT_ARG: u32 = 13
pub comptime let ASSERTED: u32 = 14
pub comptime let ABORTED: u32 = 15

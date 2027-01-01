// Errors in bodies as they are shown: dispatches by error group to `report_*.ks`.

use base.errors
use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.ids.NO_ROW
use base.names
use base.names.Names
use check.body.check_bodies.Bodies
use check.body.check_bodies.BodyState
use check.ty.by_bounds
use check.decl.coherence.Coherence
use check.eval.compile_time_eval
use check.decl.decls
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use parse.tree.NONE
use check.diag.report_borrow
use check.diag.report_calls
use check.diag.report_common
use check.diag.report_types
use check.diag.report_values

pub comptime let DROP_WAITS: Str = report_common.DROP_WAITS

// The errors of all bodies, those of each function together, without those that follow from a wrong declaration. Where an impl
// that is not checked yet may hide one, the body becomes open.
pub fn push_reports(inout of_bodies: Bodies, of_impls: Coherence, h: Heads, s: Sources, all: Names, inout reports: List[(usize, Report)]) {
    var errors = List[BodyError].new()
    swap(&errors, &of_bodies.errors)
    var from = 0usize
    while from < errors.len() {
        let row = errors[from].row
        var end = from
        var found = List[(Report, u32)].new()
        while end < errors.len() && errors[end].row == row {
            let e = errors[end]
            end += 1
            let plain = report(e, of_bodies.missing[..], h, s, all)
            let made = if e.is_of_instance { plain } else { h.with_bounds(move plain, row, by_bounds.derived_trait(e.from, e.to), s, all) }
            let lists_methods = match made.hint {
                Some(hint) => made.code == Code.E0004 && of_impls.may_hide(all, hint.as_str()),
                None => false,
            }
            if lists_methods || of_impls.may_hide(all, made.message.as_str()) || h.says_unsure(all, made.message.as_str()) {
                of_bodies.states[checked row] = BodyState.Open
                continue
            }
            if !h.decls.broken.is_empty() {
                if h.says_broken(all, made.message.as_str()) { continue }
                if e.from == NONE {
                    found.push((move made, names.NO_NAME))
                    continue
                }
                let at = h.spot(s, row)
                if h.uses_broken(s.file(at.which), at.part, e.from, e.to, all) { continue }
            }
            found.push((made, if e.kind == Wrong.Undefined || e.kind == Wrong.CapturesUndefined { e.name * 2 } else if e.kind == Wrong.Immutable || e.kind == Wrong.ImmutableTarget || e.kind == Wrong.ImmutableReceiver || e.kind == Wrong.CapturesImmutable || e.kind == Wrong.PassedOn { e.name * 2 + 1 } else { names.NO_NAME }))
        }
        // The same name once in each function, for each of these mistakes.
        found.sort_by_key(fn(e) => (e.0.span.start, e.0.span.end))
        var seen = List[u32].new()
        var last = (NONE, NONE)
        for (made, name) in found.into_iter() {
            let key = (made.span.start, made.span.end)
            if key == last { continue }
            last = key
            if name != names.NO_NAME {
                if seen.contains(name) { continue }
                seen.push(name)
            }
            reports.push((h.decls.shown_in(row), made))
        }
        from = end
    }
}

pub fn report(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names) -> Report {
    let at = h.spot(s, e.row)
    // Some errors have no place in Rust.
    let span = if e.first == NONE { Span(start: 0, end: 0) } else { s.file(at.which).span(at.part, e.first, e.last, all) }
    if mistakes.is_of_loans(e.kind) { return report_borrow.loan_report(e, all, span) }
    let start = Span(start: span.start, end: span.start)
    // Not every `other` is a name.
    let (name, other) = (all.name(e.name), if e.other.to_usize() < all.len() { all.name(e.other) } else { "" })
    var (text, hint, ty, ty2) = (String.new(), String.new(), String.new(), String.new())
    if e.ty != check_types.ERROR && e.kind != Wrong.TooFar && e.kind != Wrong.EmptyRange { h.push_type(e.ty, NO_ROW, s, all, &ty) }
    if e.ty2 != check_types.ERROR && compile_time_eval.has_types(e.kind) { h.push_type(e.ty2, NO_ROW, s, all, &ty2) }
    // What a call calls may have no name.
    let called = if e.name == names.NO_NAME { "fn value" } else { name }
    var code = Code.E0006
    let module = h.decls.module(h.decls.rows[checked e.row])
    let done = match report_group(e.kind) {
        ReportGroup.Loans => return report_borrow.loan_report(e, all, span),
        ReportGroup.Par => return report_borrow.par_report(e, name, other, ty.as_str(), ty2.as_str(), h, s, all, span),
        ReportGroup.Types => report_types.report_types(e, missing, h, s, all, at, span, start, name, other, called, module, &ty, ty2, &code, &text, &hint),
        ReportGroup.Values => report_values.report_values(e, missing, h, s, all, at, span, start, name, other, called, module, &ty, ty2, &code, &text, &hint),
        ReportGroup.Calls => report_calls.report_calls(e, missing, h, s, all, at, span, start, name, other, called, module, &ty, ty2, &code, &text, &hint),
        ReportGroup.Moves => report_borrow.report_moves(e, missing, h, s, all, at, span, start, name, other, called, module, &ty, ty2, &code, &text, &hint),
        ReportGroup.Parallel => report_borrow.report_parallel(e, missing, h, s, all, at, span, start, name, other, called, module, &ty, ty2, &code, &text, &hint),
        ReportGroup.Formats => report_values.report_formats(e, missing, h, s, all, at, span, start, name, other, called, module, &ty, ty2, &code, &text, &hint),
        ReportGroup.Proofs => {
            report_values.report_proofs(e, ty.as_str(), &code, &text, &hint)
            None
        }
    }
    match done {
        Some(made) => return made,
        None => {}
    }
    // Rust goes by the words of the message.
    if code == Code.E0006 && hint.is_empty() {
        match report_common.place_hint(text.as_str()) {
            Some(of_place) => { hint = of_place }
            None => {
                if !text.contains("type mismatch: expected") && report_common.names_closure(text.as_str()) {
                    code = Code.E0026
                    hint.push_str(report_common.OF_CLOSURES)
                }
            }
        }
    }
    if (code == Code.E0029 || code == Code.E0027) && report_common.names_closure(text.as_str()) {
        code = Code.E0026
        if e.kind != Wrong.Allocates {
            hint.clear()
            hint.push_str(report_common.OF_CLOSURES)
        }
    }
    if hint.is_empty() { Report.new(code, text.as_str(), None, span) } else { Report.hinted(code, text.as_str(), hint.as_str(), span) }
}

enum ReportGroup {
    Loans,
    Par,
    Types,
    Values,
    Calls,
    Moves,
    Parallel,
    Formats,
    Proofs,
}

fn report_group(kind: Wrong) -> ReportGroup {
    match kind {
        Wrong.IntSuffix => ReportGroup.Types,
        Wrong.FloatSuffix => ReportGroup.Types,
        Wrong.TooLarge => ReportGroup.Types,
        Wrong.FStr => ReportGroup.Formats,
        Wrong.Undefined => ReportGroup.Types,
        Wrong.Unqualified => ReportGroup.Types,
        Wrong.StdVariant => ReportGroup.Values,
        Wrong.Twice => ReportGroup.Types,
        Wrong.OpTypes => ReportGroup.Values,
        Wrong.Arithmetic => ReportGroup.Types,
        Wrong.Bitwise => ReportGroup.Types,
        Wrong.ShiftLeft => ReportGroup.Types,
        Wrong.ShiftAmount => ReportGroup.Types,
        Wrong.Logical => ReportGroup.Types,
        Wrong.NoBool => ReportGroup.Types,
        Wrong.Branches => ReportGroup.Types,
        Wrong.Mismatch => ReportGroup.Types,
        Wrong.ReturnInDefer => ReportGroup.Types,
        Wrong.ReturnNever => ReportGroup.Types,
        Wrong.NoReturnValue => ReportGroup.Types,
        Wrong.FnReturns => ReportGroup.Calls,
        Wrong.FnEnds => ReportGroup.Calls,
        Wrong.Endless => ReportGroup.Types,
        Wrong.NoTuple => ReportGroup.Values,
        Wrong.TupleCount => ReportGroup.Values,
        Wrong.Unused => ReportGroup.Types,
        Wrong.UnusedResult => ReportGroup.Values,
        Wrong.UnusedFn => ReportGroup.Calls,
        Wrong.GuardDropped => ReportGroup.Moves,
        Wrong.NeverRuns => ReportGroup.Types,
        Wrong.SameCondition => ReportGroup.Types,
        Wrong.ComparedWithItself => ReportGroup.Types,
        Wrong.TooFar => ReportGroup.Types,
        Wrong.UselessChecked => ReportGroup.Types,
        Wrong.Hides => ReportGroup.Types,
        Wrong.NeverRead => ReportGroup.Moves,
        Wrong.NoPlace => ReportGroup.Types,
        Wrong.NoStruct => ReportGroup.Values,
        Wrong.NoField => ReportGroup.Values,
        Wrong.PrivateField => ReportGroup.Values,
        Wrong.CellField => ReportGroup.Values,
        Wrong.PartOfTemporary => ReportGroup.Types,
        Wrong.NoTupleIndex => ReportGroup.Values,
        Wrong.TupleEnds => ReportGroup.Values,
        Wrong.Immutable => ReportGroup.Moves,
        Wrong.ReadOnlyPlace => ReportGroup.Moves,
        Wrong.ChangesTemporary => ReportGroup.Types,
        Wrong.ReadOnlySlice => ReportGroup.Moves,
        Wrong.WholeElement => ReportGroup.Types,
        Wrong.ImmutableTarget => ReportGroup.Moves,
        Wrong.NoIndex => ReportGroup.Values,
        Wrong.BuiltInArgs => ReportGroup.Calls,
        Wrong.IndexType => ReportGroup.Values,
        Wrong.NoSlice => ReportGroup.Values,
        Wrong.BoundType => ReportGroup.Calls,
        Wrong.IdType => ReportGroup.Values,
        Wrong.IdField => ReportGroup.Values,
        Wrong.PartOfData => ReportGroup.Types,
        Wrong.AssignsItself => ReportGroup.Moves,
        Wrong.AssignType => ReportGroup.Moves,
        Wrong.CompoundNumber => ReportGroup.Types,
        Wrong.CompoundBits => ReportGroup.Types,
        Wrong.CompoundShift => ReportGroup.Types,
        Wrong.NoCompound => ReportGroup.Types,
        Wrong.CastArgs => ReportGroup.Calls,
        Wrong.NoCast => ReportGroup.Types,
        Wrong.CastToChar => ReportGroup.Types,
        Wrong.LossyCast => ReportGroup.Types,
        Wrong.RangeType => ReportGroup.Values,
        Wrong.EmptyRange => ReportGroup.Values,
        Wrong.NoIter => ReportGroup.Types,
        Wrong.NoTupleItem => ReportGroup.Values,
        Wrong.ItemCount => ReportGroup.Types,
        Wrong.NoLoopToBreak => ReportGroup.Types,
        Wrong.NoLoopToContinue => ReportGroup.Types,
        Wrong.BreakInDefer => ReportGroup.Types,
        Wrong.ContinueInDefer => ReportGroup.Types,
        Wrong.ErrDeferResult => ReportGroup.Values,
        Wrong.ReadOnlyBinding => ReportGroup.Moves,
        Wrong.NoColumnView => ReportGroup.Values,
        Wrong.Columns => ReportGroup.Values,
        Wrong.Pointer => ReportGroup.Values,
        Wrong.Reference => ReportGroup.Moves,
        Wrong.TryInDefer => ReportGroup.Types,
        Wrong.NoTry => ReportGroup.Types,
        Wrong.TryOption => ReportGroup.Values,
        Wrong.TryResult => ReportGroup.Values,
        Wrong.TryFailure => ReportGroup.Types,
        Wrong.NoArms => ReportGroup.Values,
        Wrong.Arms => ReportGroup.Values,
        Wrong.TwiceInPattern => ReportGroup.Values,
        Wrong.NoBoolValue => ReportGroup.Types,
        Wrong.NoIntValue => ReportGroup.Types,
        Wrong.PatternSuffix => ReportGroup.Values,
        Wrong.NoCharValue => ReportGroup.Types,
        Wrong.PatternRange => ReportGroup.Values,
        Wrong.NoTupleValue => ReportGroup.Values,
        Wrong.PatternParts => ReportGroup.Values,
        Wrong.NoEnumValue => ReportGroup.Values,
        Wrong.NoModule => ReportGroup.Types,
        Wrong.OtherModule => ReportGroup.Types,
        Wrong.OtherEnum => ReportGroup.Values,
        Wrong.OtherType => ReportGroup.Values,
        Wrong.RestOfVariant => ReportGroup.Values,
        Wrong.NamedInVariant => ReportGroup.Values,
        Wrong.VariantParts => ReportGroup.Values,
        Wrong.NoPatternName => ReportGroup.Values,
        Wrong.FieldTwice => ReportGroup.Values,
        Wrong.LeavesOut => ReportGroup.Types,
        Wrong.NotCovered => ReportGroup.Types,
        Wrong.ArmNotReached => ReportGroup.Values,
        Wrong.UsesMoved => ReportGroup.Moves,
        Wrong.UsesMovedPart => ReportGroup.Moves,
        Wrong.UsesMovedField => ReportGroup.Moves,
        Wrong.AssignsMoved => ReportGroup.Moves,
        Wrong.MovesPart => ReportGroup.Moves,
        Wrong.MovedBeforeDefer => ReportGroup.Moves,
        Wrong.MovesLent => ReportGroup.Moves,
        Wrong.MovesFromDrop => ReportGroup.Moves,
        Wrong.MovesCapture => ReportGroup.Moves,
        Wrong.MovesPartOfLent => ReportGroup.Moves,
        Wrong.MovesPlace => ReportGroup.Moves,
        Wrong.MovesIndexed => ReportGroup.Moves,
        Wrong.StaleView => ReportGroup.Loans,
        Wrong.StaleLoop => ReportGroup.Loans,
        Wrong.DropsStale => ReportGroup.Loans,
        Wrong.LeavesView => ReportGroup.Loans,
        Wrong.SharesArgument => ReportGroup.Loans,
        Wrong.SharesWithClosure => ReportGroup.Loans,
        Wrong.ParShares => ReportGroup.Loans,
        Wrong.TwoClosures => ReportGroup.Loans,
        Wrong.ChangesCaptured => ReportGroup.Loans,
        Wrong.KeepsParam => ReportGroup.Loans,
        Wrong.BoxLends => ReportGroup.Loans,
        Wrong.BoxBorrowsStr => ReportGroup.Loans,
        Wrong.ThreadLends => ReportGroup.Loans,
        Wrong.ThreadBorrowsStr => ReportGroup.Loans,
        Wrong.InsideCount => ReportGroup.Types,
        Wrong.NoClosureInside => ReportGroup.Calls,
        Wrong.NoCopyInside => ReportGroup.Moves,
        Wrong.InPlace => ReportGroup.Loans,
        Wrong.TaskSees => ReportGroup.Loans,
        Wrong.LockedCall => ReportGroup.Loans,
        Wrong.DropWaits => ReportGroup.Loans,
        Wrong.RegionCount => ReportGroup.Types,
        Wrong.RegionTypeArg => ReportGroup.Calls,
        Wrong.RegionDrops => ReportGroup.Moves,
        Wrong.RegionNoId => ReportGroup.Types,
        Wrong.RegionMoves => ReportGroup.Moves,
        Wrong.RegionLeaves => ReportGroup.Types,
        Wrong.RegionKeeps => ReportGroup.Types,
        Wrong.SpawnCount => ReportGroup.Parallel,
        Wrong.SpawnNoClosure => ReportGroup.Parallel,
        Wrong.SpawnInout => ReportGroup.Parallel,
        Wrong.SpawnParams => ReportGroup.Parallel,
        Wrong.SpawnReturns => ReportGroup.Parallel,
        Wrong.SpawnBorrows => ReportGroup.Parallel,
        Wrong.SpawnResult => ReportGroup.Parallel,
        Wrong.TaskLends => ReportGroup.Parallel,
        Wrong.SpawnAddress => ReportGroup.Parallel,
        Wrong.SpawnInner => ReportGroup.Parallel,
        Wrong.SpawnCaptures => ReportGroup.Parallel,
        Wrong.ParPair => ReportGroup.Par,
        Wrong.ParBounds => ReportGroup.Par,
        Wrong.ParGrain => ReportGroup.Par,
        Wrong.ParBind => ReportGroup.Par,
        Wrong.ParOver => ReportGroup.Par,
        Wrong.ParElement => ReportGroup.Par,
        Wrong.ParPartsCount => ReportGroup.Par,
        Wrong.ParPartsMark => ReportGroup.Par,
        Wrong.ParPartsOf => ReportGroup.Par,
        Wrong.ParPartsFixed => ReportGroup.Par,
        Wrong.ParPartsType => ReportGroup.Par,
        Wrong.ParPartsSend => ReportGroup.Par,
        Wrong.ParChunkSize => ReportGroup.Par,
        Wrong.ParOffsets => ReportGroup.Par,
        Wrong.ParOffsetsBind => ReportGroup.Par,
        Wrong.ParPartsUsed => ReportGroup.Par,
        Wrong.ParReduceSend => ReportGroup.Par,
        Wrong.ParReduceCopy => ReportGroup.Par,
        Wrong.ParNumeric => ReportGroup.Par,
        Wrong.ParOperator => ReportGroup.Par,
        Wrong.ParOperatorTakes => ReportGroup.Par,
        Wrong.ParOperatorKind => ReportGroup.Par,
        Wrong.ParYields => ReportGroup.Par,
        Wrong.ParBreak => ReportGroup.Par,
        Wrong.ParReturn => ReportGroup.Par,
        Wrong.ParTry => ReportGroup.Par,
        Wrong.ParAddress => ReportGroup.Par,
        Wrong.ParShared => ReportGroup.Par,
        Wrong.ParEvery => ReportGroup.Par,
        Wrong.ParOwn => ReportGroup.Par,
        Wrong.ParNoIndex => ReportGroup.Par,
        Wrong.ParStrides => ReportGroup.Par,
        Wrong.ParReaches => ReportGroup.Par,
        Wrong.CapturesElement => ReportGroup.Calls,
        Wrong.NoVariant => ReportGroup.Values,
        Wrong.NeedsValues => ReportGroup.Types,
        Wrong.UnknownArgs => ReportGroup.Calls,
        Wrong.UnknownArg => ReportGroup.Calls,
        Wrong.UnknownStruct => ReportGroup.Values,
        Wrong.HidesType => ReportGroup.Values,
        Wrong.CannotMake => ReportGroup.Types,
        Wrong.FieldCount => ReportGroup.Values,
        Wrong.ValueCount => ReportGroup.Types,
        Wrong.SomeNamed => ReportGroup.Values,
        Wrong.NoFieldOn => ReportGroup.Values,
        Wrong.NoFieldOnVariant => ReportGroup.Values,
        Wrong.DuplicateField => ReportGroup.Values,
        Wrong.FieldType => ReportGroup.Values,
        Wrong.PartMismatch => ReportGroup.Types,
        Wrong.EmptyArray => ReportGroup.Values,
        Wrong.UndefinedFn => ReportGroup.Calls,
        Wrong.NamedArgs => ReportGroup.Calls,
        Wrong.ArgCount => ReportGroup.Calls,
        Wrong.NeedsInout => ReportGroup.Moves,
        Wrong.NeedsMove => ReportGroup.Moves,
        Wrong.UnexpectedInout => ReportGroup.Moves,
        Wrong.ProgramStart => ReportGroup.Types,
        Wrong.UnsafeCall => ReportGroup.Calls,
        Wrong.UnsafeC => ReportGroup.Types,
        Wrong.UnsafeUnion => ReportGroup.Types,
        Wrong.UnsafeGlobal => ReportGroup.Types,
        Wrong.CTypeArgs => ReportGroup.Calls,
        Wrong.NoTypeArgs => ReportGroup.Calls,
        Wrong.FnTypeArgs => ReportGroup.Calls,
        Wrong.UnknownFnArg => ReportGroup.Calls,
        Wrong.PtrOf => ReportGroup.Types,
        Wrong.UselessForCall => ReportGroup.Calls,
        Wrong.CallsDrop => ReportGroup.Moves,
        Wrong.NoFunctionOn => ReportGroup.Types,
        Wrong.OldFromUtf8 => ReportGroup.Types,
        Wrong.FilledCount => ReportGroup.Types,
        Wrong.FilledType => ReportGroup.Values,
        Wrong.FilledElement => ReportGroup.Types,
        Wrong.MakesIo => ReportGroup.Types,
        Wrong.UnknownTypeArg => ReportGroup.Calls,
        Wrong.PrivateMethod => ReportGroup.Calls,
        Wrong.Ambiguous => ReportGroup.Types,
        Wrong.UnknownMethod => ReportGroup.Calls,
        Wrong.NoLenOfText => ReportGroup.Types,
        Wrong.NotIterator => ReportGroup.Types,
        Wrong.UnsafeMethod => ReportGroup.Calls,
        Wrong.MethodCount => ReportGroup.Calls,
        Wrong.MethodTypeArgs => ReportGroup.Calls,
        Wrong.UnknownMethodArg => ReportGroup.Calls,
        Wrong.WholeReceiver => ReportGroup.Types,
        Wrong.ImmutableReceiver => ReportGroup.Moves,
        Wrong.CopyArgs => ReportGroup.Moves,
        Wrong.NoCopyMethod => ReportGroup.Moves,
        Wrong.ReadOnlyElement => ReportGroup.Moves,
        Wrong.ReadOnlyLent => ReportGroup.Moves,
        Wrong.TakesColumn => ReportGroup.Values,
        Wrong.NoOperator => ReportGroup.Types,
        Wrong.NoUnary => ReportGroup.Types,
        Wrong.IndexTraitType => ReportGroup.Calls,
        Wrong.NewValueReturned => ReportGroup.Types,
        Wrong.PlaceType => ReportGroup.Values,
        Wrong.WholeReturned => ReportGroup.Moves,
        Wrong.ByValue => ReportGroup.Moves,
        Wrong.PassedOn => ReportGroup.Types,
        Wrong.RequiresBool => ReportGroup.Proofs,
        Wrong.RequiresUsize => ReportGroup.Proofs,
        Wrong.NoProof => ReportGroup.Proofs,
        Wrong.NoProofNotEqual => ReportGroup.Proofs,
        Wrong.NoProofValue => ReportGroup.Proofs,
        Wrong.NoProofElement => ReportGroup.Proofs,
        Wrong.NoParam => ReportGroup.Proofs,
        Wrong.NoNumber => ReportGroup.Proofs,
        Wrong.NoLen => ReportGroup.Proofs,
        Wrong.TooLargeToProve => ReportGroup.Proofs,
        Wrong.NeedsParamType => ReportGroup.Values,
        Wrong.ClosureForC => ReportGroup.Calls,
        Wrong.TwiceParam => ReportGroup.Types,
        Wrong.TwiceCaptured => ReportGroup.Calls,
        Wrong.CapturesUndefined => ReportGroup.Calls,
        Wrong.CapturesImmutable => ReportGroup.Moves,
        Wrong.CapturesFrozen => ReportGroup.Calls,
        Wrong.ReadOnlyCapture => ReportGroup.Moves,
        Wrong.MovesBorrowed => ReportGroup.Moves,
        Wrong.MovesCaptured => ReportGroup.Moves,
        Wrong.CapturesCaptured => ReportGroup.Calls,
        Wrong.ClosureReturns => ReportGroup.Calls,
        Wrong.NoCallable => ReportGroup.Calls,
        Wrong.InoutCallable => ReportGroup.Moves,
        Wrong.OtherCallable => ReportGroup.Calls,
        Wrong.NoFunction => ReportGroup.Types,
        Wrong.BoxedArgCount => ReportGroup.Calls,
        Wrong.RequiresValue => ReportGroup.Types,
        Wrong.UnsafeValue => ReportGroup.Types,
        Wrong.NeverValue => ReportGroup.Types,
        Wrong.PlaceValue => ReportGroup.Types,
        Wrong.CallbackType => ReportGroup.Calls,
        Wrong.BoxesOther => ReportGroup.Calls,
        Wrong.BoxBorrows => ReportGroup.Moves,
        Wrong.BoxInout => ReportGroup.Moves,
        Wrong.BoxKeepsIo => ReportGroup.Calls,
        Wrong.MayChange => ReportGroup.Types,
        Wrong.NotSureMarker => ReportGroup.Types,
        Wrong.CapturedNoMarker => ReportGroup.Calls,
        Wrong.IterCount => ReportGroup.Types,
        Wrong.IterNumber => ReportGroup.Types,
        Wrong.IterInout => ReportGroup.Moves,
        Wrong.IterParams => ReportGroup.Types,
        Wrong.IterParamType => ReportGroup.Values,
        Wrong.NoOtherIter => ReportGroup.Types,
        Wrong.ChainItem => ReportGroup.Types,
        Wrong.NoSum => ReportGroup.Types,
        Wrong.NoOption => ReportGroup.Values,
        Wrong.CollectArgs => ReportGroup.Calls,
        Wrong.CollectUnknown => ReportGroup.Types,
        Wrong.CollectLent => ReportGroup.Types,
        Wrong.CollectNoList => ReportGroup.Types,
        Wrong.VectorLoop => ReportGroup.Values,
        Wrong.Lanes => ReportGroup.Values,
        Wrong.AtComptime => ReportGroup.Types,
        Wrong.OutOfArray => ReportGroup.Values,
        Wrong.OutOfTable => ReportGroup.Types,
        Wrong.SaysError => ReportGroup.Values,
        Wrong.RuntimeOnly => ReportGroup.Types,
        Wrong.RuntimeVar => ReportGroup.Types,
        Wrong.ConstantCircle => ReportGroup.Moves,
        Wrong.ConstantType => ReportGroup.Moves,
        Wrong.ParamValue => ReportGroup.Types,
        Wrong.LengthValue => ReportGroup.Types,
        Wrong.AppliedName => ReportGroup.Calls,
        Wrong.CollectOther => ReportGroup.Types,
        Wrong.FStrMethod => ReportGroup.Formats,
        Wrong.FormatCount => ReportGroup.Formats,
        Wrong.FormatArg => ReportGroup.Formats,
        Wrong.NotInteger => ReportGroup.Formats,
        Wrong.NotFloat => ReportGroup.Formats,
        Wrong.NoFormat => ReportGroup.Formats,
        Wrong.NoFormatTrait => ReportGroup.Formats,
        Wrong.Allocates => ReportGroup.Formats,
        Wrong.Placeholder => ReportGroup.Formats,
        Wrong.RegionTypes => ReportGroup.Values,
        Wrong.FormatTuple => ReportGroup.Formats,
        Wrong.FormatInout => ReportGroup.Formats,
        Wrong.FormatTarget => ReportGroup.Formats,
    }
}

// The KS side of `run.py`, which puts this next to the sources of `compiler/`.
//
//     new lower PACK    the MIR of each program: `== PATH`, then for each function `fn NAME` with the lines of `mir_text.ks`, `open NAME`
//                       with a tab and the reason, `goals NAME` with what the prover finds, or `same NAME` if it is as in the last program that has it. `last NAME` in front of that, with how many loops have a copy and how many regions stay, is
//                       the function as code generation gets it, if that is another one. `waits NAME` is where that waits. `unchecked` if sema leaves something open
//     new alter PACK    damages each proof in many ways, and says how many of these the check of proofs finds: see `alter.ks`
//     new errors PACK   the errors of each program that need MIR: `== PATH`, then `error MODULE START END CODE`, the message and the hint with
//                       tabs, in their order. In a program without other errors in front of that the same with `access` for each check that is
//                       left, also those that are meant, with `meant` or `not`
//     new time FILE     seven times: milliseconds to lower this program, and how often that asks for memory. Then how many
//                       functions these are, how many are open and not in the time, and how many instructions they have, and then the
//                       milliseconds that the prover takes for each, and its number of goals

use alter.Alter
use base.errors.Report
use base.names
use base.names.Names
use check.hir.Body
use check.heads.Heads
use check.heads.Sources
use check.decls
use check.hidden
use check.program
use check.BodyState
use inputs.read_files
use mir.alias
use mir.alias.Aliases
use mir.form.Op
use mir.form.Unit
use mir.known
use mir.lower.Lowering
use mir.program.InnerKind
use mir.program.Made
use mir.program.Program
use mir.program.Work
use mir.summaries
use mir.summaries.Summaries
use mir.summaries.Walk
use mir.verify
use mir_text
use same_unit
use finish.finish.Finisher
use finish.frames.Frames
use finish.waits
use prove.errors
use prove.promises.Promises
use prove.prover.Goal
use prove.prover.Prover
use prove.unproven
use parse.loader
use parse.std_files
use parse.std_files.StdFile
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE
use type_text
use type_text.Reader

// From the folder in which `run.py` starts this.
comptime let STD: Str = "crates/ks_sema/src/std"

fn load_std(io: Io, inout all: Names) -> List[StdFile] {
    std_files.load(io, STD, true, &all)
}

// `drop TYPE` for the one that drops a value.
fn push_name(reader: Reader, p: Program, u: Unit, inout buf: String) {
    if u.body != NONE { return mir_text.push_name(reader, p, u.item, &buf) }
    buf.push_str("drop ")
    reader.push_text(u.item, &buf)
}

// `does NAME`, the letters of what it does itself, `r` if one that it calls can come back to it, and for each parameter a number of its marks. Then what
// LLVM hears: a number for each parameter, and the lists that stay apart, `PARAMETER`, `PARAMETER.FIELD` or `PARAMETER:COLUMN`.
fn push_summary(p: Program, s: Summaries, facts: Aliases, made: Made, unit: u32, name: Str, inout buf: String) {
    buf.write_format(f"does {name}\t")
    if s.does(unit, NONE, summaries.WAITS) { buf.push('w') }
    if s.does(unit, NONE, summaries.STARTS) { buf.push('s') }
    if s.does(unit, NONE, summaries.ACTS) { buf.push('a') }
    let u = made.units[checked unit.to_usize()]
    for i in 0..u.ins.count {
        let ins = made.lists.instruction(u, i)
        if ins.op != Op.Call && ins.op != Op.Spawn { continue }
        let callee = s.unit_of(made.lists.function(u, if ins.op == Op.Call { ins.b } else { made.lists.number(u, ins.c + 1) }))
        if callee != NONE && s.comes_back(unit, callee) {
            buf.push('r')
            break
        }
    }
    buf.push('\t')
    for i in 0..u.params {
        var marks = 0
        for mark in [summaries.CHANGES_LENGTH, summaries.WRITES, summaries.TRADES][..] { if s.does(unit, i, mark) { marks += mark.to_i64() } }
        buf.write_format(f"{marks}")
    }
    buf.push('\t')
    let at = unit.to_usize()
    let first = if at == 0 { (0u32, 0u32) } else { (facts.param_ends[checked at - 1], facts.apart_ends[checked at - 1]) }
    for of in facts.params[checked first.0.to_usize()..facts.param_ends[checked at].to_usize()] { buf.write_format(f"{of}") }
    buf.push('\t')
    for of in facts.apart[checked first.1.to_usize()..facts.apart_ends[checked at].to_usize()] {
        if of.field != NONE { buf.write_format(f"{of.param}.{of.field} ") } else if p.has(of.ty, known.HAS_COLUMNS) {
            for i in 0..alias.columns(p, of.ty) { buf.write_format(f"{of.param}:{i} ") }
        } else { buf.write_format(f"{of.param} ") }
    }
    buf.push('\n')
}

fn push_program(inout reader: Reader, move p: Program, s: Sources, inout l: Lowering, inout made: Made, inout alone: Made, inout known: Map[String, String], inout prover: Prover, peels: bool, inout buf: String) {
    made.clear()
    made.lower(p, s, &l, true)
    made.lower_drops(p, &l)
    // Each instance by itself has to be the same.
    alone.clear()
    alone.lower(p, s, &l, false)
    alone.lower_drops(p, &l)
    let is_same = alone.units.len() == made.units.len() && alone.open.len() == made.open.len()
    if !is_same { buf.write_format(f"wrong all\t{alone.units.len()} units and {alone.open.len()} open alone, and {made.units.len()} and {made.open.len()} together\n") }
    buf.write_format(f"shared {made.shared} {made.units.len()} {made.lists.ins.len()} {alone.lists.ins.len()}\n")
    var wrongs = List[String].new()
    for u in made.units { wrongs.push(verify.check(p, made.lists, u).unwrap_or("").to_string()) }
    var walk = Walk.new(p)
    let summaries = Summaries.of(p, made.lists, made.units, &walk)
    let facts = Aliases.of(p, made.lists, made.units, summaries, walk)
    for i in 0..made.units.len() {
        if !wrongs[checked i].is_empty() { continue }
        match summaries.wrong(p, made.lists, made.units, i.wrapping_to_u32(), &walk) {
            Some(wrong) => { wrongs[checked i] = wrong.to_string() }
            None => {}
        }
    }
    // What the prover finds, and where that of each unit ends.
    let promises = Promises.of(p, s, reader.all)
    var goals = List[Goal].new()
    var ends = List[usize].new()
    var finisher = Finisher.new(p, made.units)
    var frames = Frames.new()
    var waits = List[String].new()
    // The units in front of code generation, with how many copies of loops and kept regions each has.
    var finished = List[(Unit, usize, usize)].new()
    prover.start_program(p, made.lists, made.units, summaries)
    for i in 0..made.units.len() {
        if wrongs[checked i].is_empty() {
            prover.prove_unit(p, s, made.lists, made.units, i.wrapping_to_u32(), summaries, promises)
            for of in prover.goals { goals.push(move of) }
            prover.check_unit(p, made.lists, made.units[i], summaries)
            match prover.wrongs.iter().next() {
                Some((what, block)) => { wrongs.set(checked i, f"the check of proofs: {what} in block {block}".to_string()) }
                None => {}
            }
            let last = finisher.finish(p, s, &made.lists, made.units, i.wrapping_to_u32(), summaries, promises, &prover)
            if wrongs[checked i].is_empty() {
                match prover.wrongs.iter().next() {
                    Some((what, block)) => { wrongs.set(checked i, f"the check of proofs in a copy of a loop: {what} in block {block}".to_string()) }
                    None => {}
                }
                match verify.check(p, made.lists, last) {
                    Some(wrong) => { wrongs.set(checked i, f"finished: {wrong}".to_string()) }
                    None => {}
                }
            }
            let peeled = if wrongs[checked i].is_empty() { finisher.peel(p, s, &made.lists, last, made.units, i.wrapping_to_u32(), summaries) } else { last }
            match verify.check(p, made.lists, peeled) {
                Some(wrong) => { if wrongs[checked i].is_empty() { wrongs.set(checked i, f"with its base case: {wrong}".to_string()) } }
                None => {}
            }
            if finisher.peeled != 0 { buf.write_format(f"peeled {i}\t{finisher.peeled}\n") }
            finished.push((if peels { peeled } else { last }, finisher.copied, finisher.kept))
        } else {
            finished.push((made.units[i], 0, 0))
        }
        ends.push(goals.len())
        var text = String.new()
        frames.find(p, made.lists, finished[checked i].0, summaries)
        if !frames.points.is_empty() { push_waits(frames, finished[checked i].0, &text) }
        waits.push(move text)
    }
    var rest = p
    swap(&reader.heads, &rest.checked_program.heads)
    reader.start_program()
    for (i, m) in s.program.modules.iter().enumerate() { let _ = reader.modules.insert(m.name.copy(), i.wrapping_to_u32() + 1) }
    reader.columns.clear()
    for id in 0..reader.heads.decls.rows.len().wrapping_to_u32() {
        if reader.heads.decls.rows[checked id.to_usize()].kind == NodeKind.Type && reader.heads.has_attribute(s, id, names.SOA) { let _ = reader.columns.insert(id) }
    }
    type_text.name_closures(&reader, s)
    // Each instance of a function has its own.
    reader.owners.clear()
    for of in rest.inners { if of.kind == InnerKind.Closure { let _ = reader.owners.insert(of.ty, of.item) } }
    for (i, u) in made.units.iter().enumerate() {
        match if is_same { same_unit.difference(made.lists, u, alone.lists, alone.units[checked i]) } else { None } {
            Some(wrong) => {
                buf.push_str("wrong ")
                push_name(reader, rest, u, &buf)
                buf.write_format(f"\tnot as by itself: {wrong}\n")
                continue
            }
            None => {}
        }
        if !wrongs[checked i].is_empty() {
            buf.push_str("wrong ")
            push_name(reader, rest, u, &buf)
            buf.write_format(f"\t{wrongs[checked i]}\n")
            continue
        }
        var name = String.new()
        push_name(reader, rest, u, &name)
        push_summary(rest, summaries, facts, made, i.wrapping_to_u32(), name.as_str(), &buf)
        let found = goals[checked (if i == 0 { 0 } else { ends[checked i - 1] })..ends[checked i]]
        var text = String.new()
        if u.body == NONE {
            let no_body = Body.new(NONE)
            mir_text.push(reader, rest, s.file(0), tree.Part(token: 0, nodes: 0, node_count: 0, extra: 0, extra_count: 0, inner: 0, members: 0, close: 0), 0, no_body, made.lists, u, &text)
        } else {
            let at = reader.heads.spot(s, rest.checked_program.bodies.bodies[checked u.body.to_usize()].row)
            mir_text.push_goals(reader, s.file(at.which), at.part, type_text.start_of(s, at.which), rest.nodes_of(u.body, u.inner), made.lists, u, name.as_str(), found, &buf)
            mir_text.push(reader, rest, s.file(at.which), at.part, type_text.start_of(s, at.which), rest.nodes_of(u.body, u.inner), made.lists, u, &text)
        }
        let (last, copied, kept) = finished[checked i]
        if u.body != NONE && last.ins.first != u.ins.first {
            let at = reader.heads.spot(s, rest.checked_program.bodies.bodies[checked u.body.to_usize()].row)
            buf.write_format(f"last {name}\t{copied}\t{kept}\n")
            mir_text.push(reader, rest, s.file(at.which), at.part, type_text.start_of(s, at.which), rest.nodes_of(u.body, u.inner), made.lists, last, &buf)
        }
        if !waits[checked i].is_empty() { buf.write_format(f"waits {name}\t{waits[checked i]}\n") }
        let is_same = match known.get(name.as_str()) {
            Some(before) => before == text,
            None => false,
        }
        if is_same {
            buf.write_format(f"same {name}\n")
            continue
        }
        buf.write_format(f"fn {name}\n{text}")
        let _ = known.insert(move name, move text)
    }
    for of in made.open {
        buf.push_str("open ")
        mir_text.push_name(reader, rest, of.work.item, &buf)
        buf.write_format(f"\tnode {of.node}\n")
    }
    swap(&reader.heads, &rest.checked_program.heads)
}

// `waits NAME`, how many locals there are, the pinned ones, and for each point `park`, `call` or `group` with the others that live across it.
fn push_waits(frames: Frames, u: Unit, inout buf: String) {
    buf.write_format(f"{u.locals.count}\t")
    for (i, is_pinned) in frames.pinned.iter().enumerate() { if is_pinned { buf.write_format(f"{i} ") } }
    for of in frames.points {
        buf.push_str(if of.ends_group { "\tgroup" } else if of.callee == NONE { "\tpark" } else { "\tcall" })
        for local in frames.live[checked of.first.to_usize()..(of.first + of.count).to_usize()] { if !frames.pinned[checked local.to_usize()] { buf.write_format(f" {local}") } }
    }
}

fn push_report(word: Str, of: (usize, Report), inout buf: String) {
    // Rust has no number for std.
    if of.0 == waits.IN_STD { buf.write_format(f"{word} -1") } else { buf.write_format(f"{word} {of.0}") }
    buf.write_format(f" {of.1.span.start} {of.1.span.end} {of.1.code}\t{of.1.message}\t")
    match of.1.hint {
        Some(hint) => buf.push_str(hint.as_str()),
        None => {}
    }
    buf.push('\n')
}

fn show_errors(io: Io, path: Str) {
    var all = Names.new()
    let std = load_std(io, &all)
    var s = Sources(std: std, program: loader.Program(modules: List.new(), errors: List.new()))
    var l = Lowering.new()
    var made = Made.new()
    var prover = Prover.new()
    var buf = String.new()
    for input in read_files(io, path).unwrap().into_iter() {
        s.program = loader.load(io, input.0.as_str(), input.1.copy(), &all)
        if !s.program.errors.is_empty() { continue }
        var checked_program = program.check_program(s, all)
        var others = List[(usize, Report)].new()
        swap(&others, &checked_program.reports)
        hidden.add(&checked_program.heads, &checked_program.bodies, s)
        let p = Program.of(move checked_program, s)
        buf.clear()
        buf.write_format(f"== {input.0}\n")
        var reports = List[(usize, Report)].new()
        if others.is_empty() || errors.has_whole_types(p) {
            made.clear()
            made.lower(p, s, &l, true)
            made.lower_drops(p, &l)
            var walk = Walk.new(p)
            let summaries = Summaries.of(p, made.lists, made.units, &walk)
            let found = errors.find(p, s, all, made, summaries, &prover)
            if others.is_empty() {
                for of in found { push_report(if of.is_meant { "access meant" } else { "access not" }, (of.module, unproven.report(of)), &buf) }
                reports = unproven.reports(move found)
                // Only then, as in Rust: a function without its checks is not looked at further.
                if reports.is_empty() { reports = waits.find(p, s, all, made, summaries) }
            } else { reports = errors.in_rest(p, s, all, made, summaries, move found, move others) }
        } else { reports = move others }
        for of in reports { push_report("error", of, &buf) }
        io.print(buf.as_str())
    }
}

fn time(io: Io, path: Str) {
    var all = Names.new()
    let std = load_std(io, &all)
    let text = io.read_file(path).unwrap()
    let s = Sources(std: std, program: loader.load(io, path, move text, &all))
    assert(s.program.errors.is_empty())
    var checked_program = program.check_program(s, all)
    assert(checked_program.reports.is_empty())
    hidden.add(&checked_program.heads, &checked_program.bodies, s)
    let first = io.now()
    var p = Program.of(move checked_program, s)
    let before = io.now().since(first).as_nanos().to_f64() / 1000000.0
    var l = Lowering.new()
    var made = Made.new()
    made.lower(p, s, &l, true)
    let open = made.open.len()
    // Rust lowers only these too.
    var works = List[Work].new()
    var next = 0usize
    for work in p.works {
        if next == made.units.len() || made.units[next].item != work.item { continue }
        next += 1
        works.push(move work)
    }
    p.works = move works
    for _ in 0..7 {
        made.clear()
        let count = alloc_count()
        let start = io.now()
        made.lower(p, s, &l, true)
        let end = io.now()
        io.println(f"{end.since(start).as_nanos().to_f64() / 1000000.0}\t{alloc_count() - count}")
    }
    let units = made.units.len()
    var best = (1.0e9, 1.0e9)
    for _ in 0..7 {
        made.clear()
        made.lower(p, s, &l, true)
        let start = io.now()
        made.lower_drops(p, &l)
        let middle = io.now()
        var walk = Walk.new(p)
        let all = Summaries.of(p, made.lists, made.units, &walk)
        let facts = Aliases.of(p, made.lists, made.units, all, walk)
        let end = io.now()
        assert(facts.param_ends.len() == made.units.len())
        assert(all.all.len() == made.units.len() + 3)
        let (drops, last) = (middle.since(start).as_nanos().to_f64() / 1000000.0, end.since(middle).as_nanos().to_f64() / 1000000.0)
        if drops < best.0 { best.0 = drops }
        if last < best.1 { best.1 = last }
    }
    io.println(f"{units} functions, {open} open, {made.lists.ins.len()} instructions, {made.shared} functions share their code")
    var walk = Walk.new(p)
    let all_summaries = Summaries.of(p, made.lists, made.units, &walk)
    let promises = Promises.of(p, s, all)
    var prover = Prover.new()
    var least = List[f64].filled(made.units.len(), 1.0e9)
    var least_check = List[f64].filled(made.units.len(), 1.0e9)
    var goals = List[usize].filled(made.units.len(), 0)
    for _ in 0..7 {
        prover.start_program(p, made.lists, made.units, all_summaries)
        for i in 0..made.units.len() {
            let start = io.now()
            prover.prove_unit(p, s, made.lists, made.units, i.wrapping_to_u32(), all_summaries, promises)
            let took = io.now().since(start).as_nanos().to_f64() / 1000000.0
            if took < least[checked i] { least.set(checked i, took) }
            let again = io.now()
            prover.check_unit(p, made.lists, made.units[i], all_summaries)
            let checked_in = io.now().since(again).as_nanos().to_f64() / 1000000.0
            assert(prover.wrongs.is_empty())
            if checked_in < least_check[checked i] { least_check.set(checked i, checked_in) }
            goals.set(checked i, prover.goals.len())
        }
    }
    io.println(f"not in this: {before} ms for what is asked about the program before, {best.0} ms for {made.units.len() - units} functions that drop, {best.1} ms for the summaries")
    io.println(f"the check asked for {prover.asked / 7} proofs")
    for i in 0..made.units.len() { io.println(f"{least[checked i]}\t{goals[checked i]}\t{least_check[checked i]}") }
}

// All functions of the programs with their proofs, damaged one after the other.
fn alter(io: Io, pack: Str) {
    var all = Names.new()
    let std = load_std(io, &all)
    var s = Sources(std: std, program: loader.Program(modules: List.new(), errors: List.new()))
    var l = Lowering.new()
    var made = Made.new()
    var prover = Prover.new()
    var found = Alter.new()
    for input in read_files(io, pack).unwrap().into_iter() {
        s.program = loader.load(io, input.0.as_str(), input.1.copy(), &all)
        var checked_program = program.check_program(s, all)
        assert(checked_program.reports.is_empty())
        hidden.add(&checked_program.heads, &checked_program.bodies, s)
        let p = Program.of(move checked_program, s)
        made.clear()
        made.lower(p, s, &l, true)
        var walk = Walk.new(p)
        let summaries = Summaries.of(p, made.lists, made.units, &walk)
        let promises = Promises.of(p, s, all)
        prover.start_program(p, made.lists, made.units, summaries)
        for (i, u) in made.units.iter().enumerate() {
            prover.prove_unit(p, s, made.lists, made.units, i.wrapping_to_u32(), summaries, promises)
            // Not those of std.
            if u.body == NONE || p.checked_program.heads.decls.module(p.checked_program.heads.decls.rows[checked p.checked_program.bodies.bodies[checked u.body.to_usize()].row.to_usize()]) == decls.STD { continue }
            let name = f"{input.0} {i}".to_string()
            found.unit(&prover, p, made.lists, u, summaries, name.as_str())
        }
    }
    var buf = String.new()
    found.show(&buf)
    io.print(buf.as_str())
    io.print(found.text.as_str())
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    assert(args.len() == 3)
    if args[1].as_str() == "time" { return time(io, args[2].as_str()) }
    if args[1].as_str() == "errors" { return show_errors(io, args[2].as_str()) }
    if args[1].as_str() == "alter" { return alter(io, args[2].as_str()) }
    // `peel` also gives the base cases of recursions, which Rust leaves to a pass of LLVM. `lower` only checks these units.
    assert(args[1].as_str() == "lower" || args[1].as_str() == "peel")
    var all = Names.new()
    let std = load_std(io, &all)
    var s = Sources(std: std, program: loader.Program(modules: List.new(), errors: List.new()))
    var reader = Reader.new(Heads.new(decls.enter(s.std, s.program)), Names.new())
    var l = Lowering.new()
    var (made, alone) = (Made.new(), Made.new())
    var known = Map[String, String].new()
    var prover = Prover.new()
    var buf = String.new()
    for input in read_files(io, args[2].as_str()).unwrap().into_iter() {
        buf.clear()
        s.program = loader.load(io, input.0.as_str(), input.1.copy(), &all)
        if !s.program.errors.is_empty() { continue }
        var checked_program = program.check_program(s, all)
        if !checked_program.reports.is_empty() { continue }
        hidden.add(&checked_program.heads, &checked_program.bodies, s)
        buf.write_format(f"== {input.0}\n")
        // Then it is not known whether the program is right.
        if checked_program.bodies.states.iter().any(fn(state) => state == BodyState.Open) { buf.push_str("unchecked\n") }
        let p = Program.of(move checked_program, s)
        swap(&reader.all, &all)
        push_program(&reader, move p, s, &l, &made, &alone, &known, &prover, args[1].as_str() == "peel", &buf)
        swap(&reader.all, &all)
        io.print(buf.as_str())
    }
}

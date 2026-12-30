// The KS side of `run.py`, which puts this next to the sources of `compiler/`.
//
//     new lower PACK    the MIR of each program: `== PATH`, then for each function `fn NAME` with the lines of `mir_text.ks`, `open NAME`
//                       with a tab and the reason, `goals NAME` with what the prover finds, or `same NAME` if it is as in the last program that has it. `last NAME` in front of that, with how many loops have a copy and how many regions stay, is
//                       the function as code generation gets it, if that is another one. `waits NAME` is where that waits. `unchecked` if sema leaves something open
//     new alter PACK    damages each proof in many ways, and says how many of these the check of proofs finds: see `alter.ks`
//     new errors PACK   the errors of each program that need MIR: `== PATH`, then `error MODULE START END CODE`, the message and the hint with
//                       tabs, in their order. In a program without other errors in front of that the same with `access` for each check that is
//                       left, also those that are meant, with `meant` or `not`
//     new edits PACK    checks programs again after changes, as `new edits` of `bench/sema` does, and says for each one if all is as from the start: MIR,
//                       summaries, proofs, memory, finished units and errors. Then how many units were lowered and proven, and the microseconds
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
use check.program.Checked
use std.time.Instant
use check.BodyState
use inputs.read_files
use mir.alias
use mir.alias.Aliases
use mir.form.Op
use mir.form.Unit
use mir.known
use mir.program.InnerKind
use mir.program.Made
use mir.program.Program
use mir.same_unit
use mir.summaries
use mir.summaries.Summaries
use mir.summaries.Walk
use mir.verify
use mir_text
use finish.frames.Frames
use finish.middle.Middle
use finish.waits
use prove.promises.Promises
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
    std_files.load(io, STD, "windows", &all)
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
        let ins = made.lists(unit.to_usize()).instruction(u, i)
        if ins.op != Op.Call && ins.op != Op.Spawn { continue }
        let callee = s.unit_of(made.lists(unit.to_usize()).function(u, if ins.op == Op.Call { ins.b } else { made.lists(unit.to_usize()).number(u, ins.c + 1) }))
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

// What `alone` made of the same program, each instance by itself, has to be the same.
fn compare_alone(middle: Middle, alone: Middle, inout wrongs: List[String], inout buf: String) {
    var counts = (0usize, 0usize)
    for of in middle.made.stores { counts.0 += of.ins.len() }
    for of in alone.made.stores { counts.1 += of.ins.len() }
    buf.write_format(f"shared {middle.shared} {middle.made.units.len()} {counts.0} {counts.1}\n")
    if alone.made.units.len() != middle.made.units.len() || alone.made.open.len() != middle.made.open.len() {
        return buf.write_format(f"wrong all\t{alone.made.units.len()} units and {alone.made.open.len()} open alone, and {middle.made.units.len()} and {middle.made.open.len()} together\n")
    }
    for (i, u) in middle.made.units.iter().enumerate() {
        match same_unit.difference(middle.made.lists(i), u, alone.made.lists(i), alone.made.units[checked i]) {
            Some(wrong) => { wrongs.set(checked i, f"not as by itself: {wrong}".to_string()) }
            None => {}
        }
    }
}

// What is wrong in each unit, in what is known about it, or in the finished one.
fn wrongs_of(p: Program, middle: Middle, inout walk: Walk) -> List[String] {
    var all = List[String].new()
    walk.start_program(p)
    for (i, u) in middle.made.units.iter().enumerate() {
        var wrong = verify.check(p, middle.made.lists(i), u).unwrap_or("").to_string()
        if wrong.is_empty() { wrong = middle.summaries.wrong(p, middle.made.lists(i), u, i.wrapping_to_u32(), &walk).unwrap_or("").to_string() }
        if wrong.is_empty() {
            match verify.check(p, middle.lists_of(i), middle.done[checked i].last) {
                Some(of) => { wrong = f"finished: {of}".to_string() }
                None => {}
            }
        }
        all.push(move wrong)
    }
    for of in middle.wrongs { all.set(checked of.0.to_usize(), of.1.copy()) }
    all
}

fn push_program(inout reader: Reader, inout rest: Program, s: Sources, middle: Middle, wrongs: List[String], inout frames: Frames, inout known: Map[String, String], inout buf: String) {
    var waits = List[String].new()
    for i in 0..middle.made.units.len() {
        var text = String.new()
        if wrongs[checked i].is_empty() {
            frames.find(rest, middle.lists_of(i), middle.done[checked i].last, middle.summaries)
            if !frames.points.is_empty() { push_waits(frames, middle.done[checked i].last, &text) }
        }
        waits.push(move text)
    }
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
    for (i, u) in middle.made.units.iter().enumerate() {
        if !wrongs[checked i].is_empty() {
            buf.push_str("wrong ")
            push_name(reader, rest, u, &buf)
            buf.write_format(f"\t{wrongs[checked i]}\n")
            continue
        }
        var name = String.new()
        push_name(reader, rest, u, &name)
        push_summary(rest, middle.summaries, middle.facts, middle.made, i.wrapping_to_u32(), name.as_str(), &buf)
        let found = middle.goals_of(i)
        var text = String.new()
        if u.body == NONE {
            let no_body = Body.new(NONE)
            mir_text.push(reader, rest, s.file(0), tree.Part(token: 0, nodes: 0, node_count: 0, extra: 0, extra_count: 0, inner: 0, members: 0, close: 0), 0, no_body, middle.made.lists(i), u, &text)
        } else {
            let at = reader.heads.spot(s, rest.checked_program.bodies.bodies[checked u.body.to_usize()].row)
            mir_text.push_goals(reader, s.file(at.which), at.part, type_text.start_of(s, at.which), rest.nodes_of(u.body, u.inner), middle.made.lists(i), u, name.as_str(), found, &buf)
            mir_text.push(reader, rest, s.file(at.which), at.part, type_text.start_of(s, at.which), rest.nodes_of(u.body, u.inner), middle.made.lists(i), u, &text)
        }
        let done = middle.done[checked i]
        if u.body != NONE && done.is_new {
            let at = reader.heads.spot(s, rest.checked_program.bodies.bodies[checked u.body.to_usize()].row)
            buf.write_format(f"last {name}\t{done.copied}\t{done.kept}\n")
            mir_text.push(reader, rest, s.file(at.which), at.part, type_text.start_of(s, at.which), rest.nodes_of(u.body, u.inner), middle.lists_of(i), done.last, &buf)
        }
        if done.peeled != 0 { buf.write_format(f"peeled {i}\t{done.peeled}\n") }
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
    for of in middle.made.open {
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
    var middle = Middle.new()
    middle.keeps_meant = true
    var buf = String.new()
    for input in read_files(io, path).unwrap().into_iter() {
        s.program = loader.load(io, input.0.as_str(), input.1.copy(), &all)
        if !s.program.errors.is_empty() { continue }
        var p = program_of(program.check_program(s, all), s)
        let reports = middle.run(&p, s, all)
        buf.clear()
        buf.write_format(f"== {input.0}\n")
        if p.checked_program.reports.is_empty() { for of in middle.missing { push_report(if of.is_meant { "access meant" } else { "access not" }, (of.module, unproven.report(of)), &buf) } }
        for of in reports { push_report("error", of, &buf) }
        io.print(buf.as_str())
    }
}

fn program_of(move checked_program: Checked, s: Sources) -> Program {
    var made = checked_program
    hidden.add(&made.heads, &made.bodies, s)
    Program.of(move made, s)
}

fn ms(from: Instant, to: Instant) -> f64 {
    to.since(from).as_nanos().to_f64() / 1000000.0
}

// All that comes out for a program, as text.
fn push_all(inout reader: Reader, inout all: Names, inout p: Program, s: Sources, middle: Middle, reports: List[(usize, Report)], inout buf: String) {
    for of in reports { push_report("error", of, &buf) }
    if !p.checked_program.reports.is_empty() { return }
    var known = Map[String, String].new()
    var frames = Frames.new()
    var wrongs = List[String].new()
    for _ in middle.made.units { wrongs.push(String.new()) }
    for of in middle.wrongs { wrongs.set(checked of.0.to_usize(), of.1.copy()) }
    swap(&reader.all, &all)
    push_program(&reader, &p, s, middle, wrongs, &frames, &known, &buf)
    swap(&reader.all, &all)
}

fn show_edits(io: Io, path: Str) {
    var all = Names.new()
    let std = load_std(io, &all)
    var s = Sources(std: std, program: loader.Program(modules: List.new(), errors: List.new()))
    var reader = Reader.new(Heads.new(decls.enter(s.std, s.program)), Names.new())
    var last = Option[Checked].None
    var (middle, fresh) = (Middle.new(), Middle.new())
    for input in read_files(io, path).unwrap().into_iter() {
        let start = match input.0.find("|") {
            None => {
                s.program = loader.load(io, input.0.as_str(), input.1.copy(), &all)
                last = None
                if !s.program.errors.is_empty() { continue }
                var p = program_of(program.check_program(s, all), s)
                let _ = middle.run(&p, s, all)
                last = Some(middle.take_back(move p))
                continue
            }
            Some(at) => at,
        }
        var changed = Map[String, String].new()
        let _ = changed.insert(input.0.as_str()[checked start + 1..].to_string(), input.1.copy())
        var before = loader.Program(modules: List.new(), errors: List.new())
        swap(&before, &s.program)
        let (next, taken) = loader.load_again(io, input.0.as_str()[checked ..start], changed, &before, &all)
        s.program = next
        if !s.program.errors.is_empty() {
            loader.give_back(&before, &s.program, taken)
            swap(&before, &s.program)
            io.println("a wrong file")
            continue
        }
        var old = Option[Checked].None
        swap(&old, &last)
        let t0 = io.now()
        let checked_again = match old {
            Some(checked_before) => program.check_again(move checked_before, move before, taken, s, all),
            None => program.check_program(s, all),
        }
        let t1 = io.now()
        var p = program_of(move checked_again, s)
        let t2 = io.now()
        let reports = middle.run(&p, s, all)
        let t3 = io.now()
        let checked_fresh = program.check_program(s, all)
        let t4 = io.now()
        var q = program_of(move checked_fresh, s)
        let others = fresh.run(&q, s, all)
        let t5 = io.now()
        var (a, b) = (String.new(), String.new())
        push_all(&reader, &all, &p, s, middle, reports, &a)
        push_all(&reader, &all, &q, s, fresh, others, &b)
        let times = f"check {ms(t0, t1)} ms, program {ms(t1, t2)} ms, rest {ms(t2, t3)} ms, check from the start {ms(t3, t4)} ms, rest from the start {ms(t4, t5)} ms".to_string()
        let word = if a == b { "same" } else { "different" }
        io.println(f"{word}: {reports.len()} errors, {middle.lowered} of {middle.made.units.len()} lowered, {middle.proven} proven; {times}; {input.0}")
        if a != b {
            var rest = b.split("\n")
            for line in a.split("\n") {
                let other = rest.next().unwrap_or("nothing")
                if line == other { continue }
                var at = 0usize
                while at < line.byte_len() && at < other.byte_len() && line.as_bytes()[checked at] == other.as_bytes()[checked at] { at += 1 }
                at = if at > 200 { at - 200 } else { 0 }
                io.println(f"  again: {part_of(line, at)}\n  fresh: {part_of(other, at)}")
                break
            }
        }
        last = Some(middle.take_back(move p))
    }
}

fn part_of(line: Str, at: usize) -> Str {
    line[checked (if at < line.byte_len() { at } else { line.byte_len() })..(if line.byte_len() > at + 400 { at + 400 } else { line.byte_len() })]
}

fn time(io: Io, path: Str) {
    var all = Names.new()
    let std = load_std(io, &all)
    let text = io.read_file(path).unwrap()
    let s = Sources(std: std, program: loader.load(io, path, move text, &all))
    assert(s.program.errors.is_empty())
    var checked_program = program.check_program(s, all)
    assert(checked_program.reports.is_empty())
    let first = io.now()
    var p = program_of(move checked_program, s)
    let before = ms(first, io.now())
    var middle = Middle.new()
    var best = (1.0e9, 1.0e9)
    for _ in 0..7 {
        let count = alloc_count()
        let start = io.now()
        middle.lower(&p, s)
        let lowered = io.now()
        middle.sum_up(p)
        let summed = io.now()
        middle.prove(p, s, all)
        let proven = io.now()
        io.println(f"{ms(start, lowered)}\t{alloc_count() - count}\t{ms(lowered, summed)}\t{ms(summed, proven)}")
        if ms(lowered, summed) < best.0 { best.0 = ms(lowered, summed) }
        if ms(summed, proven) < best.1 { best.1 = ms(summed, proven) }
    }
    let units = middle.made.units.len()
    var ins = 0u32
    for u in middle.made.units { ins += u.ins.count }
    io.println(f"{units} functions, {middle.made.open.len()} open, {ins} instructions, {middle.shared} functions share their code")
    let promises = Promises.of(p, s, all)
    var prover = Prover.new()
    var least = List[f64].filled(units, 1.0e9)
    var least_check = List[f64].filled(units, 1.0e9)
    var goals = List[usize].filled(units, 0)
    if par_num_threads() == 1 {
        for _ in 0..7 {
            for i in 0..units {
                // A function comes in front of what is in it.
                if middle.made.units[checked i].inner == NONE {
                    var count = 1usize
                    while i + count < units && middle.made.units[checked i + count].inner != NONE { count += 1 }
                    prover.start_units(p, middle.made.lists(i), middle.made.units, i, count, middle.summaries)
                }
                let start = io.now()
                prover.prove_unit(p, s, middle.made.lists(i), middle.made.units, i.wrapping_to_u32(), middle.summaries, promises)
                let took = ms(start, io.now())
                if took < least[checked i] { least.set(checked i, took) }
                let again = io.now()
                prover.check_unit(p, middle.made.lists(i), middle.made.units[checked i], middle.summaries)
                let checked_in = ms(again, io.now())
                assert(prover.wrongs.is_empty())
                if checked_in < least_check[checked i] { least_check.set(checked i, checked_in) }
                goals.set(checked i, prover.goals.len())
            }
        }
    }
    io.println(f"not in this: {before} ms for what is asked about the program before, {best.0} ms for the summaries, {best.1} ms for all with proofs")
    io.println(f"the check asked for {prover.asked / 7} proofs")
    for i in 0..units { io.println(f"{least[checked i]}\t{goals[checked i]}\t{least_check[checked i]}") }
}

// All functions of the programs with their proofs, damaged one after the other.
fn alter(io: Io, pack: Str) {
    var all = Names.new()
    let std = load_std(io, &all)
    var s = Sources(std: std, program: loader.Program(modules: List.new(), errors: List.new()))
    var middle = Middle.new()
    var prover = Prover.new()
    var found = Alter.new()
    for input in read_files(io, pack).unwrap().into_iter() {
        s.program = loader.load(io, input.0.as_str(), input.1.copy(), &all)
        var p = program_of(program.check_program(s, all), s)
        assert(p.checked_program.reports.is_empty())
        middle.lower(&p, s)
        middle.sum_up(p)
        let promises = Promises.of(p, s, all)
        prover.start_units(p, middle.made.stores[checked 0], middle.made.units, 0, middle.made.units.len(), middle.summaries)
        for (i, u) in middle.made.units.iter().enumerate() {
            prover.prove_unit(p, s, middle.made.lists(i), middle.made.units, i.wrapping_to_u32(), middle.summaries, promises)
            // Not those of std.
            if u.body == NONE || p.checked_program.heads.decls.module(p.checked_program.heads.decls.rows[checked p.checked_program.bodies.bodies[checked u.body.to_usize()].row.to_usize()]) == decls.STD { continue }
            let name = f"{input.0} {i}".to_string()
            found.unit(&prover, p, middle.made.lists(i), u, middle.summaries, name.as_str())
        }
    }
    var buf = String.new()
    found.show(&buf)
    io.print(buf.as_str())
    io.print(found.text.as_str())
}

// All that is between the check of a program and code generation, in milliseconds, and how often each part asks for memory.
fn stage(io: Io, path: Str) {
    var all = Names.new()
    let std = load_std(io, &all)
    let text = io.read_file(path).unwrap()
    let s = Sources(std: std, program: loader.load(io, path, move text, &all))
    assert(s.program.errors.is_empty())
    for _ in 0..7 {
        var made = program.check_program(s, all)
        assert(made.reports.is_empty())
        var middle = Middle.new()
        var frames = Frames.new()
        var times = [io.now(), io.now(), io.now(), io.now(), io.now(), io.now(), io.now()]
        var counts = [alloc_count(), 0usize, 0usize, 0usize, 0usize, 0usize, 0usize]
        times[0] = io.now()
        hidden.add(&made.heads, &made.bodies, s)
        times[1] = io.now()
        counts[1] = alloc_count()
        var p = Program.of(move made, s)
        times[2] = io.now()
        counts[2] = alloc_count()
        middle.lower(&p, s)
        times[3] = io.now()
        counts[3] = alloc_count()
        middle.sum_up(p)
        times[4] = io.now()
        counts[4] = alloc_count()
        middle.prove(p, s, all)
        times[5] = io.now()
        counts[5] = alloc_count()
        assert(middle.reports(p, s, all).is_empty())
        for i in 0..middle.made.units.len() { if middle.summaries.does(i.wrapping_to_u32(), NONE, summaries.WAITS) { frames.find(p, middle.lists_of(i), middle.done[checked i].last, middle.summaries) } }
        times[6] = io.now()
        counts[6] = alloc_count()
        for i in 0..6 { io.print(f"{ms(times[i], times[i + 1])}\t{counts[i + 1] - counts[i]}\t") }
        io.println(f"{ms(times[0], times[6])}")
    }
}
fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    assert(args.len() == 3)
    if args[1].as_str() == "time" { return time(io, args[2].as_str()) }
    if args[1].as_str() == "stage" { return stage(io, args[2].as_str()) }
    if args[1].as_str() == "errors" { return show_errors(io, args[2].as_str()) }
    if args[1].as_str() == "edits" { return show_edits(io, args[2].as_str()) }
    if args[1].as_str() == "alter" { return alter(io, args[2].as_str()) }
    // `peel` also gives the base cases of recursions, which Rust leaves to a pass of LLVM. `lower` only checks these units.
    assert(args[1].as_str() == "lower" || args[1].as_str() == "peel")
    var all = Names.new()
    let std = load_std(io, &all)
    var s = Sources(std: std, program: loader.Program(modules: List.new(), errors: List.new()))
    var reader = Reader.new(Heads.new(decls.enter(s.std, s.program)), Names.new())
    var (middle, alone) = (Middle.new(), Middle.new())
    middle.peels = args[1].as_str() == "peel"
    alone.shares = false
    var known = Map[String, String].new()
    var walk = Walk.empty()
    var frames = Frames.new()
    var buf = String.new()
    for input in read_files(io, args[2].as_str()).unwrap().into_iter() {
        buf.clear()
        s.program = loader.load(io, input.0.as_str(), input.1.copy(), &all)
        if !s.program.errors.is_empty() { continue }
        let checked_program = program.check_program(s, all)
        if !checked_program.reports.is_empty() { continue }
        buf.write_format(f"== {input.0}\n")
        // Then it is not known whether the program is right.
        if checked_program.bodies.states.iter().any(fn(state) => state == BodyState.Open) { buf.push_str("unchecked\n") }
        var p = program_of(move checked_program, s)
        let _ = middle.run(&p, s, all)
        alone.lower(&p, s)
        if walk.is_empty() { walk = Walk.new(p) }
        var wrongs = wrongs_of(p, middle, &walk)
        compare_alone(middle, alone, &wrongs, &buf)
        swap(&reader.all, &all)
        push_program(&reader, &p, s, middle, wrongs, &frames, &known, &buf)
        swap(&reader.all, &all)
        io.print(buf.as_str())
    }
}

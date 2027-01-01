// The MIR of a function as text, to compare it. The lists are those of
// `compiler/mir/mir_types.ks`: a line for each, with tabs in between, and types and functions by name.

use base.names
use check.body.hir
use check.body.hir.Body
use check.ty.check_types
use check.ty.check_types.Kind
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Unit
use mir.lower_program.InnerKind
use mir.lower_program.Program
use parse.files
use parse.files.File
use parse.tree.NONE
use parse.tree.Part
use prove.prover.Goal
use type_text.Reader

// The name of a function: `kernel PATH of NAME` and `join PATH of NAME` for a `par for`, whose numbers are those of the kernels that it is in and
// its own in that.
pub fn push_name(reader: Reader, p: Program, id: u32, inout buf: String) {
    if id & mir_types.INNER != 0 {
        let of = p.inner(id & !mir_types.INNER)
        buf.push_str(if of.kind == InnerKind.Kernel { "kernel " } else { "join " })
        push_path(p, id & !mir_types.INNER, &buf)
        buf.push_str(" of ")
        return reader.push_function(of.item, &buf)
    }
    if reader.heads.pool.item(id).kind == Kind.Closure { reader.push_text(id, &buf) } else { reader.push_function(id, &buf) }
}

fn push_path(p: Program, inner: u32, inout buf: String) {
    let of = p.inner(inner)
    if of.kernel != NONE {
        push_path(p, of.kernel, &buf)
        buf.push('.')
    }
    // Sema can look at a loop twice.
    var number = 0u32
    for i in 0..of.number { if p.inner(inner - 2 * (of.number - i)).node != NONE { number += 1 } }
    buf.write_format(f"{number}")
}

// Where a node of the body is in the source.
fn span_of(reader: Reader, file: File, part: Part, start: u64, b: Body, id: u32) -> (u64, u64) {
    let node = if id == NONE { hir.Node(op: hir.Op.Unit, a: 0, b: 0, ty: 0, first: NONE, last: NONE) } else { b.node(id) }
    // The methods of tuples and what drops a value are written nowhere.
    if node.first == NONE { return (0, 0) }
    let at = file.span(part, node.first, node.last, reader.all)
    (start + at.start.to_u64(), start + at.end.to_u64())
}

// `goals NAME`, and for each goal of the prover where it is, what it is, which index of the instruction, and whether it is proven.
pub fn push_goals(reader: Reader, file: File, part: Part, start: u64, b: Body, l: Lists, u: Unit, name: Str, all: Slice[Goal], inout buf: String) {
    buf.write_format(f"goals {name}")
    for of in all {
        let span = span_of(reader, file, part, start, b, l.instruction(u, of.ins).node)
        buf.write_format(f"\t{span.0} {span.1} {of.kind} {of.number} {if of.is_proven { 1 } else { 0 }}")
    }
    buf.push('\n')
}

pub fn push(reader: Reader, p: Program, file: File, part: Part, start: u64, b: Body, l: Lists, u: Unit, inout buf: String) {
    buf.push_str("types")
    for i in 0..u.types.count {
        buf.push('\t')
        reader.push_text(l.ty(u, i), &buf)
    }
    buf.push_str("\nfunctions")
    for i in 0..u.functions.count {
        buf.push('\t')
        push_name(reader, p, l.function(u, i), &buf)
    }
    buf.push_str("\nlocals")
    for i in 0..u.locals.count {
        let of = l.local(u, i)
        buf.write_format(f"\t{of.ty} {of.flags} ")
        if of.from == NONE || b.locals[checked of.from.to_usize()].name == names.NO_NAME { buf.push('-') } else { buf.push_str(reader.all.name(b.locals[checked of.from.to_usize()].name)) }
    }
    buf.push_str("\npaths")
    for i in 0..u.paths.count {
        let of = l.path(u, i)
        buf.write_format(f"\t{of.before} {of.step} {of.number}")
    }
    buf.push_str("\nplaces")
    for i in 0..u.places.count {
        let of = l.place(u, i)
        buf.write_format(f"\t{of.local} {of.path} {of.ty}")
    }
    buf.push_str("\nconstants")
    for i in 0..u.consts.count {
        buf.write_format(f"\t{l.constant(u, i).ty}")
        push_constant(reader, file, part, b, l, u, i, &buf)
    }
    buf.push_str("\nextra")
    for i in 0..u.extra.count { buf.write_format(f"\t{l.number(u, i)}") }
    for i in 0..u.blocks.count {
        let block = l.block(u, i)
        buf.push_str("\nblock")
        for k in block.first..block.end {
            let ins = l.instruction(u, k)
            buf.write_format(f"\t{ins.op} {ins.flags} {ins.a} ")
            if ins.op == Op.CallBuiltin || ins.op == Op.Simd { buf.push_str(reader.all.name(ins.b)) } else { buf.write_format(f"{ins.b}") }
            let span = span_of(reader, file, part, start, b, ins.node)
            buf.write_format(f" {ins.c} {span.0} {span.1}")
        }
    }
    buf.push('\n')
}

fn push_constant(reader: Reader, file: File, part: Part, b: Body, l: Lists, u: Unit, number: u32, inout buf: String) {
    let of = l.constant(u, number)
    match of.kind {
        ConstKind.Unit => buf.push_str(" u"),
        ConstKind.Int => buf.write_format(f" i{(of.high.to_u128() << 64) | of.low.to_u128()}"),
        ConstKind.Float => buf.write_format(f" f{of.low}"),
        ConstKind.Bool => buf.write_format(f" b{of.low}"),
        ConstKind.Char => buf.write_format(f" c{of.low}"),
        ConstKind.Text => push_str(files.text_at(file, part, b.node(of.low.wrapping_to_u32()).last), &buf),
        ConstKind.Reason => push_str(mir_types.REASONS[checked of.low.to_usize()], &buf),
        ConstKind.Value => push_value(reader, of.low.wrapping_to_u32(), &buf),
        ConstKind.Function => buf.write_format(f" F{of.low}"),
        ConstKind.Make => {
            let parts = l.list(u, of.low.wrapping_to_u32())
            buf.write_format(f" m{parts.len()},{of.high}")
            for part_of in parts { push_constant(reader, file, part, b, l, u, mir_types.number_of(part_of), &buf) }
        }
    }
}

fn push_str(text: Str, inout buf: String) {
    buf.push_str(" s")
    for byte in text.as_bytes() { buf.write_format(f"{byte}.") }
}

fn push_value(reader: Reader, id: u32, inout buf: String) {
    let item = reader.heads.pool.item(id)
    match item.kind {
        Kind.SmallInt => buf.write_format(f" i{reader.heads.pool.int_bits(item)}"),
        Kind.BigInt => buf.write_format(f" i{reader.heads.pool.int_bits(item)}"),
        Kind.Float => buf.write_format(f" f{reader.heads.pool.float_bits(item)}"),
        Kind.StrValue => push_str(reader.heads.pool.str_text(item), &buf),
        Kind.Fixed => buf.push_str(if id == check_types.UNIT_VALUE { " u" } else if id == check_types.TRUE { " b1" } else { " b0" }),
        Kind.CharValue => buf.write_format(f" c{item.a}"),
        _ => {
            let is_variant = item.kind == Kind.EnumValue
            let all = reader.heads.pool.list(item)
            let parts = if is_variant { all[checked 1..] } else { all }
            buf.write_format(f" m{parts.len()},{if is_variant { all[checked 0] } else { 0u32 }}")
            for part in parts { push_value(reader, part, &buf) }
        }
    }
}

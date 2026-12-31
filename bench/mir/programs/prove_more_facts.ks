// Blocks whose start gets more facts at the end of the search. How much is proven does not matter here: the check of proofs has to follow it.

fn example(io: Io, token: List[u8], given: Array[usize, 4], last: bool) -> usize {
    if !token.is_empty() {
        var at = 0usize
        while at + 9 <= token.len() && token[checked at] == 22 {
            let end = at + 5 + token[checked at + 4].to_usize()
            at += 5
            while at + 4 <= end {
                io.print(f" {token[checked at]}")
                at += 4 + token[checked at + 1].to_usize()
            }
        }
    }
    if last { given[2] } else { 0 }
}

fn never_runs(io: Io, a: List[u8], b: List[u8], c: Array[usize, 4], last: bool) -> usize {
    var s = 0usize
    var i = 0usize
    var j = 1usize
    while j < a.len() {
        i += 2 + a[checked i + 0].to_usize()
        if i + 4 <= i {
            while i + 2 <= j {
                j += 1 + a[checked j + 0].to_usize()
                i += 6 + a[checked i + 0].to_usize()
            }
        }
    }
    if last { c[2] + s } else { 0 }
}

fn behind_never_runs(io: Io, a: List[u8], b: List[u8], c: Array[usize, 4], last: bool) -> usize {
    var s = 0usize
    var i = 0usize
    var j = 1usize
    while i + 5 <= i {
        if j < i {
            io.print(f"{a[checked i]}")
            i += 3
        }
        i += 2
    }
    while i + 1 <= a.len() {
    }
    if last { c[2] + s } else { 0 }
}

fn known_sum(io: Io, a: List[u8], b: List[u8], c: Array[usize, 4], last: bool) -> usize {
    var s = 0usize
    var i = 0usize
    var j = 1usize
    i += 1 + a[checked i + 2].to_usize()
    while i < a.len() {
        let x0 = j + 7
        if i + 2 <= a.len() && a[checked x0] == 4 {
            while i + 2 <= i {
                let x1 = x0 + 2 + a[checked i].to_usize()
                i += 5
            }
            while i < a.len() && a[checked x0] == 26 {
                j += 3
            }
        }
    }
    if last { c[2] + s } else { 0 }
}

fn known_before(io: Io, a: List[u8], b: List[u8], c: Array[usize, 4], last: bool) -> usize {
    var s = 0usize
    var i = 0usize
    var j = 1usize
    while j < i && a[checked i] == 18 {
        let x0 = j * 2
        j += 1 + a[checked x0 + 0].to_usize()
        if x0 + 5 <= a.len() && a[checked i] == 7 {
            j += 4 + a[checked j + 1].to_usize()
            i += 3 + a[checked x0 + 2].to_usize()
        }
    }
    while j + 4 <= a.len() && a[checked i] == 37 {
    }
    if last { c[2] + s + i + j } else { 0 }
}

fn main() {
    let io = BlockingIo.new()
    let none = List[u8].new()
    let all = [
        example(io, none, [0, 0, 7, 0], true), never_runs(io, none, none, [0, 0, 7, 0], true), behind_never_runs(io, none, none, [0, 0, 7, 0], true),
        known_sum(io, List[u8].filled(3, 9), none, [0, 0, 7, 0], true), known_before(io, none, none, [0, 0, 7, 0], true),
    ]
    for n in all[..] { io.println(f"{n}") }
}

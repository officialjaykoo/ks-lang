// Lengths and numbers in the fields of a value, and one that has a new one.

type Table {
    rows: List[i64],
    more: List[i64],
    used: usize,
}

fn yes_field(t: Table, i: usize) -> i64 { if i < t.rows.len() { t.rows[checked i] } else { 0 } }

fn no_other_field(t: Table, i: usize) -> i64 { if i < t.rows.len() { t.more[checked i] } else { 0 } }

fn yes_number(t: Table) -> i64 { if t.used < t.rows.len() { t.rows[checked t.used] } else { 0 } }

fn no_number(inout t: Table) -> i64 {
    if t.used >= t.rows.len() { return 0 }
    t.used += 1
    t.rows[checked t.used]
}

fn yes_other_push(inout t: Table, i: usize) -> i64 {
    if i >= t.rows.len() { return 0 }
    t.more.clear()
    t.rows[checked i]
}

fn change(inout t: Table) { t.rows.clear() }

fn count(inout t: Table) { t.used += 1 }

fn no_call(inout t: Table, i: usize) -> i64 {
    if i >= t.rows.len() || i > 100 { return 0 }
    if i == 77 { change(&t) }
    t.rows[checked i]
}

fn no_call_number(inout t: Table) -> i64 {
    if t.used >= t.rows.len() { return 0 }
    count(&t)
    t.rows[checked t.used]
}

fn yes_moved(move t: Table, i: usize) -> i64 {
    if i >= t.rows.len() { return 0 }
    let s = move t
    s.rows[checked i]
}

fn no_swapped(inout t: Table, i: usize) -> i64 {
    if i >= t.rows.len() { return 0 }
    swap(&t.rows, &t.more)
    t.rows[checked i]
}

fn main() {
    let io = BlockingIo.new()
    var t = Table(rows: List[i64].filled(6, 1), more: List[i64].filled(6, 2), used: 2)
    io.println(f"{yes_field(t, 5)} {no_other_field(t, 5)} {yes_number(t)}")
    io.println(f"{no_number(&t)}")
    io.println(f"{no_call(&t, 4)}")
    io.println(f"{no_call_number(&t)}")
    io.println(f"{no_swapped(&t, 4)}")
    io.println(f"{yes_other_push(&t, 4)}")
    io.println(f"{yes_moved(move t, 3)}")
}

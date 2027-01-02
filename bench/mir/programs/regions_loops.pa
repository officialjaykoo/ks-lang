// Regions in loops, with all ways out of them.
type T { n: i64 }

fn sum_of(n: i64, stop_at: i64) -> i64 {
    var all = 0
    for i in 0..n {
        region r {
            let t = r.alloc(T(n: i))
            if i == stop_at { break }
            if i % 3 == 0 { continue }
            all += t.with_ref(fn(x: T) -> i64 { x.n })
        }
    }
    all
}

fn small(i: i64) -> Option[i64] { if i > 40 { None } else { Some(i) } }

fn first(n: i64, wanted: i64) -> Option[i64] {
    for i in 0..n {
        region r {
            let t = r.alloc(T(n: i * i))
            if t.with_ref(fn(x: T) -> i64 { x.n }) == wanted { return Some(i) }
            let _ = small(i)?
        }
    }
    None
}

fn nested(n: i64) -> i64 {
    var all = 0
    for i in 0..n {
        region a {
            let x = a.alloc(T(n: i))
            for k in 0..3 {
                region b {
                    let y = b.alloc(T(n: k))
                    all += x.with_ref(fn(x: T) -> i64 { x.n }) * y.with_ref(fn(y: T) -> i64 { y.n })
                }
            }
        }
        if all > 1000 { return -all }
    }
    all
}

// Each level would keep memory, so the region stays where it is.
fn deep(n: i64) -> i64 {
    var all = 0
    for i in 0..2 {
        region r {
            let t = r.alloc(T(n: i + n))
            all += t.with_ref(fn(x: T) -> i64 { x.n })
        }
        if n > 0 { all += deep(n - 1) }
    }
    all
}

// Here only while it is open.
fn inside(n: i64) -> i64 {
    var all = 0
    for i in 0..2 {
        region r {
            let t = r.alloc(T(n: i + n))
            all += t.with_ref(fn(x: T) -> i64 { x.n })
            if n > 0 { all += inside(n - 1) }
        }
    }
    all
}

fn once(n: i64) -> i64 {
    var all = 0
    region r {
        let t = r.alloc(T(n: n))
        all += t.with_ref(fn(x: T) -> i64 { x.n })
    }
    all
}

fn main() {
    let io = BlockingIo.new()
    io.println(f"{sum_of(10, 99)} {sum_of(10, 5)} {sum_of(0, 0)}")
    io.println(f"{first(10, 49).unwrap_or(-1)} {first(5, 49).unwrap_or(-1)} {first(50, 7).unwrap_or(-1)}")
    io.println(f"{nested(4)} {nested(40)} {deep(4)} {inside(4)} {once(3)}")
}

// Rust habits. Each has its own error and a fix.
use std::io

fn macros(io: Io) {
    println!("a {}", 1)
    let a = format!("a")
    let b = vec![1, 2, 3]
    assert!(a == b)
    todo!()
    dbg!(a)
}

fn paths(io: Io) -> List<i64> {
    let xs = List::new()
    let ys = List<i64>.new()
    let zs = Map<String, List<i64>>.new()
    xs
}

fn references(x: &i64, y: &mut i64) {
    let mut z = 1;
    let r = &mut z
    let f = |a| a + 1
    let g = || 1
    let n = 1 as u8
    *r = 2
}

struct Point { x: i64, y: i64 }

pub type P { x: i64 }

fn build() -> P {
    let p = P { x: 1 }
    match p {
        P { x } if x > 1 => 1,
        1 | 2 => 2,
    }
    loop {
        break 1
    }
}

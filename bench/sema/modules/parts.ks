// For the calls and literals of `run.py`: fields that others may not see, and functions with each mark.

pub type Open { pub x: i64, pub name: String }

pub type Shut { pub x: i64, y: i64 }

pub enum Part { Empty, One(i64), Both(at: i64, by: u8) }

pub fn shut(x: i64) -> Shut { Shut(x: x, y: 0) }

pub fn sum(a: i64, b: i64) -> i64 { a + b }

pub fn grow(inout a: i64, by: i64) { a += by }

pub fn take(move name: String) -> i64 { 1 }

pub fn at_most(i: usize, n: usize) -> usize requires i <= n { n - i }

fn hidden(a: i64) -> i64 { a }

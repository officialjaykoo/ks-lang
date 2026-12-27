// For the `use` lines of `run.py`, with `deep/inner.ks` and `shapes/color.ks`.

use deep.inner

pub type Point { pub x: i64 }

type Hidden { x: i64 }

pub enum Tone { Dark, Light }

enum HiddenTone { Dark, Light }

pub trait Area {
    fn area(self) -> i64
}

trait HiddenArea {
    fn area(self) -> i64
}

pub fn area(p: Point) -> i64 { inner.twice(p.x) }

fn secret() -> i64 { 1 }

// A module has this path too, and comes first.
pub fn color() -> i64 { 2 }

pub comptime let LIMIT: i64 = 3

comptime let INNER: i64 = 4

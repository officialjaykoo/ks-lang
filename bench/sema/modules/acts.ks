// For the methods of `run.py`: a type and a trait of another module, with methods that others may not see.

pub type Door { pub n: i64, name: String }

pub trait Opens {
    fn opened(self) -> i64
    fn open(inout self, by: i64)
}

impl Door {
    pub fn new(n: i64) -> Door { Door(n: n, name: String.new()) }

    pub fn width(self) -> i64 { self.n }

    pub fn widen(inout self, by: i64) { self.n += by }

    pub fn named(move self) -> String { self.name }

    fn secret(self) -> i64 { self.n }

    fn hidden() -> Door { Door.new(1) }
}

impl Opens for Door {
    fn opened(self) -> i64 { self.secret() }

    fn open(inout self, by: i64) { self.widen(by) }
}

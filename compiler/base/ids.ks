// The numbers of declarations, files and modules, each with a type of its own, so that one is no index for the table of another.
//
// A row that is one half of a type or a key, as `Item.a`, or that stands in an error, is a plain `u32` there: `Pool` and the errors have
// many kinds of numbers in one field. `types.Item.row` and `RowId(n: ..)` lead back.

// A row of `Decls.rows`: a declaration or a member of one.
@derive(Copy, Eq, Ord, Hash, Show, Id)
pub type RowId { pub n: u32 }

// The number is `parse.tree.NONE`.
pub comptime let NO_ROW: RowId = RowId(n: 0xFFFF_FFFF)

// A file of `Decls.files`: those of std, and then those of the program.
@derive(Copy, Eq, Ord, Hash, Show, Id)
pub type FileId { pub n: u32 }

// `STD`, or one more than the number of a module in `Program.modules`.
@derive(Copy, Eq, Ord, Hash, Show, Id)
pub type ModuleId { pub n: u32 }

// The module that is built, the first one of the program.
pub comptime let ROOT: ModuleId = ModuleId(n: 1)

pub comptime let NO_MODULE: ModuleId = ModuleId(n: 0xFFFF_FFFF)

impl RowId {
    // The row `count` behind this one, as a member is behind its `impl`.
    pub fn plus(self, count: u32) -> RowId {
        RowId(n: self.n + count)
    }

    // A key for the row and another number, as that of a node in it.
    pub fn with(self, number: u32) -> u64 {
        self.n.to_u64() << 32u64 | number.to_u64()
    }

    // How many rows it is behind `first`.
    pub fn behind(self, first: RowId) -> usize {
        (self.n - first.n).to_usize()
    }
}

impl ModuleId {
    // Of the module at `place` in `Program.modules`.
    pub fn of_program(place: usize) -> ModuleId {
        ModuleId(n: place.wrapping_to_u32() + 1)
    }

    // Its place in `Program.modules`; not for `STD`.
    pub fn place(self) -> usize {
        self.index() - 1
    }
}

// The rows from `first` up to `end`, which is not one of them.
pub fn rows(first: RowId, end: RowId) -> Rows {
    Rows(at: first.n, end: end.n)
}

pub type Rows {
    at: u32,
    end: u32,
}

impl Iter for Rows {
    type Item = RowId
    fn next(inout self) -> Option[RowId] {
        if self.at >= self.end { return None }
        self.at += 1
        Some(RowId(n: self.at - 1))
    }
}

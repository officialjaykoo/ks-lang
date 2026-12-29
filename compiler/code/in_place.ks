// Which locals are a part of another one from the start, so that nothing copies them there.

use code.whole.Whole
use mir.form.Place
use parse.tree.NONE

pub type InPlace {
    // By local: the place in another one, or `NONE`.
    pub hosts: List[u32],
    // The calls that get the memory of a value itself: the block, and the number of the argument.
    given: Set[(u32, u32)],
}

impl InPlace {
    pub fn new() -> InPlace {
        InPlace(hosts: List.new(), given: Set.new())
    }

    // Each one has memory of its own.
    pub fn clear(inout self, count: u32) {
        self.hosts.clear()
        self.given.clear()
        for _ in 0..count { self.hosts.push(NONE) }
    }

    pub fn find(inout self, w: Whole, unit: u32) {
        self.clear(w.unit(unit).locals.count)
    }

    pub fn is_given(self, block: u32, argument: u32) -> bool {
        self.given.contains((block, argument))
    }

    // Whether two places are the same memory. With `field` above 0, it is that field of the first one, less one, and of its variant if that is not `NONE`.
    pub fn same(self, w: Whole, unit: u32, a: Place, b: Place, variant: u32, field: u32) -> bool {
        false
    }

    // Whether two places can have memory in common.
    pub fn share(self, a: Place, b: Place) -> bool {
        a.local == b.local
    }
}

// A map and a set in the order of their keys: a B-tree, after `BTreeMap` of Rust's std. All nodes hold keys and values, so nothing is there
// twice, and a node knows its parent, so an iterator is a place and no stack.
//
// A node is one block of memory: 0 the node above it, or 0; 8 which child of that it is; 12 how many keys it has; from 16 on room for
// `__sorted_most()` keys, then for as many values, and in a node with children for the addresses of one child more. All leaves are at the
// same depth. Each node but the root has at least `__sorted_least()` keys, except those at the right edge, where keys that come in order leave
// the nodes before them full.

fn __sorted_most() -> usize { 11usize }
fn __sorted_least() -> usize { 5usize }

pub type SortedMap[K, V] {
    root: *K,
    // How many nodes are above a leaf.
    height: usize,
    len: usize,
    // For the compiler: it owns values. Always null.
    vals: *V,
}

unsafe impl [K: Sendable, V: Sendable] Sendable for SortedMap[K, V] {}
unsafe impl [K: Sync, V: Sync] Sync for SortedMap[K, V] {}

fn __round_up(n: usize, align: usize) -> usize { (n + align - 1usize) & !(align - 1usize) }

fn __sorted_keys_at[K]() -> usize { __round_up(16usize, __mem_align_of[K]()) }
fn __sorted_vals_at[K, V]() -> usize { __round_up(__sorted_keys_at[K]() + __sorted_most() * __mem_size_of[K](), __mem_align_of[V]()) }
fn __sorted_children_at[K, V]() -> usize { __round_up(__sorted_vals_at[K, V]() + __sorted_most() * __mem_size_of[V](), 8usize) }

fn __sorted_size[K, V](height: usize) -> usize {
    __sorted_children_at[K, V]() + (if height > 0usize { 8usize * (__sorted_most() + 1usize) } else { 0usize })
}

fn __sorted_align[K, V]() -> usize {
    let (a, b) = (__mem_align_of[K](), __mem_align_of[V]())
    let most = if a > b { a } else { b }
    if most > 8usize { most } else { 8usize }
}

fn __sorted_new[K, V](height: usize) -> usize {
    let (size, align) = (__sorted_size[K, V](height), __sorted_align[K, V]())
    let node = __alloc(size, __align_for(size, align)).addr()
    __set_word(node, 0usize)
    __set_word(node + 8usize, 0usize)
    node
}

fn __sorted_free[K, V](node: usize, height: usize) {
    let (size, align) = (__sorted_size[K, V](height), __sorted_align[K, V]())
    __dealloc(Ptr[u8].from_addr(node), size, __align_for(size, align))
}

fn __sorted_keys[K](node: usize) -> *K { Ptr[K].from_addr(node + __sorted_keys_at[K]()) }
fn __sorted_vals[K, V](node: usize) -> *V { Ptr[V].from_addr(node + __sorted_vals_at[K, V]()) }
fn __sorted_len(node: usize) -> usize { __ptr_read[u32](Ptr[u32].from_addr(node), 3usize).to_usize() }
fn __sorted_set_len(node: usize, len: usize) { __ptr_write[u32](Ptr[u32].from_addr(node), 3usize, len.wrapping_to_u32()) }
fn __sorted_pos(node: usize) -> usize { __ptr_read[u32](Ptr[u32].from_addr(node), 2usize).to_usize() }
fn __sorted_child[K, V](node: usize, i: usize) -> usize { __word(node + __sorted_children_at[K, V]() + 8usize * i) }

fn __sorted_set_child[K, V](node: usize, i: usize, child: usize) {
    __set_word(node + __sorted_children_at[K, V]() + 8usize * i, child)
    __set_word(child, node)
    __ptr_write[u32](Ptr[u32].from_addr(child), 2usize, i.wrapping_to_u32())
}

/// Tells the children from `from` on where they are now.
fn __sorted_number[K, V](node: usize, from: usize) {
    var i = from
    while i <= __sorted_len(node) {
        __sorted_set_child[K, V](node, i, __sorted_child[K, V](node, i))
        i += 1usize
    }
}

/// How many of the first `n` keys are below `key`. Numbers are all compared, which has no branch that the CPU can guess wrong.
fn __sorted_below[K: Ord](keys: *K, n: usize, key: K) -> usize {
    var i = 0usize
    if __copies_bits[K]() && __mem_size_of[K]() <= 8usize {
        for k in 0usize..n {
            i += (__place_at[K](keys, k) < key).to_u8().to_usize()
        }
        return i
    }
    while i < n && __place_at[K](keys, i) < key {
        i += 1usize
    }
    i
}

/// The leaf at the left end below `node`, or at the right end.
fn __sorted_end[K, V](node: usize, height: usize, is_last: bool) -> usize {
    var at = node
    for _ in 0usize..height {
        at = __sorted_child[K, V](at, if is_last { __sorted_len(at) } else { 0usize })
    }
    at
}

/// Copies `n` keys and values from one place to another.
fn __sorted_copy[K, V](from: usize, i: usize, to: usize, j: usize, n: usize) {
    __ptr_copy[K](__ptr_offset[K](__sorted_keys[K](from), i), __ptr_offset[K](__sorted_keys[K](to), j), n)
    __ptr_copy[V](__ptr_offset[V](__sorted_vals[K, V](from), i), __ptr_offset[V](__sorted_vals[K, V](to), j), n)
}

/// The same for children, which still have to be numbered.
fn __sorted_copy_children[K, V](from: usize, i: usize, to: usize, j: usize, n: usize) {
    let at = __sorted_children_at[K, V]()
    __ptr_copy[usize](Ptr[usize].from_addr(from + at + 8usize * i), Ptr[usize].from_addr(to + at + 8usize * j), n)
}

impl [K, V] SortedMap[K, V] {
    pub fn new() -> SortedMap[K, V] { SortedMap[K, V](root: Ptr[K].null(), height: 0usize, len: 0usize, vals: Ptr[V].null()) }

    pub fn len(self) -> usize { self.len }

    pub fn is_empty(self) -> bool { self.len == 0usize }

    /// Puts a key and a value at `i`, with the child behind them, in a node with room.
    fn put(inout self, node: usize, i: usize, height: usize, move key: K, move val: V, child: usize) {
        let n = __sorted_len(node)
        __sorted_copy[K, V](node, i, node, i + 1usize, n - i)
        __ptr_write[K](__sorted_keys[K](node), i, move key)
        __ptr_write[V](__sorted_vals[K, V](node), i, move val)
        __sorted_set_len(node, n + 1usize)
        if height > 0usize {
            __sorted_copy_children[K, V](node, i + 1usize, node, i + 2usize, n - i)
            __sorted_set_child[K, V](node, i + 1usize, child)
            __sorted_number[K, V](node, i + 2usize)
        }
    }

    /// Puts a new key at `i` of a leaf. Gives the node and the place in it where they end up.
    fn put_new(inout self, leaf: usize, at: usize, move key: K, move val: V) -> (usize, usize) {
        self.len += 1usize
        if __sorted_len(leaf) < __sorted_most() {
            self.put(leaf, at, 0usize, move key, move val, 0usize)
            return (leaf, at)
        }
        self.split(leaf, at, move key, move val)
    }

    /// The same for a full leaf. It becomes two, and the key between them goes to the node above, which may be full too.
    fn split(inout self, leaf: usize, at: usize, move key: K, move val: V) -> (usize, usize) {
        var (node, i, height, child) = (leaf, at, 0usize, 0usize)
        var (k, v) = (key, val)
        var found = (0usize, 0usize)
        loop {
            // Which key goes up, and on which side the new one gets its place. Behind the last key of all, the left node stays full.
            let most = __sorted_most()
            let half = __sorted_least()
            let is_end = i == most && self.is_last(node)
            let middle = if is_end { most - 1usize } else if i < half { half - 1usize } else if i <= half + 1usize { half } else { half + 1usize }
            let right = __sorted_new[K, V](height)
            let moved = most - middle - 1usize
            __sorted_copy[K, V](node, middle + 1usize, right, 0usize, moved)
            __sorted_set_len(right, moved)
            if height > 0usize {
                __sorted_copy_children[K, V](node, middle + 1usize, right, 0usize, moved + 1usize)
                __sorted_number[K, V](right, 0usize)
            }
            __sorted_set_len(node, middle)
            let (up_key, up_val) = (__ptr_read[K](__sorted_keys[K](node), middle), __ptr_read[V](__sorted_vals[K, V](node), middle))
            let (side, place) = if i <= middle { (node, i) } else { (right, i - middle - 1usize) }
            self.put(side, place, height, move k, move v, child)
            if height == 0usize {
                found = (side, place)
            }
            k = up_key
            v = up_val
            child = right
            let above = __word(node)
            if above == 0usize {
                let root = __sorted_new[K, V](height + 1usize)
                __sorted_set_child[K, V](root, 0usize, node)
                self.root = Ptr[K].from_addr(root)
                self.height += 1usize
                self.put(root, 0usize, height + 1usize, move k, move v, child)
                return found
            }
            i = __sorted_pos(node)
            node = above
            height += 1usize
            if __sorted_len(node) < most {
                self.put(node, i, height, move k, move v, child)
                return found
            }
        }
    }

    fn is_last(self, node: usize) -> bool {
        var at = node
        while __word(at) != 0usize {
            if __sorted_pos(at) != __sorted_len(__word(at)) {
                return false
            }
            at = __word(at)
        }
        true
    }

    /// Takes the key at `i` out of a node.
    fn take(inout self, node: usize, i: usize, height: usize) -> (K, V) {
        let taken = (__ptr_read[K](__sorted_keys[K](node), i), __ptr_read[V](__sorted_vals[K, V](node), i))
        self.len -= 1usize
        var (leaf, at) = (node, i)
        if height > 0usize {
            // The key before it, which is the last one of a leaf, takes its place.
            leaf = __sorted_end[K, V](__sorted_child[K, V](node, i), height - 1usize, true)
            at = __sorted_len(leaf) - 1usize
            __sorted_copy[K, V](leaf, at, node, i, 1usize)
        }
        let n = __sorted_len(leaf) - 1usize
        __sorted_copy[K, V](leaf, at + 1usize, leaf, at, n - at)
        __sorted_set_len(leaf, n)
        if n < __sorted_least() {
            self.fill(leaf)
        }
        taken
    }

    /// Gives a leaf with too few keys one of a node beside it, or makes one of the two. Then the node above may have too few.
    fn fill(inout self, leaf: usize) {
        var (node, height) = (leaf, 0usize)
        loop {
            let above = __word(node)
            let n = __sorted_len(node)
            if above == 0usize {
                if n == 0usize {
                    // An empty root. Its only child takes its place.
                    if height > 0usize {
                        let child = __sorted_child[K, V](node, 0usize)
                        __set_word(child, 0usize)
                        self.root = Ptr[K].from_addr(child)
                        self.height -= 1usize
                    } else {
                        self.root = Ptr[K].null()
                    }
                    __sorted_free[K, V](node, height)
                }
                return
            }
            let pos = __sorted_pos(node)
            // The key above that is between the two.
            let i = if pos > 0usize { pos - 1usize } else { 0usize }
            let (left, right) = (__sorted_child[K, V](above, i), __sorted_child[K, V](above, i + 1usize))
            let (a, b) = (__sorted_len(left), __sorted_len(right))
            if a + b + 1usize > __sorted_most() {
                if pos > 0usize {
                    __sorted_copy[K, V](node, 0usize, node, 1usize, n)
                    __sorted_copy[K, V](above, i, node, 0usize, 1usize)
                    __sorted_copy[K, V](left, a - 1usize, above, i, 1usize)
                    __sorted_set_len(left, a - 1usize)
                    __sorted_set_len(node, n + 1usize)
                    if height > 0usize {
                        __sorted_copy_children[K, V](node, 0usize, node, 1usize, n + 1usize)
                        __sorted_copy_children[K, V](left, a, node, 0usize, 1usize)
                        __sorted_number[K, V](node, 0usize)
                    }
                } else {
                    __sorted_copy[K, V](above, i, node, n, 1usize)
                    __sorted_copy[K, V](right, 0usize, above, i, 1usize)
                    __sorted_copy[K, V](right, 1usize, right, 0usize, b - 1usize)
                    __sorted_set_len(right, b - 1usize)
                    __sorted_set_len(node, n + 1usize)
                    if height > 0usize {
                        __sorted_copy_children[K, V](right, 0usize, node, n + 1usize, 1usize)
                        __sorted_number[K, V](node, n + 1usize)
                        __sorted_copy_children[K, V](right, 1usize, right, 0usize, b)
                        __sorted_number[K, V](right, 0usize)
                    }
                }
                return
            }
            // All of the right one goes to the left one, behind the key between them.
            __sorted_copy[K, V](above, i, left, a, 1usize)
            __sorted_copy[K, V](right, 0usize, left, a + 1usize, b)
            __sorted_set_len(left, a + b + 1usize)
            if height > 0usize {
                __sorted_copy_children[K, V](right, 0usize, left, a + 1usize, b + 1usize)
                __sorted_number[K, V](left, a + 1usize)
            }
            __sorted_free[K, V](right, height)
            let more = __sorted_len(above) - 1usize
            __sorted_copy[K, V](above, i + 1usize, above, i, more - i)
            __sorted_copy_children[K, V](above, i + 2usize, above, i + 1usize, more - i)
            __sorted_set_len(above, more)
            __sorted_number[K, V](above, i + 1usize)
            if more >= __sorted_least() {
                return
            }
            node = above
            height += 1usize
        }
    }

    /// The place in front of the first key, or behind the last one.
    fn edge(self, is_last: bool) -> (usize, usize) {
        if self.root.is_null() {
            return (0usize, 0usize)
        }
        let leaf = __sorted_end[K, V](self.root.addr(), self.height, is_last)
        (leaf, if is_last { __sorted_len(leaf) } else { 0usize })
    }

    fn between(self, from: (usize, usize), to: (usize, usize)) -> SortedIter[K, V] {
        SortedIter[K, V](node: from.0, idx: from.1, end_node: to.0, end_idx: to.1, view: MutElem[V](ptr: self.vals))
    }

    /// The first key, which is the smallest, and its value.
    pub fn first(self) -> Option[(__Lent[K], __Lent[V])] { self.iter().next() }

    /// The last key, which is the largest, and its value.
    pub fn last(self) -> Option[(__Lent[K], __Lent[V])] { self.iter().rev().next() }

    /// Takes the smallest key and its value out.
    pub fn pop_first(inout self) -> Option[(K, V)] {
        if self.len == 0usize {
            return None
        }
        let leaf = self.edge(false).0
        Some(self.take(leaf, 0usize, 0usize))
    }

    /// Takes the largest key and its value out.
    pub fn pop_last(inout self) -> Option[(K, V)] {
        if self.len == 0usize {
            return None
        }
        let (leaf, n) = self.edge(true)
        Some(self.take(leaf, n - 1usize, 0usize))
    }

    /// The keys and values in the order of the keys. `.rev()` has them from the last one on.
    pub fn iter(self) -> SortedIter[K, V] { self.between(self.edge(false), self.edge(true)) }

    pub fn iter_mut(inout self) -> SortedIterMut[K, V] { SortedIterMut[K, V](inner: self.iter()) }

    pub fn keys(self) -> SortedKeys[K, V] { SortedKeys[K, V](inner: self.iter()) }

    pub fn values(self) -> SortedValues[K, V] { SortedValues[K, V](inner: self.iter()) }

    pub fn into_iter(move self) -> SortedIntoIter[K, V] {
        let (node, idx) = self.edge(false)
        SortedIntoIter[K, V](node: node, idx: idx, map: move self)
    }

    pub fn clear(inout self) {
        if !self.root.is_null() {
            __sorted_drop[K, V](self.root.addr(), self.height, true)
        }
        self.root = Ptr[K].null()
        self.height = 0usize
        self.len = 0usize
    }
}

/// Frees a node and all below it, and drops what is in them if `drops`.
fn __sorted_drop[K, V](node: usize, height: usize, drops: bool) {
    let n = __sorted_len(node)
    if drops {
        for i in 0usize..n {
            __ptr_drop_in_place[K](__sorted_keys[K](node), i)
            __ptr_drop_in_place[V](__sorted_vals[K, V](node), i)
        }
    }
    if height > 0usize {
        for i in 0usize..n + 1usize {
            __sorted_drop[K, V](__sorted_child[K, V](node, i), height - 1usize, drops)
        }
    }
    __sorted_free[K, V](node, height)
}

impl [K: Ord, V] SortedMap[K, V] {
    /// Where `key` is: the node, the place in it and its height, and whether it is there. If not, the node is the leaf that it belongs in.
    fn find(self, key: K) -> (usize, usize, usize, bool) {
        var (node, height) = (self.root.addr(), self.height)
        if node == 0usize {
            return (0usize, 0usize, 0usize, false)
        }
        loop {
            let n = __sorted_len(node)
            let i = __sorted_below[K](__sorted_keys[K](node), n, key)
            if i < n && !(key < __place_at[K](__sorted_keys[K](node), i)) {
                return (node, i, height, true)
            }
            if height == 0usize {
                return (node, i, 0usize, false)
            }
            node = __sorted_child[K, V](node, i)
            height -= 1usize
        }
    }

    pub fn contains_key(self, key: K) -> bool { self.find(key).3 }

    pub fn get(self, key: K) -> Option[__Lent[V]] {
        let (node, i, _, is_there) = self.find(key)
        if is_there { Some(__lend[V](__sorted_vals[K, V](node), i)) } else { None }
    }

    /// Sets the value of `key`, and gives the one that it had.
    pub fn insert(inout self, move key: K, move val: V) -> Option[V] {
        let (node, i, _, is_there) = self.find(key)
        if is_there {
            let old = __ptr_read[V](__sorted_vals[K, V](node), i)
            __ptr_write[V](__sorted_vals[K, V](node), i, move val)
            return Some(old)
        }
        let _ = self.put_new(self.leaf_for(node), i, move key, move val)
        None
    }

    fn leaf_for(inout self, node: usize) -> usize {
        if node != 0usize {
            return node
        }
        let leaf = __sorted_new[K, V](0usize)
        self.root = Ptr[K].from_addr(leaf)
        leaf
    }

    /// The value of `key`, to change in place. A new key gets `default` first.
    pub fn get_or_insert(inout self, move key: K, move default: V) -> inout V {
        let (node, i, _, is_there) = self.find(key)
        let (at, place) = if is_there { (node, i) } else { self.put_new(self.leaf_for(node), i, move key, move default) }
        __place_at[V](__sorted_vals[K, V](at), place)
    }

    /// Takes the value of `key` out.
    pub fn remove(inout self, key: K) -> Option[V] {
        let (node, i, height, is_there) = self.find(key)
        if !is_there {
            return None
        }
        let taken = self.take(node, i, height)
        Some(taken.1)
    }

    /// The place in a leaf in front of the first key that is not below `key`.
    fn before(self, key: K) -> (usize, usize) {
        let (node, i, height, is_there) = self.find(key)
        if height == 0usize {
            return (node, i)
        }
        let leaf = __sorted_end[K, V](__sorted_child[K, V](node, i), height - 1usize, true)
        (leaf, __sorted_len(leaf))
    }

    /// The keys from `low` on that are below `high`, with their values.
    pub fn range(self, low: K, high: K) -> SortedIter[K, V] {
        if !(low < high) {
            return self.between((0usize, 0usize), (0usize, 0usize))
        }
        self.between(self.before(low), self.before(high))
    }

    /// The same from `low` to the last key.
    pub fn range_from(self, low: K) -> SortedIter[K, V] { self.between(self.before(low), self.edge(true)) }
}

// The compiler calls these for `K = String` with a `Str`, as for `Map`.
impl [K, V] SortedMap[K, V] {
    fn find_str(self, key: Str) -> (usize, usize, usize, bool) {
        var (node, height) = (self.root.addr(), self.height)
        if node == 0usize {
            return (0usize, 0usize, 0usize, false)
        }
        loop {
            let (keys, n) = (__sorted_keys[K](node).cast[String](), __sorted_len(node))
            var i = 0usize
            while i < n && __place_at[String](keys, i).as_str() < key {
                i += 1usize
            }
            if i < n && __place_at[String](keys, i).as_str() == key {
                return (node, i, height, true)
            }
            if height == 0usize {
                return (node, i, 0usize, false)
            }
            node = __sorted_child[K, V](node, i)
            height -= 1usize
        }
    }

    fn get_str(self, key: Str) -> Option[__Lent[V]] {
        let (node, i, _, is_there) = self.find_str(key)
        if is_there { Some(__lend[V](__sorted_vals[K, V](node), i)) } else { None }
    }

    fn contains_key_str(self, key: Str) -> bool { self.find_str(key).3 }

    fn remove_str(inout self, key: Str) -> Option[V] {
        let (node, i, height, is_there) = self.find_str(key)
        if !is_there {
            return None
        }
        let taken = self.take(node, i, height)
        Some(taken.1)
    }
}

impl [K, V] Drop for SortedMap[K, V] {
    fn drop(inout self) { self.clear() }
}

fn __sorted_clone[K: Clone, V: Clone](node: usize, height: usize) -> usize {
    let (made, n) = (__sorted_new[K, V](height), __sorted_len(node))
    for i in 0usize..n {
        __ptr_write[K](__sorted_keys[K](made), i, __place_at[K](__sorted_keys[K](node), i).clone())
        __ptr_write[V](__sorted_vals[K, V](made), i, __place_at[V](__sorted_vals[K, V](node), i).clone())
    }
    __sorted_set_len(made, n)
    if height > 0usize {
        for i in 0usize..n + 1usize {
            __sorted_set_child[K, V](made, i, __sorted_clone[K, V](__sorted_child[K, V](node, i), height - 1usize))
        }
    }
    made
}

impl [K: Clone, V: Clone] Clone for SortedMap[K, V] {
    fn clone(self) -> SortedMap[K, V] {
        if self.root.is_null() {
            return SortedMap[K, V].new()
        }
        let root = __sorted_clone[K, V](self.root.addr(), self.height)
        SortedMap[K, V](root: Ptr[K].from_addr(root), height: self.height, len: self.len, vals: Ptr[V].null())
    }
}

/// Keys and values in order. Both ends are places in leaves: in front of a key, or behind the last one of a leaf.
pub type SortedIter[K, V] {
    node: usize,
    idx: usize,
    end_node: usize,
    end_idx: usize,
    // For the compiler: this is a view, and not to be kept longer than the map. Always null.
    view: MutElem[V],
}

/// The key at a place in a leaf, or the one above that is behind the leaf: its node and place, and the place behind it.
fn __sorted_step[K, V](leaf: usize, idx: usize) -> (usize, usize, usize, usize) {
    var (node, i, height) = (leaf, idx, 0usize)
    while i >= __sorted_len(node) {
        i = __sorted_pos(node)
        node = __word(node)
        height += 1usize
    }
    if height == 0usize {
        return (node, i, node, i + 1usize)
    }
    (node, i, __sorted_end[K, V](__sorted_child[K, V](node, i + 1usize), height - 1usize, false), 0usize)
}

impl [K, V] Iter for SortedIter[K, V] {
    type Item = (__Lent[K], __Lent[V])
    fn next(inout self) -> Option[(__Lent[K], __Lent[V])] {
        if self.node == self.end_node && self.idx == self.end_idx {
            return None
        }
        let (node, i, next, idx) = __sorted_step[K, V](self.node, self.idx)
        self.node = next
        self.idx = idx
        Some((__lend[K](__sorted_keys[K](node), i), __lend[V](__sorted_vals[K, V](node), i)))
    }
}

impl [K, V] SortedIter[K, V] {
    /// From the last one on.
    pub fn rev(move self) -> SortedRevIter[K, V] { SortedRevIter[K, V](inner: self) }
}

pub type SortedRevIter[K, V] {
    inner: SortedIter[K, V],
}

impl [K, V] Iter for SortedRevIter[K, V] {
    type Item = (__Lent[K], __Lent[V])
    fn next(inout self) -> Option[(__Lent[K], __Lent[V])] {
        var (node, i, height) = (self.inner.end_node, self.inner.end_idx, 0usize)
        if self.inner.node == node && self.inner.idx == i {
            return None
        }
        while i == 0usize {
            i = __sorted_pos(node)
            node = __word(node)
            height += 1usize
        }
        i -= 1usize
        if height == 0usize {
            self.inner.end_idx = i
        } else {
            let leaf = __sorted_end[K, V](__sorted_child[K, V](node, i), height - 1usize, true)
            self.inner.end_node = leaf
            self.inner.end_idx = __sorted_len(leaf)
        }
        Some((__lend[K](__sorted_keys[K](node), i), __lend[V](__sorted_vals[K, V](node), i)))
    }
}

pub type SortedKeys[K, V] {
    inner: SortedIter[K, V],
}

impl [K, V] Iter for SortedKeys[K, V] {
    type Item = __Lent[K]
    fn next(inout self) -> Option[__Lent[K]] {
        match self.inner.next() {
            Some(pair) => Some(pair.0),
            None => None,
        }
    }
}

pub type SortedValues[K, V] {
    inner: SortedIter[K, V],
}

impl [K, V] Iter for SortedValues[K, V] {
    type Item = __Lent[V]
    fn next(inout self) -> Option[__Lent[V]] {
        match self.inner.next() {
            Some(pair) => Some(pair.1),
            None => None,
        }
    }
}

pub type SortedIterMut[K, V] {
    inner: SortedIter[K, V],
}

impl [K, V] Iter for SortedIterMut[K, V] {
    type Item = (__Lent[K], MutElem[V])
    fn next(inout self) -> Option[(__Lent[K], MutElem[V])] {
        if self.inner.node == self.inner.end_node && self.inner.idx == self.inner.end_idx {
            return None
        }
        let (node, i, next, idx) = __sorted_step[K, V](self.inner.node, self.inner.idx)
        self.inner.node = next
        self.inner.idx = idx
        Some((__lend[K](__sorted_keys[K](node), i), MutElem[V](ptr: __ptr_offset[V](__sorted_vals[K, V](node), i))))
    }
}

/// The keys and values themselves, in order. `len` of the map is how many are left.
pub type SortedIntoIter[K, V] {
    node: usize,
    idx: usize,
    map: SortedMap[K, V],
}

impl [K, V] Iter for SortedIntoIter[K, V] {
    type Item = (K, V)
    fn next(inout self) -> Option[(K, V)] {
        if self.map.len == 0usize {
            return None
        }
        self.map.len -= 1usize
        let (node, i, next, idx) = __sorted_step[K, V](self.node, self.idx)
        self.node = next
        self.idx = idx
        Some((__ptr_read[K](__sorted_keys[K](node), i), __ptr_read[V](__sorted_vals[K, V](node), i)))
    }
}

impl [K, V] Drop for SortedIntoIter[K, V] {
    fn drop(inout self) {
        while self.next().is_some() {}
        if !self.map.root.is_null() {
            __sorted_drop[K, V](self.map.root.addr(), self.map.height, false)
            self.map.root = Ptr[K].null()
        }
    }
}

impl [K: Show, V: Show] Show for SortedMap[K, V] {
    fn show(self, inout buf: String) {
        buf.push('{')
        for (i, pair) in self.iter().enumerate() {
            if i > 0usize {
                buf.push_str(", ")
            }
            pair.0.show(&buf)
            buf.push_str(": ")
            pair.1.show(&buf)
        }
        buf.push('}')
    }
}

impl [K: Debug, V: Debug] Debug for SortedMap[K, V] {
    fn debug(self, inout buf: String) {
        buf.push('{')
        for (i, pair) in self.iter().enumerate() {
            if i > 0usize {
                buf.push_str(", ")
            }
            pair.0.debug(&buf)
            buf.push_str(": ")
            pair.1.debug(&buf)
        }
        buf.push('}')
    }
}

pub type SortedSet[T] {
    inner: SortedMap[T, ()],
}

impl [T] SortedSet[T] {
    pub fn new() -> SortedSet[T] { SortedSet[T](inner: SortedMap[T, ()].new()) }

    pub fn len(self) -> usize { self.inner.len }

    pub fn is_empty(self) -> bool { self.inner.len == 0usize }

    /// The smallest one.
    pub fn first(self) -> Option[__Lent[T]] { self.iter().next() }

    /// The largest one.
    pub fn last(self) -> Option[__Lent[T]] { self.iter().rev().next() }

    /// Takes the smallest one out.
    pub fn pop_first(inout self) -> Option[T] {
        match self.inner.pop_first() {
            Some(pair) => Some(pair.0),
            None => None,
        }
    }

    /// Takes the largest one out.
    pub fn pop_last(inout self) -> Option[T] {
        match self.inner.pop_last() {
            Some(pair) => Some(pair.0),
            None => None,
        }
    }

    /// All in order. `.rev()` has them from the last one on.
    pub fn iter(self) -> SortedSetIter[T] { SortedSetIter[T](inner: self.inner.iter()) }

    pub fn into_iter(move self) -> SortedSetIntoIter[T] { SortedSetIntoIter[T](inner: self.inner.into_iter()) }

    pub fn clear(inout self) { self.inner.clear() }

    fn contains_str(self, val: Str) -> bool { self.inner.contains_key_str(val) }

    fn remove_str(inout self, val: Str) -> bool { self.inner.remove_str(val).is_some() }
}

impl [T: Ord] SortedSet[T] {
    /// `false` if it was there already.
    pub fn insert(inout self, move val: T) -> bool { self.inner.insert(move val, ()).is_none() }

    pub fn contains(self, val: T) -> bool { self.inner.contains_key(val) }

    /// `false` if it was not there.
    pub fn remove(inout self, val: T) -> bool { self.inner.remove(val).is_some() }

    /// Those from `low` on that are below `high`.
    pub fn range(self, low: T, high: T) -> SortedSetIter[T] { SortedSetIter[T](inner: self.inner.range(low, high)) }

    /// The same from `low` to the last one.
    pub fn range_from(self, low: T) -> SortedSetIter[T] { SortedSetIter[T](inner: self.inner.range_from(low)) }
}

impl [T: Clone] Clone for SortedSet[T] {
    fn clone(self) -> SortedSet[T] { SortedSet[T](inner: self.inner.clone()) }
}

pub type SortedSetIter[T] {
    inner: SortedIter[T, ()],
}

impl [T] SortedSetIter[T] {
    /// From the last one on.
    pub fn rev(move self) -> SortedSetRevIter[T] { SortedSetRevIter[T](inner: self.inner.rev()) }
}

impl [T] Iter for SortedSetIter[T] {
    type Item = __Lent[T]
    fn next(inout self) -> Option[__Lent[T]] {
        match self.inner.next() {
            Some(pair) => Some(pair.0),
            None => None,
        }
    }
}

pub type SortedSetRevIter[T] {
    inner: SortedRevIter[T, ()],
}

impl [T] Iter for SortedSetRevIter[T] {
    type Item = __Lent[T]
    fn next(inout self) -> Option[__Lent[T]] {
        match self.inner.next() {
            Some(pair) => Some(pair.0),
            None => None,
        }
    }
}

pub type SortedSetIntoIter[T] {
    inner: SortedIntoIter[T, ()],
}

impl [T] Iter for SortedSetIntoIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        match self.inner.next() {
            Some(pair) => Some(pair.0),
            None => None,
        }
    }
}

impl [T: Show] Show for SortedSet[T] {
    fn show(self, inout buf: String) {
        buf.push('{')
        for (i, x) in self.iter().enumerate() {
            if i > 0usize {
                buf.push_str(", ")
            }
            x.show(&buf)
        }
        buf.push('}')
    }
}

impl [T: Debug] Debug for SortedSet[T] {
    fn debug(self, inout buf: String) {
        buf.push('{')
        for (i, x) in self.iter().enumerate() {
            if i > 0usize {
                buf.push_str(", ")
            }
            x.debug(&buf)
        }
        buf.push('}')
    }
}

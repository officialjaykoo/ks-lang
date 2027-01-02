# Lookups in large tables

`prefetch` for later keys: up to 1.4x if the table is larger than the cache.

A lookup in a table that is larger than the last cache waits for memory, about 80 ns. The processor starts some of the next ones by itself. `xs.prefetch(i)` starts more of them: it loads element `i` into the cache and does not wait. It never stops the program, so `i` needs no proof.

- **Use it** if you know the keys before you need them, as from a list or a block of input, and the table has 30 MB or more.
- **Not** for tables that fit in the cache: the same speed, or a little slower. Make the table smaller first: `u32` for `u64`, and only what the lookup reads. A `Map` has no `prefetch`; use an own table as here.
- **Measured** with random keys. One table, 16 keys ahead, as in `total`: 32 MB **1.4x**, 256 MB **1.3x**, 4 MB 1.1x, less than that the same. Two tables where the first says where to look in the second, as in `people`: **1.2x** from 12 MB on, 0.9x to 1.0x below 2 MB.

```pado
@derive(Copy)
type Slot { key: u64, value: u64 }

// Keys are not 0, and at most half of the slots are used.
type Table { slots: List[Slot] }

impl Table {
    fn new(most: usize) -> Table {
        var size = 16usize
        while size < most * 2 { size *= 2 }
        Table(slots: List.filled(size, Slot(key: 0, value: 0)))
    }

    fn home(self, key: u64) -> usize {
        (key.wrapping_mul(0x9E3779B97F4A7C15) >> 20).wrapping_to_usize() & (self.slots.len() - 1)
    }

    // Where the key is, or where it would go.
    fn place(self, key: u64) -> usize {
        var i = self.home(key)
        loop {
            let there = self.slots[checked i].key
            if there == key || there == 0 { return i }
            i = (i + 1) & (self.slots.len() - 1)
        }
    }

    fn set(inout self, key: u64, value: u64) {
        let i = self.place(key)
        self.slots[checked i] = Slot(key: key, value: value)
    }
}

// One table: each step loads what a later one needs.
fn total(t: Table, keys: Slice[u64]) -> u64 {
    var sum = 0u64
    for i in 0..keys.len() {
        if keys.len() > 16 && i < keys.len() - 16 { t.slots.prefetch(t.home(keys[i + 16])) }
        sum += t.slots[checked t.place(keys[i])].value
    }
    sum
}

@derive(Copy)
type City { people: u64, area: u64 }

// Two tables: the keys in groups, and each step for all of a group before the next step.
fn people(t: Table, cities: Slice[City], keys: Slice[u64]) -> u64 {
    var sum = 0u64
    var found = List[usize].with_capacity(32)
    var at = 0usize
    while at < keys.len() {
        let group = keys[at..if keys.len() - at > 32 { at + 32 } else { keys.len() }]
        for key in group { t.slots.prefetch(t.home(key)) }
        found.clear()
        for key in group {
            let slot = t.slots[checked t.place(key)]
            if slot.key == 0 { continue }
            let i = slot.value.wrapping_to_usize()
            cities.prefetch(i)
            found.push(i)
        }
        for i in found { sum += cities[checked i].people }
        at += group.len()
    }
    sum
}

@test
fn test_lookups() {
    var t = Table.new(100)
    var cities = List[City].new()
    var keys = List[u64].new()
    for i in 0u64..100 {
        t.set(i * 7 + 1, i)
        cities.push(City(people: 1000 + i, area: 1))
        keys.push(i * 7 + 1)
    }
    keys.push(5)
    assert(total(t, keys[..]) == 4950)
    assert(people(t, cities[..], keys[..]) == 104950)
}
```

<!-- also: hash-join, join, latency, cache-miss, batch, batched, open-addressing, probing -->

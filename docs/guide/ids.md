# Ids and tables

`Table[I, T]`: a list whose index is a type of its own.

Data in lists that points to other data by number is fast, but one `usize` is as good as any other: the number of a file finds some row too. Give each kind of number its own type with `@derive(Id)`, a `type` with one field: a `u8`, `u16`, `u32`, `u64` or `usize`. A `Table` then takes that type and nothing else (E0006).

- `push` returns the id of the new element. `ids()` gives all ids, `iter()` the elements.
- `t[id]` is the element of a list, with the same proofs and the same speed. In `for id in t.ids()`, `t[id]` is proven in bounds (also with `t[id] = ..` and `t.push(..)` in the loop). An id from data needs `checked`, as any index: `t[checked id]`.
- `t[a..b]` takes two ids and gives a slice, which has plain numbers again.
- For "none", make a constant with the largest number: `push` never gives that one. An `Option[RowId]` works too, but needs twice the memory.
- `RowId(n: 3)` makes an id of a number, and `id.index()` is that number as a `usize`. Do it in few places: there the types cannot help.
- Two tables can have the same type of id. Then an id of one is taken by the other.

All methods: [`Table`](std/maps.md). For data that is also removed, take a pool: [pools](pools.md).

```pado
use std.collections.Table

@derive(Copy, Eq, Id)
type PersonId { n: u32 }

@derive(Copy, Eq, Id)
type CityId { n: u32 }

comptime let NOBODY: PersonId = PersonId(n: 0xFFFF_FFFF)

type City { name: String }

type Person { name: String, city: CityId, boss: PersonId }

type Company { cities: Table[CityId, City], people: Table[PersonId, Person] }

impl Company {
    // `self.cities[checked id]` would not compile.
    fn city_of(self, id: PersonId) -> Str {
        self.cities[checked self.people[checked id].city].name.as_str()
    }
}

@test
fn test_company() {
    var all = Company(cities: Table.new(), people: Table.new())
    let rome = all.cities.push(City(name: "Rome".to_string()))
    let ann = all.people.push(Person(name: "Ann".to_string(), city: rome, boss: NOBODY))
    let bob = all.people.push(Person(name: "Bob".to_string(), city: rome, boss: ann))
    all.people[checked bob].name.push('!')
    assert(all.city_of(bob) == "Rome")
    assert(all.people[checked bob].boss == ann)
    var bosses = 0
    for id in all.people.ids() {
        if all.people[checked id].boss == NOBODY { bosses += 1 }
    }
    assert(bosses == 1)
}
```

<!-- also: @derive(Id), typed ids, newtype, IndexVec, typed index -->

// Values to and from any format, as serde does it for Rust: a type says of what it consists, and a format how that is written. Both only
// know the traits here, and all calls are known when the program is built, so nothing is looked up while it runs.
//
// `@derive(Encode, Decode)` makes the code for a type out of the functions at the end of this file: see `compiler/check/body/derived_data.ks`.

/// A value that any format can write. `@derive(Encode)` gives it to a `type` or `enum` whose parts have it.
pub trait Encode {
    /// Hands the parts of the value to the format. What a format cannot write it remembers, and says so when it ends.
    fn encode[S: Sink](self, inout to: S)
}

/// A value that can be made of any format. `@derive(Decode)` gives it to a `type` or `enum` whose parts have it.
pub trait Decode {
    /// `decode[T, S](&from)` calls it for any `T: Decode`.
    fn decode[S: Source](inout from: S) -> Result[Self, S.Error]
}

/// A format that is written: a package implements it, and `value.encode(&sink)` calls it. The numbers are those of the place in what is
/// around: a format that needs no comma and no length does nothing with them.
pub trait Sink {
    fn put_bool(inout self, value: bool)
    /// Also for the smaller ones.
    fn put_i64(inout self, value: i64)
    fn put_u64(inout self, value: u64)
    fn put_i128(inout self, value: i128)
    fn put_u128(inout self, value: u128)
    fn put_f32(inout self, value: f32)
    fn put_f64(inout self, value: f64)
    fn put_str(inout self, value: Str)
    /// Raw bytes. A format without a byte type writes them as a list of `u8`.
    fn put_bytes(inout self, value: Slice[u8]) {
        self.begin_list(value.len())
        for i in 0usize..value.len() {
            self.begin_item(i)
            self.put_u64(value[i].to_u64())
        }
        self.end_list(value.len())
    }
    /// The `None` of an `Option`.
    fn put_none(inout self)
    /// In front of the value of a `Some`. A format in which that is seen without it does nothing.
    fn put_some(inout self) {}
    /// A `List`, an array or a tuple: `begin_item` comes in front of each value.
    fn begin_list(inout self, count: usize)
    fn begin_item(inout self, i: usize)
    fn end_list(inout self, count: usize)
    /// A `Map`: `put_key` comes in front of each value.
    fn begin_map(inout self, count: usize)
    fn put_key[K: Encode](inout self, i: usize, key: K)
    fn end_map(inout self, count: usize)
    /// A `type`: `begin_field` comes in front of each value. No name has a character in it that a text in quotes cannot have as it is.
    fn begin_fields(inout self, count: usize)
    fn begin_field(inout self, i: usize, name: Str)
    fn end_fields(inout self, count: usize)
    /// Variant `i` of an `enum`, which has `count` values. If these are more than one, `begin_item` comes in front of each.
    fn begin_variant(inout self, i: usize, name: Str, count: usize)
    fn end_variant(inout self, count: usize)
}

/// A format that is read: a package implements it, and `decode[T, S](&source)` calls it. Whatever is asked for and not there is an error.
pub trait Source {
    /// The format knows where it is, so an error can say the place.
    type Error
    /// The error at the place where the last value was.
    fn fail(inout self, why: Fault) -> Self.Error
    fn take_bool(inout self) -> Result[bool, Self.Error]
    /// Also for the smaller ones.
    fn take_i64(inout self) -> Result[i64, Self.Error]
    fn take_u64(inout self) -> Result[u64, Self.Error]
    fn take_i128(inout self) -> Result[i128, Self.Error]
    fn take_u128(inout self) -> Result[u128, Self.Error]
    fn take_f32(inout self) -> Result[f32, Self.Error]
    fn take_f64(inout self) -> Result[f64, Self.Error]
    fn take_string(inout self) -> Result[String, Self.Error]
    /// Raw bytes. A format without a byte type reads them as a list of `u8`.
    fn take_bytes(inout self) -> Result[Bytes, Self.Error] {
        let count = self.begin_list()?
        var made = Bytes.with_capacity(count.min(__MOST_AT_ONCE))
        while self.next_item(made.len(), count)? {
            made.push(__fits[u8, Self](&self, self.take_u64()?.try_to_u8())?)
        }
        Ok(made)
    }
    /// Whether there is a `None`, which it takes. Else the value of the `Some` comes next.
    fn take_none(inout self) -> Result[bool, Self.Error]
    /// The number of values that follow, if the format says so in front of them, or else 0.
    fn begin_list(inout self) -> Result[usize, Self.Error]
    /// Whether value `i` comes next, and not the end, which it takes. `count` is what `begin_list` gave.
    fn next_item(inout self, i: usize, count: usize) -> Result[bool, Self.Error]
    fn begin_map(inout self) -> Result[usize, Self.Error]
    /// Key `i`, behind which its value comes, or `None` at the end.
    fn take_key[K: Decode](inout self, i: usize, count: usize) -> Result[Option[K], Self.Error]
    fn begin_fields(inout self) -> Result[(), Self.Error]
    /// Whether field `i`, counted as they come, has this name; then its value comes next. The fields are asked for in their order as long
    /// as this says yes. `Ok(false)` is never wrong, only slower: `next_field` comes then, and nothing may be taken for it.
    fn next_is(inout self, i: usize, name: Str) -> Result[bool, Self.Error]
    /// The number in `names` of the field that comes next, or `names.len()` at the end, which it takes. It passes over fields with other
    /// names. `at` is the one that may come next, or `names.len()`. `i` counts the fields that were asked for.
    fn next_field(inout self, i: usize, names: Slice[Str], at: usize) -> Result[usize, Self.Error]
    /// The number in `names` of the variant. A name that is not there is an error.
    fn begin_variant(inout self, names: Slice[Str]) -> Result[usize, Self.Error]
    /// Comes next, with the number of values that the variant has. If these are more than one, `next_item` is asked in front of each and at
    /// their end.
    fn begin_values(inout self, count: usize) -> Result[(), Self.Error]
    fn end_values(inout self, count: usize) -> Result[(), Self.Error]
}

/// What is wrong with a value that a format could read. `Source.fail` makes an error of it.
pub enum Fault {
    /// A field that is no `Option` is not there.
    Missing(Str),
    /// A field is there twice.
    Twice(Str),
    /// A number does not fit into its type.
    Range,
    /// An array, a tuple or a variant has another number of values than this.
    Count(usize),
    /// What else a `decode` finds: a text that says what is wanted.
    Other(Str),
}

/// A value of the type `T` from a format.
pub fn decode[T: Decode, S: Source](inout from: S) -> Result[T, S.Error] {
    __abort("no body")
}

impl Encode for bool {
    fn encode[S: Sink](self, inout to: S) { to.put_bool(self) }
}
impl Decode for bool {
    fn decode[S: Source](inout from: S) -> Result[bool, S.Error] { from.take_bool() }
}
impl Encode for i64 {
    fn encode[S: Sink](self, inout to: S) { to.put_i64(self) }
}
impl Decode for i64 {
    fn decode[S: Source](inout from: S) -> Result[i64, S.Error] { from.take_i64() }
}
impl Encode for u64 {
    fn encode[S: Sink](self, inout to: S) { to.put_u64(self) }
}
impl Decode for u64 {
    fn decode[S: Source](inout from: S) -> Result[u64, S.Error] { from.take_u64() }
}
impl Encode for i128 {
    fn encode[S: Sink](self, inout to: S) { to.put_i128(self) }
}
impl Decode for i128 {
    fn decode[S: Source](inout from: S) -> Result[i128, S.Error] { from.take_i128() }
}
impl Encode for u128 {
    fn encode[S: Sink](self, inout to: S) { to.put_u128(self) }
}
impl Decode for u128 {
    fn decode[S: Source](inout from: S) -> Result[u128, S.Error] { from.take_u128() }
}
impl Encode for f32 {
    fn encode[S: Sink](self, inout to: S) { to.put_f32(self) }
}
impl Decode for f32 {
    fn decode[S: Source](inout from: S) -> Result[f32, S.Error] { from.take_f32() }
}
impl Encode for f64 {
    fn encode[S: Sink](self, inout to: S) { to.put_f64(self) }
}
impl Decode for f64 {
    fn decode[S: Source](inout from: S) -> Result[f64, S.Error] { from.take_f64() }
}
impl Encode for i8 {
    fn encode[S: Sink](self, inout to: S) { to.put_i64(self.to_i64()) }
}
impl Decode for i8 {
    fn decode[S: Source](inout from: S) -> Result[i8, S.Error] { __fits[i8, S](&from, from.take_i64()?.try_to_i8()) }
}
impl Encode for i16 {
    fn encode[S: Sink](self, inout to: S) { to.put_i64(self.to_i64()) }
}
impl Decode for i16 {
    fn decode[S: Source](inout from: S) -> Result[i16, S.Error] { __fits[i16, S](&from, from.take_i64()?.try_to_i16()) }
}
impl Encode for i32 {
    fn encode[S: Sink](self, inout to: S) { to.put_i64(self.to_i64()) }
}
impl Decode for i32 {
    fn decode[S: Source](inout from: S) -> Result[i32, S.Error] { __fits[i32, S](&from, from.take_i64()?.try_to_i32()) }
}
impl Encode for isize {
    fn encode[S: Sink](self, inout to: S) { to.put_i64(self.to_i64()) }
}
impl Decode for isize {
    fn decode[S: Source](inout from: S) -> Result[isize, S.Error] { __fits[isize, S](&from, from.take_i64()?.try_to_isize()) }
}
impl Encode for u8 {
    fn encode[S: Sink](self, inout to: S) { to.put_u64(self.to_u64()) }
}
impl Decode for u8 {
    fn decode[S: Source](inout from: S) -> Result[u8, S.Error] { __fits[u8, S](&from, from.take_u64()?.try_to_u8()) }
}
impl Encode for u16 {
    fn encode[S: Sink](self, inout to: S) { to.put_u64(self.to_u64()) }
}
impl Decode for u16 {
    fn decode[S: Source](inout from: S) -> Result[u16, S.Error] { __fits[u16, S](&from, from.take_u64()?.try_to_u16()) }
}
impl Encode for u32 {
    fn encode[S: Sink](self, inout to: S) { to.put_u64(self.to_u64()) }
}
impl Decode for u32 {
    fn decode[S: Source](inout from: S) -> Result[u32, S.Error] { __fits[u32, S](&from, from.take_u64()?.try_to_u32()) }
}
impl Encode for usize {
    fn encode[S: Sink](self, inout to: S) { to.put_u64(self.to_u64()) }
}
impl Decode for usize {
    fn decode[S: Source](inout from: S) -> Result[usize, S.Error] { __fits[usize, S](&from, from.take_u64()?.try_to_usize()) }
}

fn __fits[T, S: Source](inout from: S, value: Option[T]) -> Result[T, S.Error] {
    match value {
        Some(value) => Ok(value),
        None => Err(from.fail(Fault.Range)),
    }
}

impl Encode for Str {
    fn encode[S: Sink](self, inout to: S) { to.put_str(self) }
}
impl Encode for String {
    fn encode[S: Sink](self, inout to: S) { to.put_str(self.as_str()) }
}
impl Decode for String {
    fn decode[S: Source](inout from: S) -> Result[String, S.Error] { from.take_string() }
}
impl Encode for Bytes {
    fn encode[S: Sink](self, inout to: S) { to.put_bytes(self.as_slice()) }
}
impl Decode for Bytes {
    fn decode[S: Source](inout from: S) -> Result[Bytes, S.Error] { from.take_bytes() }
}
impl Encode for Slice[u8] {
    fn encode[S: Sink](self, inout to: S) { to.put_bytes(self) }
}
/// A text of one character.
impl Encode for char {
    fn encode[S: Sink](self, inout to: S) {
        var text = String.new()
        text.push(self)
        to.put_str(text.as_str())
    }
}
impl Decode for char {
    fn decode[S: Source](inout from: S) -> Result[char, S.Error] {
        let text = from.take_string()?
        var all = text.as_str().chars()
        match all.next() {
            Some(c) => if all.next().is_none() { return Ok(c) },
            None => {}
        }
        Err(from.fail(Fault.Other("a text of one character")))
    }
}

impl[T: Encode] Encode for Option[T] {
    fn encode[S: Sink](self, inout to: S) {
        match self {
            Some(value) => {
                to.put_some()
                value.encode(&to)
            }
            None => to.put_none(),
        }
    }
}
impl[T: Decode] Decode for Option[T] {
    fn decode[S: Source](inout from: S) -> Result[Option[T], S.Error] {
        if from.take_none()? {
            return Ok(None)
        }
        Ok(Some(decode[T, S](&from)?))
    }
}

/// As its value: the box is not seen.
impl[T: Encode] Encode for Box[T] {
    fn encode[S: Sink](self, inout to: S) { self.value().encode(&to) }
}
impl[T: Decode] Decode for Box[T] {
    fn decode[S: Source](inout from: S) -> Result[Box[T], S.Error] { Ok(Box[T].new(decode[T, S](&from)?)) }
}

impl[T: Encode] Encode for List[T] {
    fn encode[S: Sink](self, inout to: S) {
        to.begin_list(self.len())
        for i in 0usize..self.len() {
            to.begin_item(i)
            self[i].encode(&to)
        }
        to.end_list(self.len())
    }
}
/// How much is made room for at once: what a file says of its length may be wrong.
comptime let __MOST_AT_ONCE: usize = 1024

impl[T: Decode] Decode for List[T] {
    fn decode[S: Source](inout from: S) -> Result[List[T], S.Error] {
        let count = from.begin_list()?
        var made = List[T].with_capacity(count.min(__MOST_AT_ONCE))
        while from.next_item(made.len(), count)? {
            made.push(decode[T, S](&from)?)
        }
        Ok(made)
    }
}

impl[T: Encode, comptime N: usize] Encode for Array[T, N] {
    fn encode[S: Sink](self, inout to: S) {
        to.begin_list(N)
        for i in 0usize..N {
            to.begin_item(i)
            self[i].encode(&to)
        }
        to.end_list(N)
    }
}
impl[T: Decode, comptime N: usize] Decode for Array[T, N] {
    fn decode[S: Source](inout from: S) -> Result[Array[T, N], S.Error] {
        let count = from.begin_list()?
        // Room for the array, and not on the heap. It counts as empty until all values are there.
        var room: Option[Array[T, N]] = None
        let p = ptr_of(&room).cast[T]()
        var i = 0usize
        var wrong: Option[S.Error] = None
        while i < N && wrong.is_none() {
            match __value_of_list[T, S](&from, i, count, N) {
                Ok(value) => {
                    __ptr_write[T](p, i, move value)
                    i += 1usize
                }
                Err(e) => { wrong = Some(e) }
            }
        }
        if wrong.is_none() {
            match __end_of_list[S](&from, count, N) {
                Ok(_) => {}
                Err(e) => { wrong = Some(e) }
            }
        }
        match wrong {
            Some(e) => {
                for k in 0usize..i {
                    __ptr_drop_in_place[T](p, k)
                }
                __mem_forget[Option[Array[T, N]]](move room)
                Err(e)
            }
            None => {
                let made = __ptr_read[Array[T, N]](p.cast[Array[T, N]](), 0usize)
                __mem_forget[Option[Array[T, N]]](move room)
                Ok(made)
            }
        }
    }
}

impl[K: Encode, V: Encode] Encode for Map[K, V] {
    fn encode[S: Sink](self, inout to: S) {
        to.begin_map(self.len())
        var i = 0usize
        for slot in 0usize..self.cap {
            if __ptr_read[u8](self.ctrl, slot) >= 0x80u8 {
                to.put_key(i, __place_at[K](self.keys, slot))
                __place_at[V](self.vals, slot).encode(&to)
                i += 1usize
            }
        }
        to.end_map(self.len())
    }
}
/// A key that is there twice is an error, as for the fields of a type.
impl[K: Decode + Hash + Eq, V: Decode] Decode for Map[K, V] {
    fn decode[S: Source](inout from: S) -> Result[Map[K, V], S.Error] {
        let count = from.begin_map()?
        var made = Map[K, V].with_capacity(count.min(__MOST_AT_ONCE))
        while true {
            match from.take_key[K](made.len(), count)? {
                Some(key) => {
                    let value = decode[V, S](&from)?
                    if made.insert(move key, move value).is_some() {
                        return Err(from.fail(Fault.Twice("a key")))
                    }
                }
                None => break,
            }
        }
        Ok(made)
    }
}

impl[K: Encode, V: Encode] Encode for SortedMap[K, V] {
    fn encode[S: Sink](self, inout to: S) {
        to.begin_map(self.len())
        for (i, pair) in self.iter().enumerate() {
            to.put_key(i, pair.0)
            pair.1.encode(&to)
        }
        to.end_map(self.len())
    }
}
impl[K: Decode + Ord, V: Decode] Decode for SortedMap[K, V] {
    fn decode[S: Source](inout from: S) -> Result[SortedMap[K, V], S.Error] {
        let count = from.begin_map()?
        var made = SortedMap[K, V].new()
        while true {
            match from.take_key[K](made.len(), count)? {
                Some(key) => {
                    let value = decode[V, S](&from)?
                    if made.insert(move key, move value).is_some() {
                        return Err(from.fail(Fault.Twice("a key")))
                    }
                }
                None => break,
            }
        }
        Ok(made)
    }
}

// The other containers are lists. A value that is there twice is an error for a set, as a key is for a map.

impl[T: Encode] Encode for Set[T] {
    fn encode[S: Sink](self, inout to: S) {
        to.begin_list(self.len())
        var i = 0usize
        for slot in 0usize..self.inner.cap {
            if __ptr_read[u8](self.inner.ctrl, slot) >= 0x80u8 {
                to.begin_item(i)
                __place_at[T](self.inner.keys, slot).encode(&to)
                i += 1usize
            }
        }
        to.end_list(self.len())
    }
}
impl[T: Decode + Hash + Eq] Decode for Set[T] {
    fn decode[S: Source](inout from: S) -> Result[Set[T], S.Error] {
        let count = from.begin_list()?
        var made = Set[T].with_capacity(count.min(__MOST_AT_ONCE))
        while from.next_item(made.len(), count)? {
            if !made.insert(decode[T, S](&from)?) {
                return Err(from.fail(Fault.Twice("a value")))
            }
        }
        Ok(made)
    }
}
impl[T: Encode] Encode for SortedSet[T] {
    fn encode[S: Sink](self, inout to: S) {
        to.begin_list(self.len())
        for (i, value) in self.iter().enumerate() {
            to.begin_item(i)
            value.encode(&to)
        }
        to.end_list(self.len())
    }
}
impl[T: Decode + Ord] Decode for SortedSet[T] {
    fn decode[S: Source](inout from: S) -> Result[SortedSet[T], S.Error] {
        let count = from.begin_list()?
        var made = SortedSet[T].new()
        while from.next_item(made.len(), count)? {
            if !made.insert(decode[T, S](&from)?) {
                return Err(from.fail(Fault.Twice("a value")))
            }
        }
        Ok(made)
    }
}
impl[T: Encode] Encode for Deque[T] {
    fn encode[S: Sink](self, inout to: S) {
        to.begin_list(self.len())
        for i in 0usize..self.len() {
            to.begin_item(i)
            self.value(i).encode(&to)
        }
        to.end_list(self.len())
    }
}
impl[T: Decode] Decode for Deque[T] {
    fn decode[S: Source](inout from: S) -> Result[Deque[T], S.Error] {
        let count = from.begin_list()?
        var made = Deque[T].with_capacity(count.min(__MOST_AT_ONCE))
        while from.next_item(made.len(), count)? {
            made.push_back(decode[T, S](&from)?)
        }
        Ok(made)
    }
}
/// In no certain order, only that the first one is the first.
impl[T: Encode] Encode for PriorityQueue[T] {
    fn encode[S: Sink](self, inout to: S) { self.all.encode(&to) }
}
impl[T: Decode + Ord] Decode for PriorityQueue[T] {
    fn decode[S: Source](inout from: S) -> Result[PriorityQueue[T], S.Error] { Ok(PriorityQueue[T].from_list(decode[List[T], S](&from)?)) }
}
/// Only the values: the place of each is its id.
impl[I: Id, T: Encode] Encode for Table[I, T] {
    fn encode[S: Sink](self, inout to: S) { self.rows.encode(&to) }
}
impl[I: Id, T: Decode] Decode for Table[I, T] {
    fn decode[S: Source](inout from: S) -> Result[Table[I, T], S.Error] { Ok(Table[I, T].from_list(decode[List[T], S](&from)?)) }
}

// What a derived `encode` or `decode` consists of. Tuples have the first of these too.

fn __encode_list[S: Sink](inout to: S, count: usize) { to.begin_list(count) }
fn __encode_item[T: Encode, S: Sink](value: T, inout to: S, i: usize) {
    to.begin_item(i)
    value.encode(&to)
}
fn __encode_list_end[S: Sink](inout to: S, count: usize) { to.end_list(count) }
fn __encode_fields[S: Sink](inout to: S, count: usize) { to.begin_fields(count) }
fn __encode_field[T: Encode, S: Sink](value: T, inout to: S, i: usize, name: Str) {
    to.begin_field(i, name)
    value.encode(&to)
}
fn __encode_fields_end[S: Sink](inout to: S, count: usize) { to.end_fields(count) }
fn __encode_variant[S: Sink](inout to: S, i: usize, name: Str, count: usize) { to.begin_variant(i, name, count) }
fn __encode_value[T: Encode, S: Sink](value: T, inout to: S) { value.encode(&to) }
fn __encode_variant_end[S: Sink](inout to: S, count: usize) { to.end_variant(count) }

fn __decode_list[S: Source](inout from: S) -> Result[usize, S.Error] { from.begin_list() }
/// Value `i` of a list that has to have `wanted`.
fn __value_of_list[T: Decode, S: Source](inout from: S, i: usize, count: usize, wanted: usize) -> Result[T, S.Error] {
    if !from.next_item(i, count)? {
        return Err(from.fail(Fault.Count(wanted)))
    }
    decode[T, S](&from)
}
fn __end_of_list[S: Source](inout from: S, count: usize, wanted: usize) -> Result[(), S.Error] {
    if from.next_item(wanted, count)? {
        return Err(from.fail(Fault.Count(wanted)))
    }
    Ok(())
}
fn __decode_fields[S: Source](inout from: S) -> Result[(), S.Error] { from.begin_fields() }
/// Field `k`, if it comes right behind those before it, which are all there: `at` is how many that are. Gives how many there are now.
fn __decode_next[T: Decode, S: Source](inout from: S, inout field: Option[T], k: usize, name: Str, at: usize) -> Result[usize, S.Error] {
    if at != k || !from.next_is(k, name)? {
        return Ok(at)
    }
    field = Some(decode[T, S](&from)?)
    Ok(k + 1usize)
}
fn __decode_which[S: Source](inout from: S, i: usize, names: Slice[Str], at: usize) -> Result[usize, S.Error] { from.next_field(i, names, at) }
fn __decode_field[T: Decode, S: Source](inout from: S, inout field: Option[T], name: Str) -> Result[(), S.Error] {
    if field.is_some() {
        return Err(from.fail(Fault.Twice(name)))
    }
    field = Some(decode[T, S](&from)?)
    Ok(())
}
fn __field_there[T, S: Source](inout from: S, move field: Option[T], name: Str) -> Result[T, S.Error] {
    match field {
        Some(value) => Ok(value),
        None => Err(from.fail(Fault.Missing(name))),
    }
}
/// The same for a field that is an `Option`.
fn __field_or_none[T](move field: Option[Option[T]]) -> Option[T] {
    match field {
        Some(value) => value,
        None => None,
    }
}
fn __decode_variant[S: Source](inout from: S, names: Slice[Str]) -> Result[usize, S.Error] {
    let i = from.begin_variant(names)?
    if i >= names.len() {
        return Err(from.fail(Fault.Other("the name of a variant")))
    }
    Ok(i)
}
fn __decode_values[S: Source](inout from: S, count: usize) -> Result[(), S.Error] { from.begin_values(count) }
fn __decode_value[T: Decode, S: Source](inout from: S, i: usize, count: usize) -> Result[T, S.Error] {
    if count == 1usize {
        return decode[T, S](&from)
    }
    __value_of_list[T, S](&from, i, count, count)
}
fn __decode_values_end[S: Source](inout from: S, count: usize) -> Result[(), S.Error] {
    if count > 1usize {
        __end_of_list[S](&from, count, count)?
    }
    from.end_values(count)
}
fn __encode_unit[S: Sink](inout to: S) { to.put_none() }
fn __decode_unit[S: Source](inout from: S) -> Result[(), S.Error] {
    if from.take_none()? {
        return Ok(())
    }
    Err(from.fail(Fault.Other("null")))
}

// `@derive(Encode, Decode)` and what std gives both, with the format of `words.ks`. Run by `tests/derive_data.rs`.

use std.collections.Deque
use std.collections.PriorityQueue
use std.collections.SortedMap
use std.collections.SortedSet
use std.collections.Table
use std.data.decode
use std.data.Decode
use std.data.Encode
use std.data.Fault
use std.data.Sink
use std.data.Source
use words.read
use words.Reader
use words.written

@derive(Encode, Decode)
type User {
    id: u32,
    @name("userName")
    name: String,
    tags: List[String],
    next: Option[i64],
}

@derive(Encode, Decode)
enum Shape {
    Empty,
    Round(f64),
    Line(i32, i32),
    Box(width: u8, height: Option[u8]),
    Many(List[Shape]),
}

@derive(Encode, Decode)
type Page[T] {
    items: List[T],
    next: Option[Box[Page[T]]],
}

@derive(Encode, Decode)
type Nothing {}

@derive(Encode, Decode)
enum Only { One(String) }

@derive(Encode, Decode)
type Rest {
    a: (i8, bool, char),
    b: Array[String, 2],
    c: Map[u16, String],
    d: (u128, i128),
    e: (f32, usize, isize),
    f: Nothing,
}

@derive(Encode)
type Looks { text: Str, one: char }

// By hand: a number as a text.
type Hex { value: u64 }
impl Encode for Hex {
    fn encode[S: Sink](self, inout to: S) { to.put_str(f"{self.value:x}".to_string().as_str()) }
}
impl Decode for Hex {
    fn decode[S: Source](inout from: S) -> Result[Hex, S.Error] {
        let text = from.take_string()?
        if text.as_str() == "ff" { Ok(Hex(value: 255)) } else { Err(from.fail(Fault.Other("a hex number"))) }
    }
}

@derive(Encode, Decode)
type HasHex { of: Hex }

// Prints what is not as it should be.
fn same(io: Io, made: Str, wanted: Str) {
    if made != wanted { io.println(f"{made}   and not   {wanted}") }
}

fn becomes[T: Encode + Decode](io: Io, text: Str, wanted: Str) {
    let made = match read[T](text) {
        Ok(value) => written(value),
        Err(e) => e,
    }
    same(io, made.as_str(), wanted)
}

// The text is what comes out when it is read and written again.
fn stays[T: Encode + Decode](io: Io, text: Str) { becomes[T](io, text, text) }

fn check_fields(io: Io) {
    let user = User(id: 7, name: "ann".to_string(), tags: List.new(), next: Some(-3))
    same(io, written(user).as_str(), "( id 7 userName \"ann\" tags [ ] next -3 )")
    let made = read[User]("( id 7 userName \"ann\" tags [ \"a\" \"b\" ] next -3 )").unwrap()
    assert(made.id == 7 && made.name.as_str() == "ann" && made.tags.len() == 2 && made.next.unwrap_or(0) == -3)
    stays[User](io, "( id 7 userName \"ann\" tags [ ] next - )")
    // Another order, others between them, and an `Option` that is not there.
    becomes[User](io, "( tags [ ] userName \"x\" id 1 )", "( id 1 userName \"x\" tags [ ] next - )")
    becomes[User](io, "( id 1 more ( a [ 1 2 ] ) userName \"x\" tags [ ] last 4 )", "( id 1 userName \"x\" tags [ ] next - )")
    stays[Nothing](io, "( )")
    becomes[Nothing](io, "( a 1 )", "( )")
}

fn check_wrong_fields(io: Io) {
    becomes[User](io, "( id 1 tags [ ] )", "word 7: `userName` is missing")
    becomes[User](io, "( id 1 userName \"x\" id 2 tags [ ] )", "word 6: `id` is there twice")
    becomes[User](io, "( id 4294967296 userName \"x\" tags [ ] )", "word 3: the number does not fit")
    becomes[User](io, "( id -1 userName \"x\" tags [ ] )", "word 3: needs a number")
    becomes[User](io, "( id 1 userName 5 )", "word 5: needs a text")
    becomes[User](io, "( id 1 userName \"x\" tags [ \"a\" 5 ] )", "word 9: needs a text")
    becomes[User](io, "( name \"x\" id 1 tags [ ] )", "word 9: `userName` is missing")
}

fn check_order() {
    // Fields in the order of the type are never searched for.
    var from = Reader.new("( id 7 userName \"ann\" tags [ ] next 1 )")
    assert(decode[User, Reader](&from).is_ok() && from.searches == 0)
    var other = Reader.new("( id 7 tags [ ] userName \"ann\" next 1 )")
    assert(decode[User, Reader](&other).is_ok() && other.searches == 3)
}

fn check_enums(io: Io) {
    for text in ["< Empty >", "< Round 1.5 >", "< Line [ 1 -2 ] >", "< Box ( width 1 height 2 ) >", "< Box ( width 1 height - ) >", "< Many [ < Empty > < Many [ ] > ] >"][..] { stays[Shape](io, text) }
    stays[Only](io, "< One \"x\" >")
    becomes[Shape](io, "< Box ( width 1 ) >", "< Box ( width 1 height - ) >")
    becomes[Shape](io, "< Box ( height 1 ) >", "word 6: `width` is missing")
    becomes[Shape](io, "< Oval 1 >", "word 2: needs another variant")
    becomes[Shape](io, "< Line [ 1 ] >", "word 5: needs 2 values")
    becomes[Shape](io, "< Line [ 1 2 3 ] >", "word 5: needs 2 values")
    becomes[Shape](io, "< Empty 1 >", "word 3: needs `>`")
}

fn check_std(io: Io) {
    stays[Page[i64]](io, "( items [ 1 2 ] next ( items [ 3 ] next - ) )")
    stays[Page[Shape]](io, "( items [ < Empty > ] next - )")
    let rest = "( a [ -128 yes \"é\" ] b [ \"x\" \"y\" ] c { 1 \"one\" } d [ 1 -1 ] e [ 0.5 1 -1 ] f ( ) )"
    stays[Rest](io, rest)
    stays[HasHex](io, "( of \"ff\" )")
    becomes[HasHex](io, "( of \"xy\" )", "word 3: needs a hex number")
    becomes[(i8, bool)](io, "[ 1 ]", "word 3: needs 2 values")
    becomes[(i8, bool)](io, "[ 1 no 3 ]", "word 3: needs 2 values")
    becomes[(i8, bool)](io, "[ 128 no ]", "word 2: the number does not fit")
    // What an array has when the error comes is dropped.
    becomes[Array[String, 2]](io, "[ \"a\" ]", "word 3: needs 2 values")
    becomes[Array[String, 2]](io, "[ \"a\" \"b\" \"c\" ]", "word 3: needs 2 values")
    becomes[Array[String, 2]](io, "[ \"a\" 5 ]", "word 3: needs a text")
    stays[Array[Box[u64], 3]](io, "[ 1 2 3 ]")
    becomes[Map[u8, u8]](io, "{ 1 2 1 3 }", "word 5: `a key` is there twice")
    becomes[char](io, "\"ab\"", "word 1: needs a text of one character")
    same(io, written(Looks(text: "a", one: 'b')).as_str(), "( text \"a\" one \"b\" )")
    same(io, written([1u8, 2u8]).as_str(), "[ 1 2 ]")
}

@derive(Id, Copy, Eq)
type UserId { n: u8 }

fn check_containers(io: Io) {
    becomes[Set[u8]](io, "[ 1 ]", "[ 1 ]")
    becomes[Set[u8]](io, "[ 1 2 1 ]", "word 4: `a value` is there twice")
    assert(read[Set[u8]]("[ 3 1 2 ]").unwrap().len() == 3)
    becomes[SortedSet[String]](io, "[ \"b\" \"a\" ]", "[ \"a\" \"b\" ]")
    becomes[SortedSet[String]](io, "[ \"b\" \"b\" ]", "word 3: `a value` is there twice")
    becomes[SortedMap[u8, String]](io, "{ 2 \"two\" 1 \"one\" }", "{ 1 \"one\" 2 \"two\" }")
    becomes[SortedMap[u8, String]](io, "{ 2 \"two\" 2 \"one\" }", "word 5: `a key` is there twice")
    stays[Deque[String]](io, "[ \"a\" \"b\" ]")
    stays[Table[UserId, String]](io, "[ \"a\" \"b\" ]")
    var queue = read[PriorityQueue[u8]]("[ 5 1 3 ]").unwrap()
    same(io, written(queue).as_str(), "[ 1 5 3 ]")
    assert(queue.pop_first().unwrap() == 1 && queue.pop_first().unwrap() == 3)
    // From the middle of its memory on.
    var turned = Deque[i64].new()
    for i in 0..6 { turned.push_back(i) }
    for i in 6..10 {
        let _ = turned.pop_front()
        turned.push_back(i)
    }
    same(io, written(turned).as_str(), "[ 4 5 6 7 8 9 ]")
}

@derive(Encode, Decode, Eq)
enum Wire {
    @name("empty")
    Empty,
    @name("one_val")
    One(i32),
    @name("pair-val")
    Pair(i32, String),
    @name("box_val")
    Boxed(w: i32, h: i32),
}

fn check_variant_names(io: Io) {
    same(io, written(Wire.Empty).as_str(), "< empty >")
    same(io, written(Wire.One(7i32)).as_str(), "< one_val 7 >")
    same(io, written(Wire.Pair(1i32, "a".to_string())).as_str(), "< pair-val [ 1 \"a\" ] >")
    same(io, written(Wire.Boxed(w: 3i32, h: 4i32)).as_str(), "< box_val ( w 3 h 4 ) >")
    assert(read[Wire]("< empty >").unwrap() == Wire.Empty)
    assert(read[Wire]("< one_val 7 >").unwrap() == Wire.One(7i32))
    assert(read[Wire]("< pair-val [ 1 \"a\" ] >").unwrap() == Wire.Pair(1i32, "a".to_string()))
    assert(read[Wire]("< box_val ( w 3 h 4 ) >").unwrap() == Wire.Boxed(w: 3i32, h: 4i32))
    becomes[Wire](io, "< Empty >", "word 2: needs another variant")
}

fn main() {
    let io = BlockingIo.new()
    check_fields(io)
    check_wrong_fields(io)
    check_order()
    check_enums(io)
    check_std(io)
    check_containers(io)
    check_variant_names(io)
    io.println("done")
}

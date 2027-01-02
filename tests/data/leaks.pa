// Each word of a text once wrong, and once not there: what was read before it is dropped. Run with `--count-allocs` by `tests/derive_data.rs`.

use words.read
@derive(Decode)
type User { name: String, tags: List[String], pair: (String, String), two: Array[String, 2], next: Option[Box[User]], shape: Shape, by: Map[String, String] }
@derive(Decode)
enum Shape { Empty, One(String), Two(String, List[String]), Named(a: String, b: Option[String]) }

fn try_all(whole: Str) -> usize {
    var wrong = 0usize
    var words = List[String].new()
    for w in whole.split(" ") { words.push(w.to_string()) }
    // Each word once wrong, and once not there.
    for i in 0..words.len() {
        for how in 0..2usize {
            var text = String.new()
            for (k, w) in words.iter().enumerate() {
                if k == i && how == 1 { continue }
                if !text.is_empty() { text.push(' ') }
                text.push_str(if k == i { "?" } else { w.as_str() })
            }
            if read[User](text.as_str()).is_err() { wrong += 1 }
        }
    }
    assert(read[User](whole).is_ok())
    wrong
}

fn main() {
    let io = BlockingIo.new()
    let inner = "( name \"b\" tags [ \"x\" ] pair [ \"p\" \"q\" ] two [ \"1\" \"2\" ] shape < Two [ \"t\" [ \"u\" ] ] > by { \"k\" \"v\" } )"
    let whole = f"( name \"a\" tags [ \"x\" \"y\" ] two [ \"1\" \"2\" ] pair [ \"p\" \"q\" ] next {inner} shape < Named ( b \"n\" a \"m\" ) > by {{ \"k\" \"v\" \"l\" \"w\" }} )".to_string()
    let (a, d) = (alloc_count(), dealloc_count())
    let wrong = try_all(whole.as_str())
    io.println(f"{wrong} wrong, {alloc_count() - a - (dealloc_count() - d)} left")
}

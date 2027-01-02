// Tasks of a group that give a result, with and without something to drop, also one that nobody waits for.

fn count(io: Io, words: List[String]) -> usize {
    let half = words.len() / 2
    task_group g {
        let a = g.start(fn() { words[checked ..half].iter().map(fn(w) => w.byte_len()).sum() })
        let b = words[checked half..].iter().map(fn(w) => w.byte_len()).sum()
        a.wait(io) + b
    }
}

fn joined(io: Io, words: List[String]) -> String {
    task_group g {
        let a = g.start(fn() {
            var all = String.new()
            for w in words { all.push_str(w.as_str()) }
            all
        })
        let _ = g.start(fn() { words[checked 0].clone() })
        a.wait(io)
    }
}

fn main() {
    let io = BlockingIo.new()
    var words = List[String].new()
    for i in 0..10 { words.push(f"w{i}".to_string()) }
    io.println(f"{count(io, words)} {joined(io, words)}".to_string().as_str())
}

// A search for the place where a number belongs, and a checked call there. The check is right in every round.

fn add(x: u32, inout all: List[u32]) {
    var (low, high) = (0usize, all.len())
    while low < high {
        let middle = low + (high - low) / 2
        if all[checked middle] == x { return }
        if all[checked middle] < x { low = middle + 1 } else { high = middle }
    }
    all.insert(checked low, x)
}

fn main() {
    let io = BlockingIo.new()
    var all = List[u32].new()
    for x in [5u32, 1, 9, 5, 7, 0, 9, 3][..] { add(x, &all) }
    for x in all { io.println(f"{x}") }
}

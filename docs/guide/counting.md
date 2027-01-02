# Counting and grouping

The fastest key: an index, then a view, then a map of your own numbers.

| Keys | Use | Measured against `Map` with a plain key |
|---|---|---|
| numbers from a small range, here 65536 | a `List`, with the key as the index | **3.6x** to **5.8x** |
| words of a text that stays | `Map[Str, V]`: views, nothing is copied | **3.9x** `Map[String, V]` |
| words that do not stay | `Map[String, usize]` and a `List` of the values: `get(word)` takes a `Str`, so only a new word is copied | **3.3x** |
| integers that your program made | `Map[TrustedKey[u64], V]` | **1.05x** to **1.1x** |
| all others | `Map[K, V]` | |

**Never use `TrustedKey` for numbers from outside**, such as a file or the network. It has no secret seed, so somebody can send keys that all fall into the same place, and the program hangs.

```pado
// The keys are views of `text`: no word is copied.
fn count_words(text: Str) -> Map[Str, i64] {
    var counts = Map[Str, i64].new()
    for word in text.split(" ") {
        counts.update(move word, 0, fn(n) => n + 1)
    }
    counts
}

// Keys from 0 to 65535.
fn count_small(xs: Slice[u16]) -> List[u32] {
    var counts = List[u32].filled(65536, 0)
    for x in xs {
        counts[checked x.to_usize()] += 1
    }
    counts
}

// Keys that this program made itself, never numbers from outside.
fn count_own(xs: Slice[u64]) -> Map[TrustedKey[u64], u32] {
    var counts = Map[TrustedKey[u64], u32].new()
    for x in xs {
        counts.update(TrustedKey.new(x), 0, fn(n) => n + 1)
    }
    counts
}

@test
fn test_counts() {
    assert(count_words("a b a").get("a").unwrap() == 2)
    assert(count_small([3u16, 5u16, 3u16][..])[checked 3] == 2)
    assert(count_own([3u64, 5u64, 3u64][..]).get(TrustedKey.new(3u64)).unwrap() == 2)
}
```

`update` looks a key up once; `get` and then `insert` does it twice. If you know about how many keys there will be, begin with `Map.with_capacity(n)`.

<!-- also: histogram, frequency, group-by, word-count, counter, tally -->

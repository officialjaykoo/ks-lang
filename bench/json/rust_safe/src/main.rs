use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use std::fmt;
use std::io::Write;

#[derive(Default)]
struct Stats {
    objects: u64,
    arrays: u64,
    strings: u64,
    numbers: u64,
    bools: u64,
    nulls: u64,
    str_bytes: u64,
}

struct CountSeed<'a>(&'a mut Stats);

impl<'de, 'a> DeserializeSeed<'de> for CountSeed<'a> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(CountVisitor(self.0))
    }
}

struct CountVisitor<'a>(&'a mut Stats);

impl<'de, 'a> Visitor<'de> for CountVisitor<'a> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any valid JSON value")
    }

    fn visit_bool<E>(self, _v: bool) -> Result<(), E> {
        self.0.bools += 1;
        Ok(())
    }

    fn visit_i64<E>(self, _v: i64) -> Result<(), E> {
        self.0.numbers += 1;
        Ok(())
    }

    fn visit_u64<E>(self, _v: u64) -> Result<(), E> {
        self.0.numbers += 1;
        Ok(())
    }

    fn visit_f64<E>(self, _v: f64) -> Result<(), E> {
        self.0.numbers += 1;
        Ok(())
    }

    fn visit_str<E>(self, v: &str) -> Result<(), E> {
        self.0.strings += 1;
        self.0.str_bytes += v.len() as u64;
        Ok(())
    }

    fn visit_string<E>(self, v: String) -> Result<(), E> {
        self.0.strings += 1;
        self.0.str_bytes += v.len() as u64;
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        self.0.nulls += 1;
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        self.0.arrays += 1;
        while seq.next_element_seed(CountSeed(&mut *self.0))?.is_some() {}
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        self.0.objects += 1;
        while let Some(k) = map.next_key::<&str>()? {
            self.0.strings += 1;
            self.0.str_bytes += k.len() as u64;
            map.next_value_seed(CountSeed(&mut *self.0))?;
        }
        Ok(())
    }
}

fn generate_json(records: usize) {
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::with_capacity(1 << 20, stdout.lock());
    out.write_all(b"{\"dataset\":\"pado-bench-v1\",\"records\":[").unwrap();
    for i in 0..records {
        if i > 0 {
            out.write_all(b",").unwrap();
        }
        let active = if i % 3 == 0 { "true" } else { "false" };
        let note = if i % 5 == 0 {
            "null"
        } else {
            "\"line1\\nline2\\t\\\"quoted\\\" caf\\u00e9\""
        };
        let score = (i % 1000) as f64 * 0.125 - 25.5;
        write!(
            out,
            "{{\"id\":{i},\"name\":\"user_{i}_αβγ\",\"active\":{active},\"score\":{score:.3},\"tags\":[\"alpha\",\"beta\",\"item_{}\"],\"meta\":{{\"rank\":{},\"note\":{note},\"flags\":[true,false,null]}},\"metrics\":[{:.2},{:.2},{:.2}]}}",
            i % 97,
            i % 17,
            (i % 50) as f64 * 1.1,
            (i % 30) as f64 * 2.3,
            (i % 10) as f64 * 0.7
        )
        .unwrap();
    }
    out.write_all(b"]}\n").unwrap();
    out.flush().unwrap();
}

fn main() {
    let arg1 = std::env::args()
        .nth(1)
        .expect("usage: json <path> | json --gen <records>");
    if arg1 == "--gen" {
        let records: usize = std::env::args()
            .nth(2)
            .and_then(|s| s.parse().ok())
            .unwrap_or(1000);
        generate_json(records);
        return;
    }

    let iters: usize = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);

    let raw = std::fs::read(&arg1).expect("read json file");
    let mut stats = Stats::default();
    for _ in 0..iters {
        let text = std::str::from_utf8(&raw).expect("invalid utf-8");
        let mut s = Stats::default();
        let mut de = serde_json::Deserializer::from_str(text);
        CountSeed(&mut s).deserialize(&mut de).expect("invalid json");
        de.end().expect("trailing tokens");
        stats = s;
    }

    println!(
        "objects={} arrays={} strings={} numbers={} bools={} nulls={} str_bytes={}",
        stats.objects,
        stats.arrays,
        stats.strings,
        stats.numbers,
        stats.bools,
        stats.nulls,
        stats.str_bytes
    );
}

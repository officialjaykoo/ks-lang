use serde::de::{Deserialize, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use std::fmt;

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

/// The whole document. `sonic_rs::from_slice` also checks that it is UTF-8 and that nothing follows.
struct Document(Stats);

impl<'de> Deserialize<'de> for Document {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut stats = Stats::default();
        CountSeed(&mut stats).deserialize(deserializer)?;
        Ok(Document(stats))
    }
}

fn main() {
    let arg1 = std::env::args().nth(1).expect("usage: json <path> [iterations]");
    let iters: usize = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);

    let raw = std::fs::read(&arg1).expect("read json file");
    let mut stats = Stats::default();
    for _ in 0..iters {
        stats = sonic_rs::from_slice::<Document>(&raw).expect("invalid json").0;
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

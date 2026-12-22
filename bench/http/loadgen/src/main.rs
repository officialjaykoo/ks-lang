//! Load generator for the HTTP benchmark: one blocking thread per connection. Each thread sends
//! `pipeline` copies of one request, waits for all replies, compares them byte for byte, and starts
//! again. A wrong, missing or extra byte stops the program with an error.
//! Usage: http-loadgen <port> </plaintext | /json> <connections> <pipeline> <warm-up ms> <measured ms>
//!
//! A latency is the time from sending a batch to having read all its replies, so with a pipeline it
//! is that of the whole batch. Batches count if they end inside the measured time.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::Barrier;
use std::time::{Duration, Instant};

/// Counts by nanoseconds: 64 buckets for each power of two, so a value is off by at most 1/64.
struct Histogram {
    counts: Vec<u64>,
    max: u64,
}

const SUB_BITS: u32 = 6;

impl Histogram {
    fn new() -> Self {
        Histogram { counts: vec![0; (65 - SUB_BITS as usize) << SUB_BITS], max: 0 }
    }

    fn add(&mut self, ns: u64) {
        let shift = (64 - ns.leading_zeros()).saturating_sub(SUB_BITS + 1);
        self.counts[((shift as usize) << SUB_BITS) + (ns >> shift) as usize] += 1;
        self.max = self.max.max(ns);
    }

    fn merge(&mut self, other: &Histogram) {
        for (a, b) in self.counts.iter_mut().zip(&other.counts) {
            *a += b;
        }
        self.max = self.max.max(other.max);
    }

    /// The upper end of the bucket that holds the value at `p` (0 to 1).
    fn percentile(&self, p: f64) -> u64 {
        let total: u64 = self.counts.iter().sum();
        let rank = ((total as f64 * p).ceil() as u64).max(1);
        let mut below = 0;
        for (i, count) in self.counts.iter().enumerate() {
            below += count;
            if below >= rank {
                let shift = (i >> SUB_BITS).saturating_sub(1);
                let low = (i - (shift << SUB_BITS)) as u64;
                return (((low + 1) << shift) - 1).min(self.max);
            }
        }
        self.max
    }
}

struct Outcome {
    latencies: Histogram,
    /// All batches, also those of the warm-up.
    batches: u64,
}

fn run_connection(port: u16, request: &[u8], expected: &[u8], start: &Barrier, warmup: Duration, measured: Duration) -> Outcome {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("cannot connect");
    stream.set_nodelay(true).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut got = vec![0; expected.len()];
    let mut outcome = Outcome { latencies: Histogram::new(), batches: 0 };

    start.wait();
    let begin = Instant::now();
    loop {
        let sent = Instant::now();
        stream.write_all(request).expect("cannot send");
        stream.read_exact(&mut got).expect("no full reply");
        let done = Instant::now();
        assert!(got == expected, "wrong reply: {:?}", String::from_utf8_lossy(&got));
        outcome.batches += 1;
        let at = done - begin;
        if at >= warmup + measured {
            break;
        }
        if at >= warmup {
            outcome.latencies.add((done - sent).as_nanos() as u64);
        }
    }
    stream.shutdown(Shutdown::Write).unwrap();
    assert_eq!(stream.read(&mut got).expect("the server did not close"), 0, "more bytes than expected");
    outcome
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [port, path, connections, pipeline, warmup, measured] = &args[..] else {
        panic!("usage: http-loadgen <port> <path> <connections> <pipeline> <warm-up ms> <measured ms>");
    };
    let port: u16 = port.parse().unwrap();
    let connections: usize = connections.parse().unwrap();
    let pipeline: usize = pipeline.parse().unwrap();
    let warmup = Duration::from_millis(warmup.parse().unwrap());
    let measured = Duration::from_millis(measured.parse().unwrap());
    let (content_type, body) = match path.as_str() {
        "/plaintext" => ("text/plain", "Hello, World!"),
        "/json" => ("application/json", r#"{"message":"Hello, World!"}"#),
        _ => panic!("no known reply for {path}"),
    };
    let request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").repeat(pipeline);
    let expected = format!("HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).repeat(pipeline);

    let start = Barrier::new(connections);
    let mut latencies = Histogram::new();
    let mut batches = 0;
    std::thread::scope(|s| {
        let threads: Vec<_> = (0..connections)
            .map(|_| s.spawn(|| run_connection(port, request.as_bytes(), expected.as_bytes(), &start, warmup, measured)))
            .collect();
        for t in threads {
            let outcome = t.join().unwrap();
            latencies.merge(&outcome.latencies);
            batches += outcome.batches;
        }
    });
    let counted: u64 = latencies.counts.iter().sum();
    println!(
        "{{\"req_s\":{:.1},\"p50_us\":{:.2},\"p99_us\":{:.2},\"max_us\":{:.2},\"all_requests\":{}}}",
        (counted * pipeline as u64) as f64 / measured.as_secs_f64(),
        latencies.percentile(0.50) as f64 / 1e3,
        latencies.percentile(0.99) as f64 / 1e3,
        latencies.max as f64 / 1e3,
        batches * pipeline as u64,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_are_close() {
        let mut h = Histogram::new();
        for ns in 1..=100_000 {
            h.add(ns);
        }
        for (p, want) in [(0.0005, 50.0), (0.5, 50_000.0), (0.99, 99_000.0), (1.0, 100_000.0)] {
            let got = h.percentile(p) as f64;
            assert!(got >= want && got <= want * (1.0 + 1.0 / 64.0), "{p}: {got}, not {want}");
        }
        h.add(u64::MAX);
        assert_eq!(h.percentile(1.0), u64::MAX);
    }
}

//! The Rust side of the parser benchmark; see `bench/http/pado/parse.pa`.
//! Usage: http-parse-rust-safe <file of requests> <rounds> [raw]
//! `raw` calls `httparse` alone. The Pado side also reads `Content-Length`, `Connection`,
//! `Transfer-Encoding` and `Host`, so its counterpart is the default: `httparse` and the server's
//! header loop.

#[path = "../parse.rs"]
mod parse;

use std::mem::MaybeUninit;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let input = std::fs::read(&args[1]).unwrap();
    let rounds: usize = args[2].parse().unwrap();
    let raw = args.get(3).is_some_and(|a| a == "raw");
    let mut sum = 0usize;
    for _ in 0..rounds {
        let mut at = 0;
        while at < input.len() {
            if raw {
                let mut headers = [const { MaybeUninit::uninit() }; parse::MAX_HEADERS];
                let mut req = httparse::Request::new(&mut []);
                let Ok(httparse::Status::Complete(len)) = req.parse_with_uninit_headers(&input[at..], &mut headers) else {
                    panic!("bad request at {at}");
                };
                sum += len + req.method.unwrap().len() + req.path.unwrap().len();
                at += len;
            } else {
                let Ok(Some(req)) = parse::parse(&input[at..], 0) else { panic!("bad request at {at}") };
                let flags = usize::from(req.minor_version) + usize::from(req.keep_alive) + usize::from(req.has_one_host);
                sum += req.total_len + req.method.len() + req.target.len() + flags;
                at += req.total_len;
            }
        }
    }
    println!("{sum}");
}

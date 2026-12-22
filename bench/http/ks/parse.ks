// The parser benchmark: parses a file of requests, one after the other, many times. `run-parse.ps1`
// builds it next to a copy of `examples/http/http.ks`.
// Usage: http-parse <file of requests> <rounds>

use http

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    assert(args.len() == 3usize)
    let file = io.read_file(args[1usize].as_str()).unwrap()
    let input = file.as_bytes()
    let rounds = args[2usize].try_parse_usize().unwrap()
    var headers = List[http.Header].with_capacity(64usize)
    var sum = 0usize
    for _ in 0usize..rounds {
        var at = 0usize
        while at < input.len() {
            match http.parse_request(input[at..], 0usize, &headers) {
                Ok(http.Parsed.Head(req)) => {
                    let alive = if req.keep_alive { 1usize } else { 0usize }
                    let host = if http.has_one_host(headers, req.minor_version) { 1usize } else { 0usize }
                    sum += req.total_len() + req.method.byte_len() + req.target.byte_len() + req.minor_version.to_usize() + alive + host
                    at += req.total_len()
                },
                _ => { assert(false) },
            }
        }
    }
    io.println(f"{sum}".to_string().as_str())
}

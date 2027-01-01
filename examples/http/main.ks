// Usage: http [port] [workers]. Port 0 lets the system choose. Without `workers` each connection is a
// task on an `EventedIo`; with it, that many threads serve one connection each.

use std.io.EventedIo
use std.net.SocketAddr
use std.thread.thread_spawn
use http
use server

fn routes() -> server.Router {
    var router = server.Router.new()
    router.add("GET", "/plaintext", Box.new(fn(req: http.Request, out: SliceMut[u8]) -> server.Reply {
        server.text(200u16, "Hello, World!", out)
    }))
    router.add("GET", "/json", Box.new(fn(req: http.Request, out: SliceMut[u8]) -> server.Reply {
        var len = server.put(out, 0usize, "{\"message\":\"")
        len = server.put(out, len, "Hello, World!")
        len = server.put(out, len, "\"}")
        server.Reply(status: 200u16, content_type: "application/json", len: len)
    }))
    router
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let port = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(8080usize) } else { 8080usize }
    let workers = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(0usize) } else { 0usize }
    assert(port <= 65535usize)

    let listener = match io.tcp_listen(SocketAddr.v4(127u8, 0u8, 0u8, 1u8, port.wrapping_to_u16()), 128u32) {
        Ok(listener) => listener,
        Err(_) => {
            io.eprintln("cannot listen on this port")
            return
        },
    }
    let addr = io.tcp_local_addr(listener).unwrap()
    let line = f"listening on {addr}".to_string()
    io.println(line.as_str())
    io.flush()
    let tasks = EventedIo.new()
    if workers > 0usize {
        // It blocks its thread, which `main` may not: that one is for tasks.
        thread_spawn(fn [move io, move listener, move workers]() {
            server.serve(io, listener, routes(), workers)
        }).join_on(tasks)
    } else {
        server.serve_tasks(tasks, listener, routes())
    }
}

use json

fn main() {
    let io = BlockingIo.new()
    let argv = io.args()
    if argv.len() < 2usize {
        io.println("usage: ks_json <file.json>")
        return
    }
    let path = argv[1usize].as_str()
    let content = match io.read_file(path) {
        Ok(s) => s,
        Err(_) => {
            io.println("error: failed to read file")
            return
        }
    }
    match json.parse_json_str(content.as_str()) {
        Ok(doc) => {
            let nodes = doc.node_count().wrapping_to_i64()
            let root_len = doc.len(doc.root()).wrapping_to_i64()
            let msg = f"ok: nodes={nodes} root_len={root_len}".to_string()
            io.println(msg.as_str())
        }
        Err(e) => {
            let p = e.pos.wrapping_to_i64()
            let c = e.code
            let msg = f"parse error: code={c} pos={p}".to_string()
            io.println(msg.as_str())
        }
    }
}

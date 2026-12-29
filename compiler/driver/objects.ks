// Makes the object files of a program, on several threads if it has several modules, and keeps those of a large program for the next build.
//
// An object is kept under the hash of all that it depends on: the text of its module, this compiler and its LLVM, and the limits that LLVM has. So
// nothing here has to know what an edit changes. The folder is `KSC_CACHE`, or one of the user; `KSC_CACHE=0` keeps nothing. A kept file is written
// under another name and then renamed, and ends with a hash of what is in it: a build that is killed or runs at the same time does no harm.
// Whatever goes wrong with the folder, the object is made again.

use base.sha256
use code.llvm
use code.llvm.Machine
use code.whole.Whole
use driver.module
use driver.system_windows
use std.sync.AtomicUsize
use std.sync.Ordering

// The most bytes in the folder after a build. `KSC_CACHE_LIMIT` sets another limit.
comptime let LIMIT: u64 = 256 * 1024 * 1024
// The length of a hash as a text.
comptime let HASH: usize = 64

// The passes for a whole program, and for one of several modules, as in Rust: what is to win between functions is in one module.
comptime let PASSES_OF_WHOLE: Str = "default<O3>,ks-base-cases,lto<O3>"
comptime let PASSES_OF_PART: Str = "default<O3>,ks-base-cases"

pub type Wanted {
    // The objects are files next to it.
    pub exe: String,
    // Where to write the text before and after LLVM, or nothing. With several modules the number of each stands behind the name.
    pub raw: String,
    pub ir: String,
}

type Worker {
    error: String,
    open: List[String],
    kept: usize,
    // The bytes that the folder got.
    added: usize,
}

pub type Objects {
    pub paths: List[String],
    // How many were there from another build.
    pub kept: usize,
    // What has no code yet.
    pub open: List[String],
}

fn folder() -> Option[String] {
    let made = match system_windows.variable("KSC_CACHE") {
        Some(name) => {
            if name.as_str() == "0" { return None }
            name
        }
        None => String.new(),
    }
    if !made.is_empty() {
        system_windows.make_folder(made.as_str())
        return Some(made)
    }
    let user = system_windows.variable("LOCALAPPDATA")?
    if user.is_empty() { return None }
    let first = f"{user}\\ksc".to_string()
    system_windows.make_folder(first.as_str())
    let all = f"{first}\\parts".to_string()
    system_windows.make_folder(all.as_str())
    Some(all)
}

fn checksum(key: Str, object: Slice[u8]) -> String {
    sha256.hex(f"{key}{sha256.hex(object)}".to_string().as_bytes())
}

// Writes the kept object to `to`, if there is one.
fn take(io: BlockingIo, path: Str, key: Str, to: Str) -> bool {
    let all = match io.read_file_bytes(path) {
        Ok(bytes) => bytes,
        Err(_) => return false,
    }
    if all.len() < HASH { return false }
    let end = all.len() - HASH
    let object = all.as_slice()[..end]
    let sum = checksum(key, object)
    if sum.as_bytes() != all.as_slice()[end..] { return false }
    system_windows.touch(path)
    io.write_file_bytes(to, object).is_ok()
}

// How many bytes the folder has more.
fn keep(io: BlockingIo, path: Str, key: Str, from: Str) -> usize {
    var all = match io.read_file_bytes(from) {
        Ok(bytes) => bytes,
        Err(_) => return 0,
    }
    let sum = checksum(key, all.as_slice())
    all.push_slice(sum.as_bytes())
    let own = f"{path}.{system_windows.process()}.new".to_string()
    if io.write_file_bytes(own.as_str(), all.as_slice()).is_err() || !system_windows.rename(own.as_str(), path) {
        system_windows.remove(own.as_str())
        return 0
    }
    all.len()
}

// Removes the oldest files if there are too many bytes, also those of builds that were killed.
fn trim(folder: Str) {
    let limit = match system_windows.variable("KSC_CACHE_LIMIT") {
        Some(text) => text.try_parse_usize().unwrap_or(LIMIT.wrapping_to_usize()).to_u64(),
        None => LIMIT,
    }
    var files = system_windows.files_in(folder)
    var total = 0u64
    for file in files { total = total.wrapping_add(file.size) }
    if total <= limit { return }
    files.sort_by_key(fn(file) => file.written)
    for file in files {
        // Some more, so that not every build has to do this.
        if total <= limit / 4 * 3 { break }
        system_windows.remove(f"{folder}\\{file.name}".to_string().as_str())
        total = total.wrapping_sub(file.size)
    }
}

// What stands for this compiler.
fn compiler_id(io: BlockingIo) -> Option[String] {
    let path = system_windows.own_path()
    match io.read_file_bytes(path.as_str()) {
        Ok(bytes) => Some(sha256.hex(bytes.as_slice())),
        Err(_) => None,
    }
}

fn numbered(name: Str, number: u32, is_split: bool) -> String {
    if is_split { f"{name}.{number}".to_string() } else { name.to_string() }
}

pub fn object_path(exe: Str, number: u32) -> String {
    f"{exe}.{number}.o".to_string()
}

fn make_one(io: BlockingIo, w: Whole, wanted: Wanted, number: u32, store: Str, id: Str, machine: Machine, inout worker: Worker) {
    let is_split = w.modules.modules.len() > 1
    let text = module.module_text(w, number, &worker.open)
    if !wanted.raw.is_empty() { let _ = io.write_file(numbered(wanted.raw.as_str(), number, is_split).as_str(), text.as_str()) }
    if !worker.open.is_empty() { return }
    let object = object_path(wanted.exe.as_str(), number)
    let shows = !wanted.ir.is_empty()
    let keeps = !store.is_empty() && !shows
    let key = if keeps { sha256.hex(f"{id} {sha256.hex(text.as_bytes())}".to_string().as_bytes()) } else { String.new() }
    let path = f"{store}\\{key}".to_string()
    if keeps && take(io, path.as_str(), key.as_str(), object.as_str()) {
        worker.kept += 1
        return
    }
    match machine.make_object(text.as_str(), if is_split { PASSES_OF_PART } else { PASSES_OF_WHOLE }, object.as_str(), true, shows) {
        Ok(ir) => {
            if shows { let _ = io.write_file(numbered(wanted.ir.as_str(), number, is_split).as_str(), ir.as_str()) }
            if keeps { worker.added += keep(io, path.as_str(), key.as_str(), object.as_str()) }
        }
        Err(why) => { worker.error = f"LLVM: {why}".to_string() }
    }
}

fn work(io: BlockingIo, w: Whole, wanted: Wanted, order: List[u32], next: AtomicUsize, store: Str, id: Str, inout worker: Worker) {
    let machine = match Machine.of(w.options.cpu.as_str(), w.options.features.as_str()) {
        Ok(made) => made,
        Err(why) => {
            worker.error = why
            return
        }
    }
    while worker.error.is_empty() && worker.open.is_empty() {
        let at = next.fetch_add(1, Ordering.Relaxed)
        if at >= order.len() { break }
        make_one(io, w, wanted, order[at], store, id, machine, &worker)
    }
}

pub fn make(io: BlockingIo, w: Whole, wanted: Wanted) -> Result[Objects, String] {
    let count = w.modules.modules.len()
    llvm.start(count > 1)
    // The largest first, so that no thread has one left at the end.
    var order = List[u32].new()
    for number in 0..count { order.push(number.wrapping_to_u32()) }
    order.sort_by_key(fn(number) => (!w.modules.modules[checked number.to_usize()].size, number))
    var (store, id) = (String.new(), String.new())
    if count > 1 {
        match folder() {
            Some(found) => match compiler_id(io) {
                Some(own) => {
                    store = found
                    id = f"{own} {llvm.version()}".to_string()
                }
                None => {}
            },
            None => {}
        }
    }
    var workers = List[Worker].new()
    let threads = if count < par_num_threads() { count } else { par_num_threads() }
    for _ in 0..threads { workers.push(Worker(error: String.new(), open: List.new(), kept: 0, added: 0)) }
    let next = AtomicUsize.new(0)
    if threads == 1 { work(io, w, wanted, order, next, store.as_str(), id.as_str(), &workers[checked 0]) } else {
        par for(grain: 1) chunk in workers.chunks_mut(1) { work(io, w, wanted, order, next, store.as_str(), id.as_str(), &chunk[checked 0]) }
    }
    var made = Objects(paths: List.new(), kept: 0, open: List.new())
    var added = 0usize
    for number in 0..count { made.paths.push(object_path(wanted.exe.as_str(), number.wrapping_to_u32())) }
    for worker in workers {
        if !worker.error.is_empty() {
            remove(made)
            return Err(worker.error.copy())
        }
        made.kept += worker.kept
        added += worker.added
        for of in worker.open { made.open.push(of.copy()) }
    }
    if added > 0 { trim(store.as_str()) }
    Ok(made)
}

pub fn remove(of: Objects) {
    for path in of.paths { system_windows.remove(path.as_str()) }
}

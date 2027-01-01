// Makes the object files of a program, on several threads if it has several modules, and keeps those of a large program for the next build.
//
// An object is kept under the hash of all that it depends on: the text of its module, this compiler and its LLVM, and the limits that LLVM has. So
// nothing here has to know what an edit changes. The folder is `KSC_CACHE`, or one of the user; `KSC_CACHE=0` keeps nothing. A kept file is written
// under another name and then renamed, and ends with a hash of what is in it: a build that is killed or runs at the same time does no harm.
// Whatever goes wrong with the folder, the object is made again.

use base.sha256
use code.llvm
use code.llvm.Job
use code.llvm.Machine
use code.remarks.Remarks
use code.target.SystemKind
use code.whole.Whole
use driver.module
use driver.profile.Profile
use driver.system.System
use driver.time_report.Work
use driver.time_report.sum
use std.sync.AtomicUsize
use std.sync.Ordering
use std.time.Duration

// The most bytes in the folder after a build. `KSC_CACHE_LIMIT` sets another limit.
comptime let LIMIT: u64 = 256 * 1024 * 1024
// The length of a hash as a text.
comptime let HASH: usize = 64

// The passes for a whole program, and for one of several modules, as in Rust: what is to win between functions is in one module.
// `ks-wide-masks` is last: LLVM moves masks from block to block until then.
comptime let PASSES_OF_WHOLE: Str = "default<O3>,ks-base-cases,lto<O3>,ks-wide-masks"
comptime let PASSES_OF_PART: Str = "default<O3>,ks-base-cases,ks-wide-masks"
comptime let PASSES_OF_COUNTING: Str = "default<O3>"
comptime let PASSES_OF_ASAN: Str = "asan,default<O2>"

pub type Wanted {
    // The objects are files next to it.
    pub exe: String,
    // Where to write the text before and after LLVM, or nothing. With several modules the one before has the number of each behind its name.
    pub raw: String,
    pub ir: String,
    pub profile: Profile,
    pub reports_time: bool,
    // For `--why-slow`: see `Job.looks_at`.
    pub looks_at: List[String],
    // Small C `.ll` files merged into module 0 before passes.
    pub extra_ir: List[String],
}

type Worker {
    error: String,
    open: List[String],
    kept: usize,
    // The bytes that the folder got.
    added: usize,
    stale: usize,
    work: Work,
    // What LLVM made of the modules, if it is shown.
    texts: List[(u32, String)],
    remarks: Option[Remarks],
}

pub type Objects {
    pub paths: List[String],
    // How many were there from another build.
    pub kept: usize,
    // How many functions are not the same as in the profile.
    pub stale: usize,
    pub threads: usize,
    pub work: Work,
    pub remarks: Option[Remarks],
    // What has no code yet.
    pub open: List[String],
}

fn folder[S: System + Sync](os: S) -> Option[String] {
    let made = match os.variable("KSC_CACHE") {
        Some(name) => {
            if name.as_str() == "0" { return None }
            name
        }
        None => String.new(),
    }
    if !made.is_empty() {
        os.make_folder(made.as_str())
        return Some(made)
    }
    let first = os.inside(os.cache_folder()?.as_str(), "ksc")
    os.make_folder(first.as_str())
    let all = os.inside(first.as_str(), "parts")
    os.make_folder(all.as_str())
    Some(all)
}

fn checksum(key: Str, object: Slice[u8]) -> String {
    sha256.hex(f"{key}{sha256.hex(object)}".to_string().as_bytes())
}

// Writes the kept object to `to`, if there is one.
fn take[S: System + Sync](os: S, io: BlockingIo, path: Str, key: Str, to: Str) -> bool {
    let all = match io.read_file_bytes(path) {
        Ok(bytes) => bytes,
        Err(_) => return false,
    }
    if all.len() < HASH { return false }
    let end = all.len() - HASH
    let object = all.as_slice()[..end]
    let sum = checksum(key, object)
    if sum.as_bytes() != all.as_slice()[end..] { return false }
    os.touch(path)
    io.write_file_bytes(to, object).is_ok()
}

// How many bytes the folder has more.
fn keep[S: System + Sync](os: S, io: BlockingIo, path: Str, key: Str, from: Str) -> usize {
    var all = match io.read_file_bytes(from) {
        Ok(bytes) => bytes,
        Err(_) => return 0,
    }
    let sum = checksum(key, all.as_slice())
    all.push_slice(sum.as_bytes())
    let own = f"{path}.{os.process()}.new".to_string()
    if io.write_file_bytes(own.as_str(), all.as_slice()).is_err() || !os.rename(own.as_str(), path) {
        os.remove(own.as_str())
        return 0
    }
    all.len()
}

// Removes the oldest files if there are too many bytes, also those of builds that were killed.
fn trim[S: System + Sync](os: S, folder: Str) {
    let limit = match os.variable("KSC_CACHE_LIMIT") {
        Some(text) => text.try_parse_usize().unwrap_or(LIMIT.wrapping_to_usize()).to_u64(),
        None => LIMIT,
    }
    var files = os.files_in(folder)
    var total = 0u64
    for file in files { total = total.wrapping_add(file.size) }
    if total <= limit { return }
    files.sort_by_key(fn(file) => file.written)
    for file in files {
        // Some more, so that not every build has to do this.
        if total <= limit / 4 * 3 { break }
        os.remove(os.inside(folder, file.name.as_str()).as_str())
        total = total.wrapping_sub(file.size)
    }
}

// What stands for this compiler.
fn compiler_id[S: System + Sync](os: S, io: BlockingIo) -> Option[String] {
    let path = os.own_path()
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

fn make_one[S: System + Sync](os: S, io: BlockingIo, w: Whole, wanted: Wanted, number: u32, store: Str, id: Str, machine: Machine, inout worker: Worker) {
    let is_split = w.modules.modules.len() > 1
    let start = io.now()
    var shown: Map[String, String] = Map.new()
    let text = module.module_text(w, number, wanted.reports_time, &worker.open, &shown)
    let written = io.now()
    if wanted.reports_time { worker.work.count(text.as_str(), shown) }
    if !wanted.raw.is_empty() { let _ = io.write_file(numbered(wanted.raw.as_str(), number, is_split).as_str(), text.as_str()) }
    if !worker.open.is_empty() { return }
    let object = object_path(wanted.exe.as_str(), number)
    let shows = !wanted.ir.is_empty()
    let keeps = !store.is_empty() && !shows
    let module_extra = if number == 0 { wanted.extra_ir.clone() } else { List[String].new() }
    var extra_key = String.new()
    for p in module_extra { extra_key.write_format(f" {p}") }
    let key = if keeps { sha256.hex(f"{id} {wanted.profile.id} {sha256.hex(text.as_bytes())}{extra_key}".to_string().as_bytes()) } else { String.new() }
    let path = os.inside(store, key.as_str())
    if keeps && take(os, io, path.as_str(), key.as_str(), object.as_str()) {
        worker.kept += 1
        return
    }
    // The passes for a whole program are of no use for counting.
    let passes = if w.options.check_memory && w.options.system != SystemKind.Windows { PASSES_OF_ASAN } else if wanted.profile.trains { PASSES_OF_COUNTING } else if is_split { PASSES_OF_PART } else { PASSES_OF_WHOLE }
    let before = io.now()
    match machine.make_object(io, text.as_str(), Job(passes: passes, profile: wanted.profile.path.clone(), trains: wanted.profile.trains, shows: shows, looks_at: wanted.looks_at.clone(), extra_ir: module_extra), object.as_str()) {
        Ok(found) => {
            var made = found
            worker.stale += made.stale
            swap(&worker.remarks, &made.remarks)
            let all = io.now().since(before)
            let rest = Duration.from_nanos(all.as_nanos().wrapping_sub(sum(made.reading, made.passes).as_nanos()))
            worker.work.add(Work(text: sum(written.since(start), made.reading), passes: made.passes, object: rest, functions: List.new()))
            if shows { worker.texts.push((number, made.text.clone())) }
            if keeps { worker.added += keep(os, io, path.as_str(), key.as_str(), object.as_str()) }
        }
        Err(why) => { worker.error = f"LLVM: {why}".to_string() }
    }
}

fn work[S: System + Sync](os: S, io: BlockingIo, w: Whole, wanted: Wanted, order: List[u32], next: AtomicUsize, store: Str, id: Str, inout worker: Worker) {
    let machine = match Machine.of(w.options.system.platform().triple, w.options.cpu.as_str(), w.options.features.as_str()) {
        Ok(made) => made,
        Err(why) => {
            worker.error = why
            return
        }
    }
    while worker.error.is_empty() && worker.open.is_empty() {
        let at = next.fetch_add(1, Ordering.Relaxed)
        if at >= order.len() { break }
        make_one(os, io, w, wanted, order[at], store, id, machine, &worker)
    }
}

pub fn make[S: System + Sync](os: S, io: BlockingIo, w: Whole, wanted: Wanted) -> Result[Objects, String] {
    let count = w.modules.modules.len()
    llvm.start(count > 1, !wanted.looks_at.is_empty())
    // The largest first, so that no thread has one left at the end.
    var order = List[u32].with_capacity(count)
    for number in 0..count { order.push(number.wrapping_to_u32()) }
    order.sort_by_key(fn(number) => (!w.modules.modules[checked number.to_usize()].size, number))
    var (store, id) = (String.new(), String.new())
    if count > 1 {
        match folder(os) {
            Some(found) => match compiler_id(os, io) {
                Some(own) => {
                    store = found
                    id = if w.options.check_proofs { f"{own} {llvm.version()} check_proofs".to_string() } else { f"{own} {llvm.version()}".to_string() }
                }
                None => {}
            },
            None => {}
        }
    }
    let threads = count.min(par_num_threads())
    var workers = List[Worker].with_capacity(threads)
    for _ in 0..threads { workers.push(Worker(error: String.new(), open: List.new(), kept: 0, added: 0, stale: 0, work: Work.new(), texts: List.new(), remarks: None)) }
    let next = AtomicUsize.new(0)
    if threads == 1 { work(os, io, w, wanted, order, next, store.as_str(), id.as_str(), &workers[checked 0]) } else {
        par for (grain: 1) chunk in workers.chunks_mut(1) { work(os, io, w, wanted, order, next, store.as_str(), id.as_str(), &chunk[checked 0]) }
    }
    var made = Objects(paths: List.new(), kept: 0, stale: 0, threads: threads, work: Work.new(), remarks: None, open: List.new())
    var added = 0usize
    var texts = List[(u32, String)].new()
    for number in 0..count { made.paths.push(object_path(wanted.exe.as_str(), number.wrapping_to_u32())) }
    for number in 0..workers.len() { if workers[number].remarks.is_some() { swap(&made.remarks, &workers[number].remarks) } }
    for worker in workers {
        if !worker.error.is_empty() {
            remove(os, made)
            return Err(worker.error.clone())
        }
        made.kept += worker.kept
        added += worker.added
        made.stale += worker.stale
        made.work.add(worker.work)
        for of in worker.texts { texts.push((of.0, of.1.clone())) }
        for of in worker.open { made.open.push(of.clone()) }
    }
    if !wanted.ir.is_empty() {
        texts.sort_by_key(fn(of) => of.0)
        var all = String.new()
        for of in texts { all.push_str(of.1.as_str()) }
        if count > 1 { all = module.with_shared_names(w, all) }
        if io.write_file(wanted.ir.as_str(), all.as_str()).is_err() {
            remove(os, made)
            return Err(f"cannot write `{wanted.ir}`".to_string())
        }
    }
    if added > 0 { trim(os, store.as_str()) }
    Ok(made)
}

pub fn remove[S: System + Sync](os: S, of: Objects) {
    for path in of.paths { os.remove(path.as_str()) }
}

// How every system but Windows runs other programs: with `posix_spawn`, which does not copy the tables of this program's memory as `fork` does.

extern "C" fn posix_spawn(process: *i32, program: *u8, actions: *u8, attributes: *u8, args: **u8, env: **u8) -> i32
extern "C" fn posix_spawn_file_actions_init(actions: *u8) -> i32
extern "C" fn posix_spawn_file_actions_destroy(actions: *u8) -> i32
extern "C" fn posix_spawn_file_actions_adddup2(actions: *u8, from: i32, to: i32) -> i32
extern "C" fn posix_spawn_file_actions_addopen(actions: *u8, to: i32, path: *u8, flags: i32, mode: u32) -> i32
extern "C" fn posix_spawn_file_actions_addchdir_np(actions: *u8, path: *u8) -> i32
extern "C" fn waitpid(process: i32, status: *i32, how: i32) -> i32

/// Closes what is in it.
type __Handle {
    raw: i32,
}

impl Drop for __Handle {
    fn drop(inout self) { __handle_end(&self) }
}

fn __handle_end(inout of: __Handle) {
    if of.raw >= 0i32 { __file_close(of.raw.wrapping_to_usize()) }
    of.raw = -1i32
}

/// For the functions that return what went wrong.
fn __command_check(code: i32) -> Result[(), IoError] {
    if code != 0i32 { __io_set_errno(code) }
    __file_check(code)
}

/// The path of a program. A name alone is looked for in the folders of `PATH` only, and not in the current one. A path does not depend on the
/// folder that the program starts in.
fn __command_find(program: Str) -> Result[CString, IoError] {
    if program.is_empty() { return Err(IoError.NotFound) }
    if program.contains("/") {
        if Path.is_absolute(program) { return __path_c(program) }
        return __path_c(Path.joined(__command_here()?.as_str(), program).as_str())
    }
    let name = __path_c(program)?
    var failed = IoError.NotFound
    for folder in __env_var("PATH").unwrap_or("/usr/bin:/bin".to_string()).split(":") {
        if !Path.is_absolute(folder) { continue }
        let path = Path.joined(folder, program)
        let at = __path_c(path.as_str())?
        // `X_OK`.
        if unsafe { access(at.as_ptr(), 1i32) } == 0i32 {
            match __stat(path.as_str()) {
                Ok(stat) => if !stat.is_dir { return Ok(at) },
                Err(_) => {}
            }
        } else if __io_errno() == 13i32 {
            failed = IoError.PermissionDenied
        }
    }
    Err(failed)
}

extern "C" fn getcwd(to: *u8, room: usize) -> *u8

fn __command_here() -> Result[String, IoError] {
    var made = List[u8].with_capacity(4096usize)
    if unsafe { getcwd(made.ptr, made.cap) }.is_null() { return Err(__file_error()) }
    made.len = __c_bytes(made.ptr).len()
    Ok(String(buf: move made))
}

/// Texts with a 0 behind each, and where they are.
type __Texts {
    all: List[u8],
    starts: List[usize],
}

fn __texts_add(inout to: __Texts, text: Slice[u8]) {
    to.starts.push(to.all.len)
    to.all.extend_from_slice(text)
    to.all.push(0u8)
}

fn __texts_add_var(inout to: __Texts, name: Slice[u8], val: Slice[u8]) {
    to.starts.push(to.all.len)
    to.all.extend_from_slice(name)
    to.all.push(61u8)
    to.all.extend_from_slice(val)
    to.all.push(0u8)
}

/// The list that C takes, with a null at its end. No text may be added after this.
fn __texts_list(of: __Texts) -> List[*u8] {
    var made = List[*u8].with_capacity(of.starts.len + 1usize)
    for start in of.starts.iter() { made.push(__ptr_offset[u8](of.all.ptr, start)) }
    made.push(Ptr[u8].null())
    made
}

/// All variables. C has a list of them that changes with `setenv`, but no function that returns it. So the names are those that this program has
/// got, and each value is asked for: only a new variable that code in C has set is not there.
fn __command_env(command: Command) -> Result[__Texts, IoError] {
    var made = __Texts(all: List[u8].new(), starts: List[usize].new())
    let first = __env_start()?
    var at = 0usize
    while at < first.len {
        let end = __bytes_find(first.ptr, at, first.len, 0u8)
        let eq = __bytes_find(first.ptr, at, end, 61u8)
        let name = first[at..eq]
        at = end + 1usize
        if eq == end || command.vars.iter().any(fn(v) => v.0.as_bytes() == name) { continue }
        var key = List[u8].with_capacity(name.len() + 1usize)
        key.extend_from_slice(name)
        key.push(0u8)
        let val = unsafe { getenv(key.ptr) }
        if !val.is_null() { __texts_add_var(&made, name, __c_bytes(val)) }
    }
    for (i, v) in command.vars.iter().enumerate() {
        // The last one with this name counts.
        if command.vars.iter().skip(i + 1usize).any(fn(w) => w.0 == v.0) { continue }
        match v.1 {
            None => {}
            Some(val) => {
                if v.0.is_empty() || v.0.contains("=") || v.0.contains("\0") || val.contains("\0") { return Err(IoError.Failed) }
                __texts_add_var(&made, v.0.as_bytes(), val.as_bytes())
            }
        }
    }
    Ok(made)
}

/// Starts it and returns its number. `out` and `err` are where it writes, and its input is empty then. With -1 it has all three of this program.
fn __command_start(command: Command, out: i32, err: i32) -> Result[i32, IoError] {
    let program = __command_find(command.program.as_str())?
    var words = __Texts(all: List[u8].new(), starts: List[usize].new())
    __texts_add(&words, command.program.as_bytes())
    for arg in command.args.iter() {
        if arg.contains("\0") { return Err(IoError.Failed) }
        __texts_add(&words, arg.as_bytes())
    }
    let vars = __command_env(command)?
    let (args, env) = (__texts_list(words), __texts_list(vars))
    let dir = match command.dir {
        Some(dir) => Some(__path_c(dir.as_str())?),
        None => None,
    }
    let nothing = CString.from_str("/dev/null")
    // More room than any system needs for it.
    var room: Array[u64, 32] = Array.filled(0u64)
    let actions = ptr_of(&room).cast[u8]()
    __command_check(unsafe { posix_spawn_file_actions_init(actions) })?
    var status = 0i32
    if out >= 0i32 {
        status = unsafe { posix_spawn_file_actions_addopen(actions, 0i32, nothing.as_ptr(), 0i32, 0u32) }
        if status == 0i32 { status = unsafe { posix_spawn_file_actions_adddup2(actions, out, 1i32) } }
        if status == 0i32 { status = unsafe { posix_spawn_file_actions_adddup2(actions, err, 2i32) } }
    }
    match dir {
        Some(path) => if status == 0i32 { status = unsafe { posix_spawn_file_actions_addchdir_np(actions, path.as_ptr()) } },
        None => {}
    }
    var process = 0i32
    if status == 0i32 { status = unsafe { posix_spawn(ptr_of(&process), program.as_ptr(), actions, Ptr[u8].null(), args.ptr, env.ptr) } }
    let _ = unsafe { posix_spawn_file_actions_destroy(actions) }
    __command_check(status)?
    Ok(process)
}

/// Waits for its end. A program that a signal has ended has no exit code: it gets 128 and the number of the signal, as in a shell.
fn __command_code(process: i32) -> Result[i32, IoError] {
    var status = 0i32
    while unsafe { waitpid(process, ptr_of(&status), 0i32) } < 0i32 { if __io_errno() != 4i32 { return Err(__file_error()) } }
    let signal = status & 127i32
    Ok(if signal != 0i32 { 128i32 + signal } else { (status >> 8i32) & 255i32 })
}

fn __command_run(command: Command) -> Result[i32, IoError] {
    // What this program has printed comes before what the other one prints.
    let _ = unsafe { fflush(Ptr[u8].null()) }
    __command_code(__command_start(command, -1i32, -1i32)?)
}

/// A pipe whose ends are none of the three that every program has: those are changed one after the other.
fn __command_pipe() -> Result[(__Handle, __Handle), IoError] {
    let (reader, writer) = __file_pipe()?
    var (ours, theirs) = (__Handle(raw: reader), __Handle(raw: writer))
    if ours.raw < 3i32 { ours = __command_above(ours)? }
    if theirs.raw < 3i32 { theirs = __command_above(theirs)? }
    Ok((ours, theirs))
}

fn __command_above(of: __Handle) -> Result[__Handle, IoError] {
    let made = __file_again(of.raw, 3i32)
    if made < 0i32 { Err(__file_error()) } else { Ok(__Handle(raw: made)) }
}

/// All that comes out of a pipe until its last writer is gone.
fn __command_read(pipe: i32) -> List[u8] {
    var all = List[u8].new()
    loop {
        if all.cap - all.len < 4096usize { all.reserve(if all.cap < 65536usize { 65536usize } else { all.cap }) }
        let n = __io_read_fd(pipe, __ptr_offset[u8](all.ptr, all.len), all.cap - all.len)
        if n > 0 { all.len += n.wrapping_to_usize() } else if n == 0 || __io_errno() != 4i32 { return all }
    }
}

fn __command_output(command: Command) -> Result[Output, IoError] {
    var (out, out_end) = __command_pipe()?
    var (err, err_end) = __command_pipe()?
    let process = __command_start(command, out_end.raw, err_end.raw)?
    // Only the other program holds these now, so they end with it.
    __handle_end(&out_end)
    __handle_end(&err_end)
    // Both at once: a program that writes to one that nobody reads waits forever.
    let from = err.raw
    let errors = thread_spawn(fn [move from]() -> List[u8] => __command_read(from))
    let text = __command_read(out.raw)
    let other = errors.join()
    Ok(Output(code: __command_code(process)?, out: Bytes(data: move text), err: Bytes(data: move other)))
}

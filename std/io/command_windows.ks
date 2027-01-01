// How Windows runs other programs. It hands over one line, which the C library of the other program takes apart again.

extern "C" fn SearchPathW(folders: *u16, name: *u16, ending: *u16, room: u32, to: *u16, part: *u8) -> u32
extern "C" fn GetStdHandle(which: u32) -> usize
extern "C" fn DuplicateHandle(owner: usize, handle: usize, to: usize, made: *usize, access: u32, inherit: i32, options: u32) -> i32
extern "C" fn CreatePipe(reader: *usize, writer: *usize, security: *u8, size: u32) -> i32
extern "C" fn InitializeProcThreadAttributeList(list: *u8, count: u32, flags: u32, size: *usize) -> i32
extern "C" fn UpdateProcThreadAttribute(list: *u8, flags: u32, what: usize, val: *usize, size: usize, old: *u8, got: *usize) -> i32
extern "C" fn DeleteProcThreadAttributeList(list: *u8)
extern "C" fn CreateProcessW(program: *u16, line: *u16, process: *u8, thread: *u8, inherit: i32, flags: u32, env: *u16, dir: *u16, start: *u8, made: *usize) -> i32
extern "C" fn WaitForSingleObject(handle: *u8, millis: u32) -> u32
extern "C" fn GetExitCodeProcess(process: usize, code: *u32) -> i32
extern "C" fn GetEnvironmentStringsW() -> *u16
extern "C" fn FreeEnvironmentStringsW(all: *u16) -> i32

/// Closes what is in it.
type __Handle {
    raw: usize,
}

impl Drop for __Handle {
    fn drop(inout self) { __handle_end(&self) }
}

fn __handle_end(inout of: __Handle) {
    if of.raw != 0usize { __file_close(of.raw) }
    of.raw = 0usize
}

/// An argument as the C library reads it: a `"` and the `\` in front of one need a `\`. Without a space it gets no quotes, as `cmd` does not
/// know its own `/c` in them.
fn __command_quoted(inout line: String, arg: Str) {
    if arg.byte_len() > 0usize && !arg.as_bytes().iter().any(fn(b) => b <= 32u8 || b == 34u8) {
        line.push_str(arg)
        return
    }
    line.push('"')
    var slashes = 0usize
    for c in arg.chars() {
        if c == '\\' {
            slashes += 1usize
        } else {
            if c == '"' { for _ in 0usize..slashes + 1usize { line.push('\\') } }
            slashes = 0usize
        }
        line.push(c)
    }
    for _ in 0usize..slashes { line.push('\\') }
    line.push('"')
}

/// The file of a program. A name alone is looked for in the folders of `PATH` only: Windows itself would take one from the current folder first.
fn __command_find(program: Str) -> Result[List[u16], IoError] {
    let is_path = program.as_bytes().iter().any(fn(b) => __path_separates(b))
    let folders = if is_path { ".".to_string() } else { __env_var("PATH").unwrap_or("".to_string()) }
    let (places, name, ending) = (__wide(folders.as_str())?, __wide(program)?, __wide(".exe")?)
    var made = List[u16].with_capacity(300usize)
    loop {
        let n = unsafe { SearchPathW(places.ptr, name.ptr, ending.ptr, made.cap.wrapping_to_u32(), made.ptr, Ptr[u8].null()) }.to_usize()
        if n == 0usize { return Err(IoError.NotFound) }
        if n < made.cap {
            made.len = n + 1usize
            break
        }
        made.reserve(n + 1usize)
    }
    // Windows runs these with `cmd.exe`, which reads arguments in its own way: then one of them could be a command.
    let found = __text_of_wide(made.ptr, made.len - 1usize)
    let kind = Path.extension(found.as_str()).as_bytes()
    if __is_same_name(kind, "bat".as_bytes()) || __is_same_name(kind, "cmd".as_bytes()) { return Err(IoError.Unsupported) }
    Ok(made)
}

fn __wide_len(at: *u16) -> usize {
    var n = 0usize
    while __ptr_read[u16](at, n) != 0u16 { n += 1usize }
    n
}

/// All variables, each `NAME=value` with a 0 behind it, and one 0 more. The names make no difference between `a` and `A`.
fn __command_env(command: Command) -> Result[List[u16], IoError] {
    var made = List[u16].new()
    let all = unsafe { GetEnvironmentStringsW() }
    var at = all
    loop {
        let n = __wide_len(at)
        if n == 0usize { break }
        let text = __text_of_wide(at, n)
        let is_set = command.vars.iter().any(fn(v) => __is_variable(text.as_str(), v.0.as_str()))
        if !is_set { made.extend_from_slice(__slice_from_raw[u16](at, n + 1usize)) }
        at = __ptr_offset[u16](at, n + 1usize)
    }
    let _ = unsafe { FreeEnvironmentStringsW(all) }
    for (i, v) in command.vars.iter().enumerate() {
        // The last one with this name counts.
        if command.vars.iter().skip(i + 1usize).any(fn(w) => __is_same_name(w.0.as_bytes(), v.0.as_bytes())) { continue }
        match v.1 {
            None => {}
            Some(val) => {
                if v.0.is_empty() || v.0.contains("=") { return Err(IoError.Failed) }
                made.extend_from_slice(__wide(f"{v.0}={val}".to_string().as_str())? [..])
            }
        }
    }
    if made.is_empty() { made.push(0u16) }
    made.push(0u16)
    Ok(made)
}

fn __is_variable(text: Str, name: Str) -> bool {
    let (t, n) = (text.as_bytes(), name.as_bytes())
    t.len() > n.len() && t[n.len()] == 61u8 && __is_same_name(t[..n.len()], n)
}

fn __small_letter(b: u8) -> u8 { if b >= 65u8 && b <= 90u8 { b + 32u8 } else { b } }

fn __is_same_name(a: Slice[u8], b: Slice[u8]) -> bool {
    if a.len() != b.len() { return false }
    for i in 0usize..a.len() {
        if i < b.len() && __small_letter(a[i]) != __small_letter(b[i]) { return false }
    }
    true
}

/// A pipe: where it is read, and where the other program writes.
fn __command_pipe() -> Result[(__Handle, __Handle), IoError] {
    var (reader, writer) = (0usize, 0usize)
    __file_check(unsafe { CreatePipe(ptr_of(&reader), ptr_of(&writer), Ptr[u8].null(), 0u32) })?
    let ours = __Handle(raw: reader)
    let own = __Handle(raw: writer)
    Ok((ours, __command_shared(own.raw)?))
}

/// The same handle for a program that starts now. 0 stays 0.
fn __command_shared(handle: usize) -> Result[__Handle, IoError] {
    if handle == 0usize || handle == !0usize { return Ok(__Handle(raw: 0usize)) }
    var made = 0usize
    __file_check(unsafe { DuplicateHandle(!0usize, handle, !0usize, ptr_of(&made), 0u32, 1i32, 2u32) })?
    Ok(__Handle(raw: made))
}

/// Starts it with these handles, and no others, for its input, output and errors.
fn __command_start(command: Command, input: usize, out: usize, err: usize) -> Result[__Handle, IoError] {
    let program = __command_find(command.program.as_str())?
    var text = String.new()
    __command_quoted(&text, command.program.as_str())
    for arg in command.args.iter() {
        text.push(' ')
        __command_quoted(&text, arg.as_str())
    }
    let line = __wide(text.as_str())?
    let env = if command.vars.is_empty() { List[u16].new() } else { __command_env(command)? }
    let dir = match command.dir {
        Some(dir) => __wide(dir.as_str())?,
        None => List[u16].new(),
    }
    var handles: Array[usize, 3] = [0usize, 0usize, 0usize]
    var count = 0usize
    for h in [input, out, err][..].iter() {
        if h != 0usize {
            handles[checked count] = h
            count += 1usize
        }
    }
    // A `STARTUPINFOEXW`: its size, the flag for the three handles, these, and the list of what the program inherits.
    var start: Array[usize, 14] = Array.filled(0usize)
    start[0] = 112usize
    start[7] = 0x100usize << 32u32
    start[10] = input
    start[11] = out
    start[12] = err
    var size = 0usize
    let _ = unsafe { InitializeProcThreadAttributeList(Ptr[u8].null(), 1u32, 0u32, ptr_of(&size)) }
    let list = List[u64].with_capacity(size / 8usize + 1usize)
    __file_check(unsafe { InitializeProcThreadAttributeList(list.ptr.cast[u8](), 1u32, 0u32, ptr_of(&size)) })?
    start[13] = list.ptr.addr()
    var made: Array[usize, 3] = [0usize, 0usize, 0usize]
    let nothing = Ptr[u16].null()
    var status = 1i32
    if count > 0usize {
        status = unsafe { UpdateProcThreadAttribute(list.ptr.cast[u8](), 0u32, 0x20002usize, ptr_of(&handles).cast[usize](), 8usize * count, Ptr[u8].null(), Ptr[usize].null()) }
    }
    if status != 0i32 {
        // `EXTENDED_STARTUPINFO_PRESENT` and `CREATE_UNICODE_ENVIRONMENT`.
        status = unsafe {
            CreateProcessW(
                program.ptr, line.ptr, Ptr[u8].null(), Ptr[u8].null(), if count > 0usize { 1i32 } else { 0i32 }, 0x80400u32, if env.is_empty() { nothing } else { env.ptr },
                if dir.is_empty() { nothing } else { dir.ptr }, ptr_of(&start).cast[u8](), ptr_of(&made).cast[usize](),
            )
        }
    }
    let done = __file_check(status)
    unsafe { DeleteProcThreadAttributeList(list.ptr.cast[u8]()) }
    done?
    __file_close(made[1])
    Ok(__Handle(raw: made[0]))
}

/// Waits for its end.
fn __command_code(process: __Handle) -> Result[i32, IoError] {
    let _ = unsafe { WaitForSingleObject(__at(process.raw), !0u32) }
    var code = 0u32
    __file_check(unsafe { GetExitCodeProcess(process.raw, ptr_of(&code)) })?
    Ok(code.wrapping_to_i32())
}

fn __command_run(command: Command) -> Result[i32, IoError] {
    // What this program has printed comes before what the other one prints.
    let _ = unsafe { fflush(Ptr[u8].null()) }
    let input = __command_shared(unsafe { GetStdHandle(!9u32) })?
    let out = __command_shared(unsafe { GetStdHandle(!10u32) })?
    let err = __command_shared(unsafe { GetStdHandle(!11u32) })?
    let process = __command_start(command, input.raw, out.raw, err.raw)?
    __command_code(process)
}

/// All that comes out of a pipe until its last writer is gone.
fn __command_read(pipe: usize) -> List[u8] {
    var all = List[u8].new()
    loop {
        if all.cap - all.len < 4096usize { all.reserve(if all.cap < 65536usize { 65536usize } else { all.cap }) }
        var n = 0u32
        // A write of nothing also ends a read, but that is no error.
        if unsafe { ReadFile(pipe, __ptr_offset[u8](all.ptr, all.len), __file_len(all.cap - all.len), ptr_of(&n), Ptr[u8].null()) } == 0i32 { break }
        all.len += n.to_usize()
    }
    all
}

fn __command_output(command: Command) -> Result[Output, IoError] {
    let nothing = __file_open("NUL", 0u32)?
    let input = __command_shared(nothing.handle)?
    var (out, out_end) = __command_pipe()?
    var (err, err_end) = __command_pipe()?
    let process = __command_start(command, input.raw, out_end.raw, err_end.raw)?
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

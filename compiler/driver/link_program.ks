// Links the objects to a program.

use base.names
use check.decl.attributes
use check.decl.decls.STD
use code.target.SystemKind
use code.whole.Whole
use driver.options.LibKind
use driver.options.Options
use driver.options.Pgo
use driver.system.System

pub fn without_ending(path: Str) -> Str {
    var end = path.byte_len()
    for (i, byte) in path.as_bytes().iter().enumerate() { if byte == 46 { end = i } else if byte == 47 || byte == 92 { end = path.byte_len() } }
    path[checked ..end]
}

// The libraries that `@link` names.
fn libraries(w: Whole) -> List[String] {
    var made = List[String].new()
    for row in w.p.checked_program.heads.decls.rows.ids() {
        let of = w.p.checked_program.heads.decls.rows[checked row]
        if w.p.checked_program.heads.decls.module(of) == STD || !w.p.checked_program.heads.has_attribute(w.s, row, names.LINK) { continue }
        let name = w.name_in(row, names.LINK)
        if !made.contains(name) { made.push(move name) }
    }
    made
}

// For an error: the packages that need a library, except the one that is built.
fn needing(w: Whole) -> String {
    var made = List[String].new()
    for row in w.p.checked_program.heads.decls.rows.ids() {
        let of = w.p.checked_program.heads.decls.rows[checked row]
        let module = w.p.checked_program.heads.decls.module(of)
        if module == STD || w.p.checked_program.heads.decls.package(module) == 0 || !w.p.checked_program.heads.has_attribute(w.s, row, names.LINK) { continue }
        let text = f"`{w.s.program.packages[checked w.p.checked_program.heads.decls.package(module).to_usize()].name}` needs `{w.name_in(row, names.LINK)}`".to_string()
        if !made.contains(text) { made.push(move text) }
    }
    if made.is_empty() { return String.new() }
    let all = made.joined(", ")
    f"; libraries for other packages: {all}".to_string()
}

// The C compiler that is asked for its profile runtime.
pub fn driver[S: System + Sync](os: S) -> String {
    os.variable("KS_CC").unwrap_or("clang".to_string())
}

// What the linker inside of `ksc` gets on Windows, behind the objects: the C library of mingw-w64, and for what the CPU has no instruction the
// functions of compiler-rt. Clang gives its linker the same, but for the files of GCC.
comptime let OWN: Str = "-lsynchronization -lws2_32 -lmingw32 -lclang_rt.builtins-x86_64 -lmoldname -lmingwex -lmsvcrt -ladvapi32 -lshell32 -luser32 -lkernel32 --no-insert-timestamp"

pub fn link[S: System + Sync](os: S, io: BlockingIo, w: Whole, objects: List[String], o: Options, exe: Str) -> Result[(), String] {
    if o.lib == LibKind.Static {
        os.remove(exe)
        var ar_args = List[String].new()
        ar_args.push("rcs".to_string())
        ar_args.push(exe.to_string())
        for path in objects { ar_args.push(path.clone()) }
        let code = os.run("ar", ar_args)
        return match code {
            Some(0) => Ok(()),
            Some(_) => Err("archiving static library with `ar` failed".to_string()),
            None => Err("cannot run `ar` to create static library".to_string()),
        }
    }
    var words = List[String].new()
    let own = if o.lib != LibKind.None || os.variable("KS_CC").is_some() || o.pgo == Pgo.Train || w.options.system != os.kind() { String.new() } else { os.own_libraries().unwrap_or(String.new()) }
    let has_own = !own.is_empty()
    if has_own {
        for word in ["ld", "-m", "i386pep", "-Bdynamic"][..] { words.push(word.to_string()) }
        words.push(os.inside(own.as_str(), "crt2.o"))
    }
    if o.lib == LibKind.Shared {
        words.push("-shared".to_string())
        if w.options.system == SystemKind.Windows {
            words.push(f"-Wl,--out-implib,{without_ending(exe)}.dll.a".to_string())
        } else {
            words.push("-Wl,--exclude-libs,ALL".to_string())
            words.push("-Wl,-z,nodelete".to_string())
        }
    }
    // For the other kind of CPU. The C compiler has to know where the libraries for it are.
    if w.options.system != os.kind() { words.push(f"--target={w.options.system.platform().triple}".to_string()) }
    if o.pgo == Pgo.Train { words.push("-fprofile-generate".to_string()) }
    if o.check_memory && w.options.system != SystemKind.Windows { words.push("-fsanitize=address".to_string()) }
    if (o.debug != 0 || o.check_memory) && !has_own { words.push("-g".to_string()) }
    // The names of many objects can be longer than a command line.
    let list = f"{exe}.objects".to_string()
    if objects.len() > 1 {
        var lines = String.new()
        for path in objects {
            let name = path.replaced("\\", "/")
            lines.write_format(f"\"{name}\"\n")
        }
        if io.write_file(list.as_str(), lines.as_str()).is_err() { return Err(f"cannot write `{list}`".to_string()) }
        words.push(f"@{list}".to_string())
    } else { for path in objects { words.push(path.clone()) } }
    for dir in o.dirs { words.push(f"-L{dir}".to_string()) }
    var all = libraries(w)
    for lib in o.libs { if !all.contains(lib) { all.push(lib.clone()) } }
    for lib in all { words.push(f"-l{lib}".to_string()) }
    if has_own { words.push(f"-L{own}".to_string()) }
    for word in (if has_own { OWN } else { os.linked() }).split(" ") { words.push(word.to_string()) }
    words.push("-o".to_string())
    words.push(exe.to_string())
    var linker = String.new()
    var code: Option[i32] = None
    if has_own {
        linker = os.own_path()
        code = os.run(linker.as_str(), words)
    } else {
        let asked = os.variable("KS_CC")
        let is_asked = asked.is_some()
        let all = asked.unwrap_or(os.linkers().to_string())
        // The first one that is there.
        for name in all.split(if is_asked { "\n" } else { " " }) {
            linker = name.to_string()
            code = os.run(name, words)
            if code.is_some() { break }
        }
        if code.is_none() && !is_asked {
            if objects.len() > 1 { os.remove(list.as_str()) }
            let names = os.linkers().replaced(" ", "`, `")
            return Err(f"no C compiler found, which links the program: install one of `{names}`, or name one with the variable `KS_CC`".to_string())
        }
    }
    if objects.len() > 1 { os.remove(list.as_str()) }
    match code {
        Some(0) => Ok(()),
        Some(_) => Err(f"linking with `{linker}` failed{needing(w)}".to_string()),
        None => Err(f"cannot run `{linker}`".to_string()),
    }
}

// The commands of the compiler. `ksc help` lists what they do.

use code.llvm
use driver.bind
use driver.commands
use driver.doc
use driver.fix
use driver.options
use driver.options.USAGE
use driver.options.Command
use driver.project
use driver.system.System

pub fn main_on[S: System + Sync](os: S, io: BlockingIo) {
    os.start()
    let args = io.args()
    let name = if args.len() > 1 { args[1].as_str() } else { "help" }
    let result = if name == "build" { start(os, io, Command.Build, args) } else if name == "run" { start(os, io, Command.Run, args) } else if name == "test" { start(os, io, Command.Test, args) } else if name == "check" { start(os, io, Command.Check, args) } else if name == "fix" { start(os, io, Command.Fix, args) } else if name == "new" { project.make(os, io, args) } else if name == "add" { project.add(os, io, commands.VERSION, args) } else if name == "bind" { bind.run(os, io, args) } else if name == "explain" { doc.explain(io, args) } else if name == "doc" { doc.doc(os, io, args) } else if name == "version" || name == "--version" || name == "-V" {
        io.println(f"ksc {commands.VERSION} (LLVM {llvm.version()}, host {os.kind().platform().triple})")
        Ok(())
    } else if name == "ld" {
        // How `ksc` calls itself on Windows: see `links.ks`.
        os.exit(llvm.link(args))
        Ok(())
    } else if name == "cc" {
        // Embedded Clang C compiler subprocess: see `c_build.ks`.
        os.exit(llvm.clang_cc(args))
        Ok(())
    } else if name == "cc-inspect" {
        // Embedded Clang AST/macro inspector subprocess: see `c_build.ks` and `bind.ks`.
        os.exit(llvm.clang_inspect(args))
        Ok(())
    } else if name == "help" || name == "--help" || name == "-h" {
        io.println(USAGE.trim_end())
        Ok(())
    } else { Err(f"unknown command `{name}`\n\n{USAGE.trim_end()}".to_string()) }
    match result {
        Ok(_) => os.exit(0),
        Err(why) => {
            if !why.is_empty() { io.eprintln(f"error: {why}") }
            os.exit(1)
        }
    }
}

fn start[S: System + Sync](os: S, io: BlockingIo, command: Command, args: List[String]) -> Result[(), String] {
    var of = options.read(command, args)?
    if of.file.is_empty() { project.enter(os, io, commands.VERSION, &of)? } else { project.enter_file(os, io, commands.VERSION, &of)? }
    match command {
        Command.Build => commands.build(os, io, of),
        Command.Run => commands.run(os, io, of),
        Command.Test => commands.test(os, io, of),
        Command.Check => commands.check(os, io, of),
        Command.Fix => fix.fix(os, io, of),
    }
}

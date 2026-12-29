// The compiler. `ksc help` lists what it does.

use code.llvm
use code.target
use driver.commands
use driver.doc
use driver.fix
use driver.options
use driver.options.USAGE
use driver.options.Command
use driver.system_windows

fn main() {
    system_windows.plain_errors()
    let io = BlockingIo.new()
    let args = io.args()
    let name = if args.len() > 1 { args[1].as_str() } else { "help" }
    let result = if name == "build" { start(io, Command.Build, args) } else if name == "run" { start(io, Command.Run, args) } else if name == "test" { start(io, Command.Test, args) } else if name == "check" { start(io, Command.Check, args) } else if name == "fix" { start(io, Command.Fix, args) } else if name == "explain" { doc.explain(io, args) } else if name == "doc" { doc.doc(io, args) } else if name == "version" || name == "--version" || name == "-V" {
        io.println(f"ksc {commands.VERSION} (LLVM {llvm.version()}, host {target.TRIPLE})".to_string().as_str())
        Ok(())
    } else if name == "help" || name == "--help" || name == "-h" {
        io.println(USAGE.trim_end())
        Ok(())
    } else { Err(f"unknown command `{name}`\n\n{USAGE.trim_end()}".to_string()) }
    match result {
        Ok(_) => system_windows.exit(0),
        Err(why) => {
            if !why.is_empty() { io.eprintln(f"error: {why}".to_string().as_str()) }
            system_windows.exit(1)
        }
    }
}

fn start(io: BlockingIo, command: Command, args: List[String]) -> Result[(), String] {
    let of = options.read(command, args)?
    match command {
        Command.Build => commands.build(io, of),
        Command.Run => commands.run(io, of),
        Command.Test => commands.test(io, of),
        Command.Check => commands.check(io, of),
        Command.Fix => fix.fix(io, of),
    }
}

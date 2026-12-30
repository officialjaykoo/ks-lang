// Other programs. `io.run` and `io.run_output` start them, and `command_windows.ks` (`command_posix.ks` elsewhere) talks to the system.

/// A program to run, with its arguments. No shell reads them, so each arrives as it is.
pub type Command {
    program: String,
    args: List[String],
    dir: Option[String],
    // `None` takes a variable away.
    vars: List[(String, Option[String])],
}

impl Command {
    /// `program` is a name to look for in the folders of `PATH`, or a path if it has a `/` or `\` in it.
    pub fn new(program: Str) -> Command {
        Command(program: program.to_string(), args: List[String].new(), dir: None, vars: List[(String, Option[String])].new())
    }

    pub fn add_arg(inout self, arg: Str) { self.args.push(arg.to_string()) }

    /// The folder that the program starts in. Without it, that of this program.
    pub fn set_dir(inout self, dir: Str) { self.dir = Some(dir.to_string()) }

    /// A variable of the environment, besides those that this program has itself.
    pub fn set_env(inout self, name: Str, val: Str) { self.vars.push((name.to_string(), Some(val.to_string()))) }

    pub fn remove_env(inout self, name: Str) { self.vars.push((name.to_string(), None)) }
}

/// What a program left behind.
pub type Output {
    /// Its exit code. 0 is success. On Linux a program that a signal has ended has 128 and the number of that signal.
    pub code: i32,
    /// What it wrote to its standard output.
    pub out: Bytes,
    /// The same for its standard error.
    pub err: Bytes,
}

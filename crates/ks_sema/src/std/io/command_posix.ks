// Other programs on every system but Windows: not built yet.

fn __command_run(command: Command) -> Result[i32, IoError] { Err(IoError.Unsupported) }

fn __command_output(command: Command) -> Result[Output, IoError] { Err(IoError.Unsupported) }

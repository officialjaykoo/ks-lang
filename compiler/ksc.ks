// The compiler on Windows. `ksc_linux.ks` is the one for Linux.

use driver.start
use driver.system_windows.Windows

fn main() {
    let io = BlockingIo.new()
    start.main_on(Windows(io: io), io)
}

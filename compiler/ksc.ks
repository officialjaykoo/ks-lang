// The compiler on Windows. `ksc_linux.ks` is the one for Linux.

use driver.start
use driver.system_windows.Windows

fn main() {
    start.main_on(Windows(tag: 0), BlockingIo.new())
}

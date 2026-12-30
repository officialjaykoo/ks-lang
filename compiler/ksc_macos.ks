// The compiler on macOS.

use driver.start
use driver.system_macos.MacOs

fn main() {
    start.main_on(MacOs(tag: 0), BlockingIo.new())
}

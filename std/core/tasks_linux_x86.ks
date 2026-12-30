// What `tasks_linux.ks` needs of Linux on x86-64.

/// The number of the system call `futex`.
fn __futex_number() -> i64 { 202i64 }

// A record of `epoll` has 12 bytes, without a gap.

fn __event_size() -> usize { 12usize }

/// Which of its numbers of 32 bits that begins at.
fn __event_about() -> usize { 1usize }

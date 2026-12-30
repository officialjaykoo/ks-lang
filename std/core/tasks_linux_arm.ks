// What `tasks_linux.ks` needs of Linux on ARM.

/// The number of the system call `futex`.
fn __futex_number() -> i64 { 98i64 }

// A record of `epoll` has 16 bytes, with a gap in front of what the event is about.

fn __event_size() -> usize { 16usize }

/// Which of its numbers of 32 bits that begins at.
fn __event_about() -> usize { 2usize }

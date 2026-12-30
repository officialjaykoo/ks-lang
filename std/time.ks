// Lengths of time, points in time, dates, and the timers of tasks.

/// A length of time.
pub type Duration {
    nanos: u64,
}

impl Duration {
    pub fn from_nanos(n: u64) -> Duration { Duration(nanos: n) }

    pub fn from_micros(n: u64) -> Duration { Duration(nanos: __times(n, 1000u64)) }

    pub fn from_millis(n: u64) -> Duration { Duration(nanos: __times(n, 1000000u64)) }

    pub fn from_secs(n: u64) -> Duration { Duration(nanos: __times(n, 1000000000u64)) }

    pub fn as_nanos(self) -> u64 { self.nanos }

    pub fn as_millis(self) -> u64 { self.nanos / 1000000u64 }

    pub fn as_secs_f64(self) -> f64 { self.nanos.to_f64() / 1000000000.0 }
}

impl Eq for Duration {
    fn eq(self, rhs: Duration) -> bool { self.nanos == rhs.nanos }
}

impl Ord for Duration {
    fn lt(self, rhs: Duration) -> bool { self.nanos < rhs.nanos }
}

// The longest time instead of one that wrapped.
fn __times(n: u64, by: u64) -> u64 {
    if by != 0u64 && n > !0u64 / checked by { !0u64 } else { n.wrapping_mul(by) }
}

/// A point in time, from `io.now()`. Only the time between two of them means something.
pub type Instant {
    nanos: u64,
}

impl Instant {
    /// The time from `earlier` to this one, or 0 if it is not earlier.
    pub fn since(self, earlier: Instant) -> Duration {
        Duration(nanos: if self.nanos > earlier.nanos { self.nanos - earlier.nanos } else { 0u64 })
    }
}

// ---- dates ----

/// A date and a time of day, always in UTC, from `io.utc_now()`. For how long something takes, use `Instant`: this clock can be set.
pub type DateTime {
    // Since the start of 1970, without leap seconds. `nanos` counts from there on, so it is below 1,000,000,000.
    secs: i64,
    nanos: u32,
}

/// The day a number of days after 1970-01-01, after Howard Hinnant's `civil_from_days`. A year begins with March here, so the leap day is its last.
fn __date_of(days: i64) -> (i64, i64, i64) {
    let z = days + 719468
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097
    let day_of_era = z - era * 146097
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100)
    let m = (5 * day_of_year + 2) / 153
    let month = if m < 10 { m + 3 } else { m - 9 }
    (year_of_era + era * 400 + (if month <= 2 { 1 } else { 0 }), month, day_of_year - (153 * m + 2) / 5 + 1)
}

/// The other way: `days_from_civil`.
fn __days_to(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year }
    let era = (if y >= 0 { y } else { y - 399 }) / 400
    let year_of_era = y - era * 400
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1
    era * 146097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719468
}

/// The number that these digits are, or -1.
fn __digits(text: Slice[u8], from: usize, count: usize) -> i64 {
    var n = 0
    for i in from..from + count {
        if i >= text.len() || text[i] < 48u8 || text[i] > 57u8 { return -1 }
        n = n * 10 + (text[i] - 48u8).to_i64()
    }
    n
}

fn __put_digits(inout buf: String, n: i64, count: usize) {
    var by = 1
    for _ in 1usize..count { by *= 10 }
    var left = n
    while by > 0 {
        buf.push((48u8 + (left / by % 10).wrapping_to_u8()).to_char())
        left %= by
        by /= 10
    }
}

impl DateTime {
    /// `None` if there is no such day or time. A year has four digits.
    pub fn try_new(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> Option[DateTime] {
        if year < 0 || year > 9999 || month < 1 || month > 12 || day < 1 || day > 31 { return None }
        if hour < 0 || hour > 23 || minute < 0 || minute > 59 || second < 0 || second > 59 { return None }
        let days = __days_to(year, month, day)
        // The 30th of February is in March.
        if __date_of(days).2 != day { return None }
        Some(DateTime(secs: days * 86400 + hour * 3600 + minute * 60 + second, nanos: 0u32))
    }

    /// Reads RFC 3339: `2026-12-30T08:15:00Z`, also with parts of a second and with `+09:00` instead of `Z`. Only `2026-12-30` is the start of that day.
    pub fn try_parse(s: Str) -> Option[DateTime] {
        let t = s.as_bytes()
        let n = t.len()
        if n < 10usize || t[4usize] != 45u8 || t[7usize] != 45u8 { return None }
        let (year, month, day) = (__digits(t, 0usize, 4usize), __digits(t, 5usize, 2usize), __digits(t, 8usize, 2usize))
        if n == 10usize { return DateTime.try_new(year, month, day, 0, 0, 0) }
        if n < 20usize || (t[10usize] != 84u8 && t[10usize] != 116u8 && t[10usize] != 32u8) || t[13usize] != 58u8 || t[16usize] != 58u8 { return None }
        var made = DateTime.try_new(year, month, day, __digits(t, 11usize, 2usize), __digits(t, 14usize, 2usize), __digits(t, 17usize, 2usize))?
        var at = 19usize
        if t[at] == 46u8 {
            at += 1usize
            let start = at
            var by = 100000000u32
            while at < n && t[at] >= 48u8 && t[at] <= 57u8 {
                made.nanos += (t[at] - 48u8).to_u32() * by
                by /= 10u32
                at += 1usize
            }
            if at == start { return None }
        }
        if at + 1usize == n && (t[at] == 90u8 || t[at] == 122u8) { return Some(made) }
        if at + 6usize != n || t[at + 3usize] != 58u8 || (t[at] != 43u8 && t[at] != 45u8) { return None }
        let (hours, minutes) = (__digits(t, at + 1usize, 2usize), __digits(t, at + 4usize, 2usize))
        if hours < 0 || hours > 23 || minutes < 0 || minutes > 59 { return None }
        let ahead = hours * 3600 + minutes * 60
        made.secs += if t[at] == 43u8 { -ahead } else { ahead }
        Some(made)
    }

    /// The second that is so many after the start of 1970, or before it.
    pub fn from_unix_secs(secs: i64) -> DateTime { DateTime(secs: secs, nanos: 0u32) }

    pub fn unix_secs(self) -> i64 { self.secs }

    fn days(self) -> i64 { (if self.secs >= 0 { self.secs } else { self.secs - 86399 }) / 86400 }

    fn second_of_day(self) -> i64 { self.secs - self.days() * 86400 }

    pub fn year(self) -> i64 { __date_of(self.days()).0 }

    /// From 1 on.
    pub fn month(self) -> i64 { __date_of(self.days()).1 }

    /// From 1 on.
    pub fn day(self) -> i64 { __date_of(self.days()).2 }

    pub fn hour(self) -> i64 { self.second_of_day() / 3600 }

    pub fn minute(self) -> i64 { self.second_of_day() / 60 % 60 }

    pub fn second(self) -> i64 { self.second_of_day() % 60 }

    /// What is left behind the second.
    pub fn nanosecond(self) -> i64 { self.nanos.to_i64() }

    /// From 1 for Monday to 7 for Sunday.
    pub fn weekday(self) -> i64 {
        let day = (self.days() + 3) % 7
        (if day < 0 { day + 7 } else { day }) + 1
    }

    /// The time from `earlier` to this one, or 0 if it is not earlier.
    pub fn since(self, earlier: DateTime) -> Duration {
        if self <= earlier { return Duration(nanos: 0u64) }
        let secs = self.secs.wrapping_sub(earlier.secs).wrapping_to_u64()
        // More than that is no `Duration`.
        if secs > 18446744072u64 { return Duration(nanos: !0u64) }
        Duration(nanos: (secs * 1000000000u64).wrapping_add(self.nanos.to_u64()).wrapping_sub(earlier.nanos.to_u64()))
    }

    pub fn plus(self, time: Duration) -> DateTime {
        let nanos = self.nanos + (time.nanos % 1000000000u64).wrapping_to_u32()
        let secs = self.secs.wrapping_add((time.nanos / 1000000000u64).wrapping_to_i64())
        if nanos >= 1000000000u32 { DateTime(secs: secs + 1, nanos: nanos - 1000000000u32) } else { DateTime(secs: secs, nanos: nanos) }
    }

    pub fn minus(self, time: Duration) -> DateTime {
        let less = (time.nanos % 1000000000u64).wrapping_to_u32()
        let secs = self.secs.wrapping_sub((time.nanos / 1000000000u64).wrapping_to_i64())
        if self.nanos >= less { DateTime(secs: secs, nanos: self.nanos - less) } else { DateTime(secs: secs - 1, nanos: self.nanos + (1000000000u32 - less)) }
    }
}

impl Eq for DateTime {
    fn eq(self, rhs: DateTime) -> bool { self.secs == rhs.secs && self.nanos == rhs.nanos }
}

impl Ord for DateTime {
    fn lt(self, rhs: DateTime) -> bool { self.secs < rhs.secs || (self.secs == rhs.secs && self.nanos < rhs.nanos) }
}

impl Clone for DateTime {
    fn clone(self) -> DateTime { DateTime(secs: self.secs, nanos: self.nanos) }
}

// `2026-12-30T08:15:00Z`, without the parts of a second.
impl Show for DateTime {
    fn show(self, inout buf: String) {
        let (year, month, day) = __date_of(self.days())
        if year < 0 || year > 9999 { year.show(&buf) } else { __put_digits(&buf, year, 4usize) }
        buf.push('-')
        __put_digits(&buf, month, 2usize)
        buf.push('-')
        __put_digits(&buf, day, 2usize)
        buf.push('T')
        __put_digits(&buf, self.hour(), 2usize)
        buf.push(':')
        __put_digits(&buf, self.minute(), 2usize)
        buf.push(':')
        __put_digits(&buf, self.second(), 2usize)
        buf.push('Z')
    }
}

// ---- the clock ----

/// What the clock shows after `time`, or the latest time it can.
fn __clock_after(time: Duration) -> usize {
    let now = __clock()
    let nanos = time.nanos.to_usize()
    if nanos > !0usize - now { !0usize } else { now + nanos }
}

// The timers: a heap of the addresses of nodes, which lie in the frames of the tasks that wait. A node:
//  0  when, on the clock of `__clock`     8  the task     16  its place in the heap plus 1, or 0
// Words 448 to 503 of the scheduler; 488 is the time up to which a worker sleeps at most.

fn __timer_node(s: usize, i: usize) -> usize {
    __word(__word(s + 456usize) + i * 8usize)
}

fn __timer_set(s: usize, i: usize, node: usize) {
    __set_word(__word(s + 456usize) + i * 8usize, node)
    __atomic_store[usize](node + 16usize, i + 1usize, 0i32)
}

// Moves the node that belongs at `at` up or down to where the order holds.
fn __timer_settle(s: usize, at: usize, node: usize) {
    var i = at
    let n = __word(s + 464usize)
    let when = __word(node)
    while i > 0usize {
        let up = (i - 1usize) / 2usize
        let other = __timer_node(s, up)
        if __word(other) <= when {
            break
        }
        __timer_set(s, i, other)
        i = up
    }
    loop {
        var down = 2usize * i + 1usize
        if down >= n {
            break
        }
        if down + 1usize < n && __word(__timer_node(s, down + 1usize)) < __word(__timer_node(s, down)) {
            down += 1usize
        }
        let other = __timer_node(s, down)
        if __word(other) >= when {
            break
        }
        __timer_set(s, i, other)
        i = down
    }
    __timer_set(s, i, node)
}

fn __timer_show_first(s: usize) {
    let first = if __word(s + 464usize) == 0usize { !0usize } else { __word(__timer_node(s, 0usize)) }
    __atomic_store[usize](s + 480usize, first, 4i32)
}

/// Wakes the task in `node` when its time has come. The node stays where it is until `__timer_remove`.
@noinline
fn __timer_add(s: usize, node: usize) {
    __spin_lock(s + 448usize)
    let n = __word(s + 464usize)
    if n == __word(s + 472usize) {
        let more = if n == 0usize { 64usize } else { n * 2usize }
        let old = __word(s + 456usize)
        let heap = __words_new(more * 8usize)
        if n > 0usize {
            __ptr_copy_nonoverlapping[usize](Ptr[usize].from_addr(old), Ptr[usize].from_addr(heap), n)
            unsafe { free(Ptr[u8].from_addr(old)) }
        }
        __set_word(s + 456usize, heap)
        __set_word(s + 472usize, more)
    }
    __set_word(s + 464usize, n + 1usize)
    __timer_settle(s, n, node)
    __timer_show_first(s)
    let is_first = __word(node + 16usize) == 1usize
    __spin_unlock(s + 448usize)
    // All workers may sleep for longer than that.
    if is_first && __word(node) < __atomic_load[usize](s + 488usize, 4i32) {
        __sched_notify(s)
    }
}

/// Does nothing if the time has come already.
fn __timer_remove(s: usize, node: usize) {
    if __atomic_load[usize](node + 16usize, 1i32) != 0usize {
        __timer_remove_early(s, node)
    }
}

@noinline
fn __timer_remove_early(s: usize, node: usize) {
    __spin_lock(s + 448usize)
    let at = __word(node + 16usize)
    if at != 0usize {
        __timer_take(s, at - 1usize)
        __timer_show_first(s)
    }
    __spin_unlock(s + 448usize)
}

fn __timer_take(s: usize, at: usize) {
    let n = __word(s + 464usize) - 1usize
    let node = __timer_node(s, at)
    let last = __timer_node(s, n)
    __set_word(s + 464usize, n)
    // From here on the node may be gone: its task does not take the lock any more.
    __atomic_store[usize](node + 16usize, 0usize, 2i32)
    if last != node {
        __timer_settle(s, at, last)
    }
}

/// Wakes the tasks whose time has come. Returns for how many milliseconds a worker may sleep then.
fn __timers_run(s: usize) -> u32 {
    loop {
        let first = __atomic_load[usize](s + 480usize, 4i32)
        if first == !0usize {
            return !0u32
        }
        let now = __clock()
        if first > now {
            // Not longer than a day, and never too short.
            let millis = (first - now + 999999usize) / 1000000usize
            return if millis > 86400000usize { 86400000u32 } else { millis.wrapping_to_u32() }
        }
        __spin_lock(s + 448usize)
        // Some at once, so that the workers do not wait for the lock all the time.
        var due: Array[usize, 32] = Array.filled(0usize)
        var n = 0usize
        while n < 32usize && __word(s + 464usize) != 0usize {
            let node = __timer_node(s, 0usize)
            if __word(node) > now {
                break
            }
            due[checked n] = __word(node + 8usize)
            n += 1usize
            __timer_take(s, 0usize)
        }
        __timer_show_first(s)
        __spin_unlock(s + 448usize)
        for i in 0usize..n {
            __task_wake(due[checked i])
        }
    }
}

/// Lets the task wait until the clock shows `when`.
fn __task_sleep(when: usize) -> Result[(), IoError] {
    if __cancels() && __canceled(__task_current()) {
        return Err(IoError.Canceled)
    }
    var node: Array[usize, 3] = [when, __task_current(), 0usize]
    let at = ptr_of(&node).addr()
    let s = __sched_state()
    if __clock() >= when {
        __task_yield()
        return Ok(())
    }
    __timer_add(s, at)
    while __clock() < when {
        if __cancels() && __canceled(__task_current()) {
            __timer_remove(s, at)
            return Err(IoError.Canceled)
        }
        __task_park()
    }
    __timer_remove(s, at)
    Ok(())
}

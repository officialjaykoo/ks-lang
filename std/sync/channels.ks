// ---------------------------------------------------------------------------
// MPMC Channels: Sender[T], Receiver[T], and channel[T](cap)
// `cap == 0` creates an unbounded channel; `cap > 0` creates a bounded channel.
// ---------------------------------------------------------------------------
pub enum SendError {
    Disconnected,
    // The task that waited was canceled, and the value is dropped.
    Canceled,
}

pub enum RecvError {
    Disconnected,
    // The task that waited was canceled. It has taken no value.
    Canceled,
}

pub enum TryRecvError {
    Empty,
    Disconnected,
}

// Bounded channels: the array queue of crossbeam-channel (after Dmitry Vyukov's bounded MPMC
// queue). `head` and `tail` hold a slot index in the bits below `mark` and a lap count in the bits
// above it. A slot's stamp tells whose turn it is: the tail position for the next writer, that
// plus one for the next reader. The `mark` bit of `tail` says that the channel is closed.
@align(64)
type ChannelPos {
    at: UnsafeCell[usize],
}

// Threads that sleep until the channel changes. A sleeper adds itself to `count`, reads `seq`,
// tries again, and only then sleeps while `seq` is unchanged. The other side changes the channel
// first and reads `count` second. All four are `SeqCst`, so one of the two sees the other.
@align(64)
type ChannelSleepers {
    count: UnsafeCell[u32],
    seq: UnsafeCell[u32],
}

impl ChannelSleepers {
    fn new() -> ChannelSleepers {
        ChannelSleepers(count: UnsafeCell[u32].new(0u32), seq: UnsafeCell[u32].new(0u32))
    }

    fn enter(self) -> u32 {
        let _ = __atomic_fetch_add[u32](self.count.get().addr(), 1u32, 4i32)
        __atomic_load[u32](self.seq.get().addr(), 4i32)
    }

    fn leave(self) {
        let _ = __atomic_fetch_sub[u32](self.count.get().addr(), 1u32, 4i32)
    }

    fn wake_one(self) {
        if __atomic_load[u32](self.count.get().addr(), 4i32) != 0u32 {
            let p = self.seq.get().addr()
            let _ = __atomic_fetch_add[u32](p, 1u32, 4i32)
            __wake_one(p)
        }
    }

    fn wake_all(self) {
        let p = self.seq.get().addr()
        let _ = __atomic_fetch_add[u32](p, 1u32, 4i32)
        __wake_all(p)
    }
}

// Waits a little longer each time: first in place, then by letting other threads run.
fn __channel_pause(step: u32) {
    if step > 6u32 {
        __thread_yield()
        return
    }
    for _ in 0u32..step * step {
        __spin_hint()
    }
}

type ChannelSlot[T] {
    stamp: UnsafeCell[usize],
    val: UnsafeCell[T],
}

enum ChannelTry {
    Done,
    Blocked,
    Closed,
    Canceled,
}

impl ChannelTry {
    fn is_done(self) -> bool {
        match self { ChannelTry.Done => true, _ => false }
    }

    fn is_blocked(self) -> bool {
        match self { ChannelTry.Blocked => true, _ => false }
    }

    /// Why there is no value.
    fn recv_error(self) -> RecvError {
        match self { ChannelTry.Canceled => RecvError.Canceled, _ => RecvError.Disconnected }
    }

    fn send_error(self) -> SendError {
        match self { ChannelTry.Canceled => SendError.Canceled, _ => SendError.Disconnected }
    }
}

trait ChannelQueue {
    /// Takes the next value for this thread; `at` and `next` say where it is.
    fn claim_recv(self, inout at: usize, inout next: usize) -> ChannelTry
}

/// `claim_recv`, but sleeps while the channel is empty. Only with `may_stop` can that be canceled.
fn __channel_wait_recv[Q: ChannelQueue](
    io: Io, may_stop: bool, q: Q, sleepers: ChannelSleepers, inout at: usize, inout next: usize,
) -> ChannelTry {
    if __cancels() && may_stop && __canceled_here() {
        return ChannelTry.Canceled
    }
    var got = q.claim_recv(&at, &next)
    var step = 0u32
    while got.is_blocked() {
        step += 1u32
        if step <= io.__patience() {
            __channel_pause(step)
            got = q.claim_recv(&at, &next)
            continue
        }
        let seen = sleepers.enter()
        got = q.claim_recv(&at, &next)
        if got.is_blocked() {
            // Only after another look at the queue: what woke this task may have been a value.
            if __cancels() && may_stop && __canceled_here() {
                got = ChannelTry.Canceled
            } else {
                let _ = io.__wait_on(sleepers.seq.get().addr(), seen, __cancels() && may_stop)
            }
        }
        sleepers.leave()
    }
    got
}

type ChannelRing[T] {
    head: ChannelPos,
    tail: ChannelPos,
    recv_sleep: ChannelSleepers,
    send_sleep: ChannelSleepers,
    slots: *ChannelSlot[T],
    cap: usize,
    mark: usize,
    senders: UnsafeCell[usize],
    receivers: UnsafeCell[usize],
}

impl [T] ChannelRing[T] {
    fn new(cap: usize) -> ChannelRing[T] {
        // Positions count up to twice the mark, which is above `cap`.
        assert(cap < 4611686018427387904usize)
        var mark = 1usize
        while mark <= cap {
            mark *= 2usize
        }
        var slots = Ptr[ChannelSlot[T]].null()
        if cap > 0usize {
            slots = __ptr_alloc[ChannelSlot[T]](cap)
        }
        let ring = ChannelRing[T](
            head: ChannelPos(at: UnsafeCell[usize].new(0usize)),
            tail: ChannelPos(at: UnsafeCell[usize].new(0usize)),
            recv_sleep: ChannelSleepers.new(),
            send_sleep: ChannelSleepers.new(),
            slots: slots,
            cap: cap,
            mark: mark,
            senders: UnsafeCell[usize].new(1usize),
            receivers: UnsafeCell[usize].new(1usize),
        )
        for i in 0usize..cap {
            __ptr_write[usize](ring.slot(i).stamp.get(), 0usize, i)
        }
        ring
    }

    fn slot(self, i: usize) -> let ChannelSlot[T] {
        __place_at[ChannelSlot[T]](self.slots, i)
    }

    /// The position after `pos`: the next slot, or the first one of the next lap.
    fn after(self, pos: usize) -> usize {
        if (pos & (self.mark - 1usize)) + 1usize < self.cap {
            return pos + 1usize
        }
        (pos & !(self.mark * 2usize - 1usize)) + self.mark * 2usize
    }

    /// `Done`: `at` is now the slot to write, and its stamp to publish is `next`.
    fn claim_send(self, inout at: usize, inout next: usize) -> ChannelTry {
        let tail_p = self.tail.at.get().addr()
        let head_p = self.head.at.get().addr()
        let lap = self.mark * 2usize
        var step = 0u32
        var tail = __atomic_load[usize](tail_p, 0i32)
        loop {
            if (tail & self.mark) != 0usize {
                return ChannelTry.Closed
            }
            let i = tail & (self.mark - 1usize)
            let stamp = __atomic_load[usize](self.slot(i).stamp.get().addr(), 1i32)
            if stamp == tail {
                let (ok, seen) = __atomic_cmpxchg[usize](tail_p, tail, self.after(tail), 4i32, 0i32)
                if ok {
                    at = i
                    next = tail + 1usize
                    return ChannelTry.Done
                }
                tail = seen
            } else {
                if stamp + lap == tail + 1usize && __atomic_load[usize](head_p, 4i32) + lap == tail {
                    break
                }
                tail = __atomic_load[usize](tail_p, 4i32)
            }
            step += 1u32
            __channel_pause(step)
        }
        ChannelTry.Blocked
    }

    /// `claim_send`, but sleeps while the channel is full. Only with `may_stop` can that be canceled.
    fn wait_send(self, io: Io, may_stop: bool, inout at: usize, inout next: usize) -> ChannelTry {
        if __cancels() && may_stop && __canceled_here() {
            return ChannelTry.Canceled
        }
        var got = self.claim_send(&at, &next)
        var step = 0u32
        while got.is_blocked() {
            step += 1u32
            if step <= io.__patience() {
                __channel_pause(step)
                got = self.claim_send(&at, &next)
                continue
            }
            let seen = self.send_sleep.enter()
            got = self.claim_send(&at, &next)
            if got.is_blocked() {
                if __cancels() && may_stop && __canceled_here() {
                    got = ChannelTry.Canceled
                } else {
                    let _ = io.__wait_on(self.send_sleep.seq.get().addr(), seen, __cancels() && may_stop)
                }
            }
            self.send_sleep.leave()
        }
        got
    }

    fn put(self, at: usize, next: usize, move val: T) {
        __ptr_write[T](self.slot(at).val.get(), 0usize, move val)
        __atomic_store[usize](self.slot(at).stamp.get().addr(), next, 2i32)
        self.recv_sleep.wake_one()
    }

    fn take(self, at: usize, next: usize) -> T {
        let val = __ptr_read[T](self.slot(at).val.get(), 0usize)
        __atomic_store[usize](self.slot(at).stamp.get().addr(), next, 2i32)
        self.send_sleep.wake_one()
        val
    }

    fn close(self) {
        let tail_p = self.tail.at.get().addr()
        var tail = __atomic_load[usize](tail_p, 4i32)
        while (tail & self.mark) == 0usize {
            let (ok, seen) = __atomic_cmpxchg[usize](tail_p, tail, tail | self.mark, 4i32, 4i32)
            if ok {
                break
            }
            tail = seen
        }
        self.recv_sleep.wake_all()
        self.send_sleep.wake_all()
    }
}

impl [T] ChannelQueue for ChannelRing[T] {
    /// `Done`: `at` is now the slot to read, and its stamp to publish is `next`.
    fn claim_recv(self, inout at: usize, inout next: usize) -> ChannelTry {
        let tail_p = self.tail.at.get().addr()
        let head_p = self.head.at.get().addr()
        let lap = self.mark * 2usize
        var step = 0u32
        var head = __atomic_load[usize](head_p, 0i32)
        loop {
            let i = head & (self.mark - 1usize)
            let stamp = __atomic_load[usize](self.slot(i).stamp.get().addr(), 1i32)
            if stamp == head + 1usize {
                let (ok, seen) = __atomic_cmpxchg[usize](head_p, head, self.after(head), 4i32, 0i32)
                if ok {
                    at = i
                    next = head + lap
                    return ChannelTry.Done
                }
                head = seen
            } else {
                if stamp == head {
                    let tail = __atomic_load[usize](tail_p, 4i32)
                    if (tail & !self.mark) == head {
                        if tail == head {
                            break
                        }
                        return ChannelTry.Closed
                    }
                }
                head = __atomic_load[usize](head_p, 4i32)
            }
            step += 1u32
            __channel_pause(step)
        }
        ChannelTry.Blocked
    }
}

impl [T] Drop for ChannelRing[T] {
    // The last handle is gone: no other thread is here, and every claimed slot is finished.
    fn drop(inout self) {
        if self.cap == 0usize {
            return
        }
        let tail = __atomic_load[usize](self.tail.at.get().addr(), 0i32) & !self.mark
        var head = __atomic_load[usize](self.head.at.get().addr(), 0i32)
        while head != tail {
            __ptr_drop_in_place[T](self.slot(head & (self.mark - 1usize)).val.get(), 0usize)
            head = self.after(head)
        }
        __ptr_dealloc[ChannelSlot[T]](self.slots, self.cap)
    }
}

// Unbounded channels: the linked blocks of crossbeam-channel. `head` and `tail` count nodes from the
// second bit up. Every 32nd position is no node: it is passed while the next block is linked, and
// its `state` holds the address of that block. The lowest bit of `tail` says that the channel is
// closed, that of `head` that a next block exists, so receivers need not look at `tail`.
type ChannelNode[T] {
    // 1: written, 2: read, 4: the reader of this node must free the rest of the block.
    state: UnsafeCell[usize],
    val: UnsafeCell[T],
}

@align(64)
type ChannelEnd {
    at: UnsafeCell[usize],
    block: UnsafeCell[usize],
}

type ChannelList[T] {
    head: ChannelEnd,
    tail: ChannelEnd,
    first: *ChannelNode[T],
}

impl [T] ChannelList[T] {
    /// An unused list, for a bounded channel, has no block.
    fn new(used: bool) -> ChannelList[T] {
        var first = Ptr[ChannelNode[T]].null()
        if used {
            first = ChannelList[T].new_block()
        }
        ChannelList[T](
            head: ChannelEnd(at: UnsafeCell[usize].new(0usize), block: UnsafeCell[usize].new(first.addr())),
            tail: ChannelEnd(at: UnsafeCell[usize].new(0usize), block: UnsafeCell[usize].new(first.addr())),
            first: first,
        )
    }

    fn new_block() -> *ChannelNode[T] {
        let block = __ptr_alloc[ChannelNode[T]](32usize)
        for i in 0usize..32usize {
            __ptr_write[usize](__place_at[ChannelNode[T]](block, i).state.get(), 0usize, 0usize)
        }
        block
    }

    fn node(self, block: usize, i: usize) -> let ChannelNode[T] {
        __place_at[ChannelNode[T]](Ptr[ChannelNode[T]].from_addr(block), i)
    }

    /// The address of the state of node `i`.
    fn state(self, block: usize, i: usize) -> usize {
        self.node(block, i).state.get().addr()
    }

    /// False if the channel is closed. Never waits for a receiver.
    fn send(self, move val: T) -> bool {
        let at_p = self.tail.at.get().addr()
        let block_p = self.tail.block.get().addr()
        var step = 0u32
        var tail = __atomic_load[usize](at_p, 1i32)
        var block = __atomic_load[usize](block_p, 1i32)
        var spare = Ptr[ChannelNode[T]].null()
        var sent = false
        while (tail & 1usize) == 0usize {
            let i = (tail >> 1usize) % 32usize
            if i == 31usize {
                step += 1u32
                __channel_pause(step)
                tail = __atomic_load[usize](at_p, 1i32)
                block = __atomic_load[usize](block_p, 1i32)
                continue
            }
            if i == 30usize && spare.is_null() {
                spare = ChannelList[T].new_block()
            }
            let (ok, seen) = __atomic_cmpxchg[usize](at_p, tail, tail + 2usize, 4i32, 1i32)
            if ok {
                if i == 30usize {
                    __atomic_store[usize](block_p, spare.addr(), 2i32)
                    let _ = __atomic_fetch_add[usize](at_p, 2usize, 2i32)
                    __atomic_store[usize](self.state(block, 31usize), spare.addr(), 2i32)
                    spare = Ptr[ChannelNode[T]].null()
                }
                __ptr_write[T](self.node(block, i).val.get(), 0usize, move val)
                let _ = __atomic_fetch_add[usize](self.state(block, i), 1usize, 2i32)
                sent = true
                break
            }
            tail = seen
            block = __atomic_load[usize](block_p, 1i32)
            step += 1u32
            __channel_pause(step)
        }
        if !spare.is_null() {
            __ptr_dealloc[ChannelNode[T]](spare, 32usize)
        }
        sent
    }

    fn take(self, block: usize, i: usize) -> T {
        let state_p = self.state(block, i)
        var step = 0u32
        while (__atomic_load[usize](state_p, 1i32) & 1usize) == 0usize {
            step += 1u32
            __channel_pause(step)
        }
        let val = __ptr_read[T](self.node(block, i).val.get(), 0usize)
        // The reader of the last node frees the block. Where it meets a node that is still being
        // read, the reader of that node goes on.
        if i == 30usize {
            self.free_from(block, 0usize)
        } else {
            if (__atomic_fetch_add[usize](state_p, 2usize, 3i32) & 4usize) != 0usize {
                self.free_from(block, i + 1usize)
            }
        }
        val
    }

    fn free_from(self, block: usize, start: usize) {
        for i in start..30usize {
            let p = self.state(block, i)
            if (__atomic_load[usize](p, 1i32) & 2usize) == 0usize && (__atomic_fetch_add[usize](p, 4usize, 3i32) & 2usize) == 0usize {
                return
            }
        }
        __ptr_dealloc[ChannelNode[T]](Ptr[ChannelNode[T]].from_addr(block), 32usize)
    }

    fn close(self) {
        let p = self.tail.at.get().addr()
        var tail = __atomic_load[usize](p, 4i32)
        while (tail & 1usize) == 0usize {
            let (ok, seen) = __atomic_cmpxchg[usize](p, tail, tail | 1usize, 4i32, 4i32)
            if ok {
                break
            }
            tail = seen
        }
    }
}

impl [T] ChannelQueue for ChannelList[T] {
    /// `Done`: the value is node `next` of the block at address `at`.
    fn claim_recv(self, inout at: usize, inout next: usize) -> ChannelTry {
        let at_p = self.head.at.get().addr()
        let block_p = self.head.block.get().addr()
        var step = 0u32
        var head = __atomic_load[usize](at_p, 1i32)
        var block = __atomic_load[usize](block_p, 1i32)
        loop {
            let i = (head >> 1usize) % 32usize
            if i == 31usize {
                step += 1u32
                __channel_pause(step)
                head = __atomic_load[usize](at_p, 1i32)
                block = __atomic_load[usize](block_p, 1i32)
                continue
            }
            var new_head = head + 2usize
            if (head & 1usize) == 0usize {
                let tail = __atomic_load[usize](self.tail.at.get().addr(), 4i32)
                if (head >> 1usize) == (tail >> 1usize) {
                    return if (tail & 1usize) != 0usize { ChannelTry.Closed } else { ChannelTry.Blocked }
                }
                if (head >> 6usize) != (tail >> 6usize) {
                    new_head |= 1usize
                }
            }
            let (ok, seen) = __atomic_cmpxchg[usize](at_p, head, new_head, 4i32, 1i32)
            if ok {
                if i == 30usize {
                    let link_p = self.state(block, 31usize)
                    var link = __atomic_load[usize](link_p, 1i32)
                    while link == 0usize {
                        step += 1u32
                        __channel_pause(step)
                        link = __atomic_load[usize](link_p, 1i32)
                    }
                    var after = (new_head & !1usize) + 2usize
                    if __atomic_load[usize](self.state(link, 31usize), 0i32) != 0usize {
                        after |= 1usize
                    }
                    __atomic_store[usize](block_p, link, 2i32)
                    __atomic_store[usize](at_p, after, 2i32)
                }
                at = block
                next = i
                return ChannelTry.Done
            }
            head = seen
            block = __atomic_load[usize](block_p, 1i32)
            step += 1u32
            __channel_pause(step)
        }
    }
}

impl [T] Drop for ChannelList[T] {
    // The last handle is gone: no other thread is here, and every claimed node is finished.
    fn drop(inout self) {
        if self.first.is_null() {
            return
        }
        let tail = __atomic_load[usize](self.tail.at.get().addr(), 0i32) >> 1usize
        var head = __atomic_load[usize](self.head.at.get().addr(), 0i32) >> 1usize
        var block = __atomic_load[usize](self.head.block.get().addr(), 0i32)
        while head != tail {
            let i = head % 32usize
            if i == 31usize {
                let link = __atomic_load[usize](self.state(block, 31usize), 0i32)
                __ptr_dealloc[ChannelNode[T]](Ptr[ChannelNode[T]].from_addr(block), 32usize)
                block = link
            } else {
                __ptr_drop_in_place[T](self.node(block, i).val.get(), 0usize)
            }
            head += 1usize
        }
        __ptr_dealloc[ChannelNode[T]](Ptr[ChannelNode[T]].from_addr(block), 32usize)
    }
}

// A bounded channel keeps its values in `ring`, an unbounded one (`ring.cap == 0`) in `list`. Both
// count their handles and sleeping receivers in `ring`.
type ChannelShared[T] {
    ring: ChannelRing[T],
    list: ChannelList[T],
}

impl [T] ChannelShared[T] {
    fn close(self) {
        if self.ring.cap == 0usize {
            self.list.close()
        }
        // Closing the unused ring only wakes the sleepers.
        self.ring.close()
    }
}

// Functions of their own: written out in `send` and `recv` they made bounded channels 1% slower.
fn __channel_list_send[T](shared: ChannelShared[T], move val: T) -> Result[(), SendError] {
    if !shared.list.send(move val) {
        return Err(SendError.Disconnected)
    }
    shared.ring.recv_sleep.wake_one()
    Ok(())
}

fn __channel_list_recv[T](io: Io, may_stop: bool, shared: ChannelShared[T]) -> Result[T, RecvError] {
    var at = 0usize
    var next = 0usize
    let got = __channel_wait_recv[ChannelList[T]](io, may_stop, shared.list, shared.ring.recv_sleep, &at, &next)
    if !got.is_done() {
        return Err(got.recv_error())
    }
    Ok(shared.list.take(at, next))
}

@lang(Sender) pub type Sender[T] {
    shared: Arc[ChannelShared[T]],
    active: bool,
}

@lang(Receiver) pub type Receiver[T] {
    shared: Arc[ChannelShared[T]],
    active: bool,
}

unsafe impl [T: Sendable] Sendable for Sender[T] {}
unsafe impl [T: Sendable] Sync for Sender[T] {}
unsafe impl [T: Sendable] Sendable for Receiver[T] {}
unsafe impl [T: Sendable] Sync for Receiver[T] {}

pub fn channel[T](cap: usize) -> (Sender[T], Receiver[T]) {
    let shared = ChannelShared[T](ring: ChannelRing[T].new(cap), list: ChannelList[T].new(cap == 0usize))
    let arc1 = Arc[ChannelShared[T]].new(move shared)
    let arc2 = arc1.clone()
    (Sender[T](shared: arc1, active: true), Receiver[T](shared: arc2, active: true))
}

impl [T] Clone for Sender[T] {
    fn clone(self) -> Sender[T] {
        let _ = __atomic_fetch_add[usize](self.shared.__value().ring.senders.get().addr(), 1usize, 0i32)
        Sender[T](shared: self.shared.clone(), active: true)
    }
}

impl [T] Sender[T] {
    /// Waits while a bounded channel is full.
    pub fn send(self, move val: T) -> Result[(), SendError] {
        if self.shared.__value().ring.cap > 0usize {
            var at = 0usize
            var next = 0usize
            let got = self.shared.__value().ring.wait_send(BlockingIo.new(), false, &at, &next)
            if !got.is_done() {
                return Err(got.send_error())
            }
            self.shared.__value().ring.put(at, next, move val)
            return Ok(())
        }
        __channel_list_send[T](self.shared.__value(), move val)
    }

    /// `send` with `io`: a task that waits with an `EventedIo` leaves its thread to the others.
    /// Only this one can be canceled.
    pub fn send_on(self, io: Io, move val: T) -> Result[(), SendError] {
        if self.shared.__value().ring.cap > 0usize {
            var at = 0usize
            var next = 0usize
            let got = self.shared.__value().ring.wait_send(io, true, &at, &next)
            if !got.is_done() {
                return Err(got.send_error())
            }
            self.shared.__value().ring.put(at, next, move val)
            return Ok(())
        }
        __channel_list_send[T](self.shared.__value(), move val)
    }

    pub fn close(inout self) {
        if self.active {
            self.active = false
            self.shared.__value().close()
        }
    }
}

impl [T] Drop for Sender[T] {
    fn drop(inout self) {
        if self.active {
            self.active = false
            let p = self.shared.__value().ring.senders.get().addr()
            if __atomic_fetch_sub[usize](p, 1usize, 3i32) == 1usize {
                self.shared.__value().close()
            }
        }
    }
}

impl [T] Clone for Receiver[T] {
    fn clone(self) -> Receiver[T] {
        let _ = __atomic_fetch_add[usize](self.shared.__value().ring.receivers.get().addr(), 1usize, 0i32)
        Receiver[T](shared: self.shared.clone(), active: true)
    }
}

impl [T] Receiver[T] {
    /// Waits while the channel is empty and not closed.
    pub fn recv(self) -> Result[T, RecvError] {
        var at = 0usize
        var next = 0usize
        if self.shared.__value().ring.cap > 0usize {
            let got = __channel_wait_recv[ChannelRing[T]](
                BlockingIo.new(), false, self.shared.__value().ring, self.shared.__value().ring.recv_sleep, &at, &next,
            )
            if !got.is_done() {
                return Err(got.recv_error())
            }
            return Ok(self.shared.__value().ring.take(at, next))
        }
        __channel_list_recv[T](BlockingIo.new(), false, self.shared.__value())
    }

    /// `recv` with `io`: a task that waits with an `EventedIo` leaves its thread to the others.
    /// Only this one can be canceled.
    pub fn recv_on(self, io: Io) -> Result[T, RecvError] {
        var at = 0usize
        var next = 0usize
        if self.shared.__value().ring.cap > 0usize {
            let got = __channel_wait_recv[ChannelRing[T]](
                io, true, self.shared.__value().ring, self.shared.__value().ring.recv_sleep, &at, &next,
            )
            if !got.is_done() {
                return Err(got.recv_error())
            }
            return Ok(self.shared.__value().ring.take(at, next))
        }
        __channel_list_recv[T](io, true, self.shared.__value())
    }

    pub fn try_recv(self) -> Result[T, TryRecvError] {
        var at = 0usize
        var next = 0usize
        let bounded = self.shared.__value().ring.cap > 0usize
        let got = if bounded {
            self.shared.__value().ring.claim_recv(&at, &next)
        } else {
            self.shared.__value().list.claim_recv(&at, &next)
        }
        match got {
            ChannelTry.Done => {
                if bounded {
                    Ok(self.shared.__value().ring.take(at, next))
                } else {
                    Ok(self.shared.__value().list.take(at, next))
                }
            }
            ChannelTry.Blocked => Err(TryRecvError.Empty),
            _ => Err(TryRecvError.Disconnected),
        }
    }
}

impl [T] Drop for Receiver[T] {
    fn drop(inout self) {
        if self.active {
            self.active = false
            let p = self.shared.__value().ring.receivers.get().addr()
            if __atomic_fetch_sub[usize](p, 1usize, 3i32) == 1usize {
                self.shared.__value().close()
            }
        }
    }
}

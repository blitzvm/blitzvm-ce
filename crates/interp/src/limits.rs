//! PHP's two guards against a runaway script: `Maximum call stack size` and
//! `Allowed memory size`.
//!
//! The interpreter recurses on the machine stack for each PHP call, so the
//! stack is measured by how far a local variable's address is from where the
//! stack began. Memory is what the process holds, looked at now and then;
//! what a script is told it uses is what has been allocated.

use crate::control::Result;
use crate::interp::Interp;
use std::cell::Cell;
use std::io::Read;
use std::time::Duration;

/// The part of the current stack that PHP calls may use.
#[derive(Clone, Copy)]
pub struct StackBounds {
    top: usize,
    room: usize,
}

impl StackBounds {
    /// For a stack that starts about here and has `room` bytes to use.
    pub fn here(room: usize) -> StackBounds {
        StackBounds { top: stack_position(), room }
    }
}

/// Of the main thread's 1 GB: some 90,000 nested calls. It stays below the
/// memory floor, so that endless recursion ends in the catchable Error.
pub const MAIN_STACK_ROOM: usize = 320 * 1024 * 1024;
/// Of a fiber's 16 MB.
pub const FIBER_STACK_ROOM: usize = 14 * 1024 * 1024;

/// What PHP has of its 8 MB stack before it says that it is full.
const PHP_STACK: usize = 8_339_456;
/// Statements run between two looks at the memory.
const MEMORY_CHECK_EVERY: u32 = 256;
/// PHP calls keep their frames on the heap, so their depth is counted and
/// each is taken to use this much of the stack room.
const FRAME_COST: usize = 3500;
/// Our values are larger than PHP's and the program itself takes memory, so a
/// script gets this many times `memory_limit`, and at least the floor.
const MEMORY_FACTOR: usize = 4;
const MEMORY_FLOOR: usize = 640 * 1024 * 1024;
const COUNTED_FLOOR: usize = 128 * 1024 * 1024;

pub struct Limits {
    pub stack: Cell<StackBounds>,
    statements: Cell<u32>,
    /// What the program itself had allocated before a script ran.
    data_at_start: Cell<usize>,
    /// What parsing and compiling the script's files has taken.
    compiled: Cell<usize>,
    /// The process's CPU time when `max_execution_time` last began to count.
    timed_from: Cell<Duration>,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            stack: Cell::new(StackBounds::here(MAIN_STACK_ROOM)),
            statements: Cell::new(0),
            data_at_start: Cell::new(blitz_memory::live()),
            compiled: Cell::new(0),
            timed_from: Cell::new(cpu_time()),
        }
    }
}

/// The CPU time the process has used; `max_execution_time` counts this, so
/// that waiting and sleeping are free.
fn cpu_time() -> Duration {
    let used = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
    Duration::new(used.tv_sec.max(0) as u64, used.tv_nsec.max(0) as u32)
}

/// Leaves the process's signals to the other threads: they are the script's.
pub fn leave_signals_to_others() {
    #[cfg(feature = "pcntl")]
    blitz_pcntl::block_every_signal();
}

/// The last resort of the command line: a built-in that builds something huge
/// does not pass the checks above, and the process must end with a message,
/// not be killed by the system.
pub fn watch_memory() {
    std::thread::spawn(|| {
        leave_signals_to_others();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let held = resident_memory();
            if held > HARD_CEILING {
                println!("\nFatal error: Out of memory (allocated {held} bytes)");
                crate::web::remove_all_uploads();
                std::process::exit(255);
            }
        }
    });
}

/// Far above what `check_memory_now_and_then` lets a script have.
const HARD_CEILING: usize = 1280 * 1024 * 1024;

fn stack_position() -> usize {
    let here = 0u8;
    std::ptr::addr_of!(here) as usize
}

/// The bytes of memory the process holds (Linux; elsewhere there is no check).
/// Read without allocating: the thread that watches runs beside the script,
/// and what it took from the allocator would show in the script's usage.
fn resident_memory() -> usize {
    let mut buffer = [0; 128];
    let Ok(length) = std::fs::File::open("/proc/self/statm").and_then(|mut file| file.read(&mut buffer)) else {
        return 0;
    };
    let text = std::str::from_utf8(&buffer[..length]).unwrap_or_default();
    let pages: usize = text.split_whitespace().nth(1).and_then(|n| n.parse().ok()).unwrap_or(0);
    pages * 4096
}

/// The least a step must take for it alone to be held against `memory_limit`.
const LARGE: usize = 1024 * 1024;

/// What an empty script holds in PHP.
const SCRIPT_BASE: usize = 2 * 1024 * 1024;
/// A syntax tree and its bytecode are about this many times the size of
/// PHP's compiled script.
const PROGRAM_FACTOR: usize = 6;

impl Interp {
    /// `memory_get_usage`: what has been allocated since the start and not
    /// freed, above PHP's own starting point. Compiled files are counted at
    /// the size PHP would have for them.
    pub fn memory_usage(&self) -> usize {
        self.shown_usage(blitz_memory::live())
    }

    /// `memory_get_peak_usage`.
    pub fn peak_memory_usage(&self) -> usize {
        self.shown_usage(blitz_memory::peak())
    }

    fn shown_usage(&self, allocated: usize) -> usize {
        let taken = allocated.saturating_sub(self.limits.data_at_start.get());
        let compiled = self.limits.compiled.get().min(taken);
        SCRIPT_BASE + taken - compiled + compiled / PROGRAM_FACTOR
    }

    /// The script starts here: what the interpreter needed for itself is not
    /// part of its memory.
    pub(crate) fn count_memory_from_here(&self) {
        self.objects.make_room();
        self.limits.data_at_start.set(blitz_memory::live());
        blitz_memory::reset_peak();
        self.limits.compiled.set(0);
    }

    /// Runs a step whose memory is the interpreter's own, not the script's.
    pub(crate) fn keeping<T>(&self, step: impl FnOnce() -> T) -> T {
        let before = blitz_memory::live();
        let result = step();
        let taken = blitz_memory::live().saturating_sub(before);
        self.limits.data_at_start.set(self.limits.data_at_start.get().saturating_add(taken));
        result
    }

    /// Runs a step of compiling and remembers the memory it took.
    pub(crate) fn compiling<T>(&self, step: impl FnOnce() -> T) -> T {
        let before = blitz_memory::live();
        let result = step();
        let taken = blitz_memory::live().saturating_sub(before);
        self.limits.compiled.set(self.limits.compiled.get().saturating_add(taken));
        result
    }

    /// Where the stack of PHP calls starts, how much of it there is, and where
    /// the running code is in it.
    #[cfg(feature = "zend_test")]
    pub(crate) fn call_stack(&self) -> (usize, usize, usize) {
        let bounds = self.limits.stack.get();
        (bounds.top, bounds.room, stack_position())
    }

    /// Called on entering a PHP function.
    pub fn check_stack(&self) -> Result<()> {
        if !self.stack_exhausted() {
            return Ok(());
        }
        Err(self.stack_overflow(self.ini.get_int("zend.max_allowed_stack_size")))
    }

    fn stack_exhausted(&self) -> bool {
        let bounds = self.limits.stack.get();
        let depth = self.stack.borrow().len();
        let native = bounds.top.saturating_sub(stack_position());
        if native.max(depth.saturating_mul(FRAME_COST)) > bounds.room {
            return true;
        }
        // `zend.max_allowed_stack_size`: 0 is "what there is". PHP holds only
        // the machine stack against it, which plain PHP calls do not use. A
        // set size is scaled up, our frames being larger than PHP's.
        let configured = self.ini.get_int("zend.max_allowed_stack_size");
        usize::try_from(configured).is_ok_and(|size| size > 0 && native > size.saturating_mul(16).max(256 * 1024))
    }

    /// For a built-in that calls itself once for each level of nested data.
    /// It gives up at the depth PHP would: `level` is what one level takes of
    /// PHP's stack, measured with PHP.
    pub fn check_nesting(&self, depth: usize, level: usize) -> Result<()> {
        let configured = self.ini.get_int("zend.max_allowed_stack_size");
        let room = usize::try_from(configured).ok().filter(|size| *size > 0).unwrap_or(PHP_STACK);
        if depth.saturating_mul(level) > room {
            return Err(self.stack_overflow(configured));
        }
        self.check_stack()
    }

    /// As `check_nesting`, for a listing that says in its output where it
    /// stops and goes on rather than throw.
    pub fn nested_too_deep(&self, depth: usize, level: usize) -> bool {
        let configured = self.ini.get_int("zend.max_allowed_stack_size");
        let room = usize::try_from(configured).ok().filter(|size| *size > 0).unwrap_or(PHP_STACK);
        depth.saturating_mul(level) > room || self.stack_exhausted()
    }

    fn stack_overflow(&self, configured: i64) -> crate::control::Unwind {
        let shown = usize::try_from(configured).ok().filter(|size| *size > 0).unwrap_or(PHP_STACK);
        self.error(format!(
            "Maximum call stack size of {shown} bytes (zend.max_allowed_stack_size - zend.reserved_stack_size) reached. Infinite recursion?"
        ))
    }

    /// Runs the handlers of signals that arrived, between two instructions.
    pub(crate) fn deliver_signals(&self) -> Result<()> {
        #[cfg(feature = "pcntl")]
        crate::ext::pcntl::deliver(self)?;
        Ok(())
    }

    /// Lets `max_execution_time` begin to count again.
    pub fn restart_time_limit(&self) {
        self.limits.timed_from.set(cpu_time());
    }

    fn check_time(&self) -> Result<()> {
        let seconds = self.ini.get_int("max_execution_time");
        let Ok(allowed) = u64::try_from(seconds) else {
            return Ok(());
        };
        if allowed == 0 || cpu_time().saturating_sub(self.limits.timed_from.get()) < Duration::from_secs(allowed) {
            return Ok(());
        }
        // What runs at shutdown has the time anew.
        self.restart_time_limit();
        let plural = if allowed == 1 { "" } else { "s" };
        Err(self.fatal(format!("Maximum execution time of {allowed} second{plural} exceeded")))
    }

    /// Called for every statement.
    pub fn check_memory_now_and_then(&self) -> Result<()> {
        let count = self.limits.statements.get().wrapping_add(1);
        self.limits.statements.set(count);
        if count % MEMORY_CHECK_EVERY != 0 {
            return Ok(());
        }
        self.check_time()?;
        let Ok(limit) = usize::try_from(self.ini.get_int("memory_limit")) else {
            return Ok(());
        };
        let allowed = limit.saturating_mul(MEMORY_FACTOR).max(MEMORY_FLOOR);
        // What was allocated says it sooner and more exactly, where the
        // program counts that.
        let counted = limit.saturating_mul(MEMORY_FACTOR).max(COUNTED_FLOOR);
        if self.memory_usage() > counted || resident_memory() > allowed {
            // Shutdown drops the buffers of a script that is past its limit
            // (`php_request_shutdown`), and their handlers are not run.
            self.ob_discard_all();
            return Err(self.memory_exhausted(limit, 4096));
        }
        Ok(())
    }

    /// For a built-in about to build one large value of `bytes` bytes.
    pub fn check_allocation(&self, bytes: usize) -> Result<()> {
        match usize::try_from(self.ini.get_int("memory_limit")) {
            Ok(limit) if bytes > limit => Err(self.memory_exhausted(limit, bytes)),
            _ => Ok(()),
        }
    }

    /// Before a buffer of a length the script chose: one no allocation can
    /// give ends the script as PHP's allocator does, also with no
    /// `memory_limit` (`zend_mm_safe_error`).
    pub(crate) fn check_buffer(&self, bytes: usize) -> Result<()> {
        self.check_allocation(bytes)?;
        if Vec::<u8>::new().try_reserve_exact(bytes).is_err() {
            let held = self.memory_usage();
            return Err(self.fatal(format!("Out of memory (allocated {held} bytes) (tried to allocate {bytes} bytes)")));
        }
        Ok(())
    }

    /// Such a buffer, of zeros (`emalloc`).
    pub(crate) fn zeroed_buffer(&self, bytes: usize) -> Result<Vec<u8>> {
        self.check_buffer(bytes)?;
        Ok(vec![0; bytes])
    }

    /// Before a string is made `bytes` bytes longer. As in `check_growth`,
    /// only a large step is held against `memory_limit`.
    pub(crate) fn check_string_growth(&self, bytes: usize) -> Result<()> {
        if bytes < LARGE {
            return Ok(());
        }
        self.check_room(bytes)
    }

    /// Before two strings are joined into one of `bytes` bytes. Only a result
    /// that is itself large against `memory_limit` counts: the temporaries of
    /// an expression are held longer here than in PHP.
    pub(crate) fn check_concat(&self, bytes: usize) -> Result<()> {
        if usize::try_from(self.ini.get_int("memory_limit")).is_ok_and(|limit| bytes >= limit / 2) {
            return self.check_room(bytes);
        }
        Ok(())
    }

    /// After a built-in that made the script `bytes` bytes larger: only a
    /// large step is held against `memory_limit`, our small values being
    /// larger than PHP's.
    pub(crate) fn check_growth(&self, bytes: usize) -> Result<()> {
        match usize::try_from(self.ini.get_int("memory_limit")) {
            Ok(limit) if bytes >= LARGE && self.memory_usage() > limit => Err(self.memory_exhausted(limit, bytes)),
            _ => Ok(()),
        }
    }

    /// After a built-in that returns many small values, such as a list of
    /// tokens: together they are held against `memory_limit`.
    pub(crate) fn check_result_size(&self, bytes: usize) -> Result<()> {
        match usize::try_from(self.ini.get_int("memory_limit")) {
            Ok(limit) if self.memory_usage() > limit => Err(self.memory_exhausted(limit, bytes)),
            _ => Ok(()),
        }
    }

    /// The same while output is being printed: if a buffer has kept too much
    /// of it, PHP drops what is buffered and says so.
    pub(crate) fn check_buffered_output(&self, bytes: usize) -> Result<()> {
        if bytes < LARGE {
            return Ok(());
        }
        match usize::try_from(self.ini.get_int("memory_limit")) {
            // PHP's buffers grow by their block size; what ours have set
            // aside beyond their contents is not the script's.
            Ok(limit) if self.memory_usage().saturating_sub(self.spare_output_room()) > limit => {
                self.ob_discard_all();
                Err(self.memory_exhausted(limit, bytes))
            }
            _ => Ok(()),
        }
    }

    /// Before PHP's table of objects grows to `size` entries.
    pub(crate) fn check_object_table(&self, size: usize) -> Result<()> {
        self.check_room(size.saturating_mul(8))
    }

    /// Before an allocation of PHP's of `bytes` bytes beside what the script
    /// already holds (`zend_mm_alloc_pages` against the limit).
    pub(crate) fn check_room(&self, bytes: usize) -> Result<()> {
        match usize::try_from(self.ini.get_int("memory_limit")) {
            Ok(limit) if self.memory_usage().saturating_add(bytes) > limit => Err(self.memory_exhausted(limit, bytes)),
            _ => Ok(()),
        }
    }

    fn spare_output_room(&self) -> usize {
        let buffers = self.output.buffers.borrow();
        buffers.iter().map(|buffer| buffer.data.capacity() - buffer.data.len()).sum()
    }

    pub(crate) fn memory_exhausted(&self, limit: usize, wanted: usize) -> crate::control::Unwind {
        // PHP's trace for this error has only the innermost call.
        let mut stack = self.stack.borrow_mut();
        let outer = stack.len().saturating_sub(1);
        stack.drain(..outer);
        drop(stack);
        self.fatal(format!("Allowed memory size of {limit} bytes exhausted (tried to allocate {wanted} bytes)"))
    }
}

//! `register_tick_function` and what `declare(ticks=N)` runs. Follows php-src
//! 8.6 ext/standard/basic_functions.c and Zend/zend_vm_def.h (ZEND_TICKS)
//! (BSD-3-Clause, The PHP Group and Contributors).

use crate::builtin::{Args, Table};
use crate::call::callable::Target;
use crate::call::Passed;
use crate::control::Result;
use crate::ext::spl::same_loader;
use crate::interp::Interp;
use blitz_runtime::Value;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

struct TickFunction {
    target: Target,
    arguments: Vec<Value>,
    /// It is not called again from a statement of its own.
    calling: Cell<bool>,
}

#[derive(Default)]
struct Ticks {
    /// The ticked statements since the functions last ran.
    count: Cell<u64>,
    functions: RefCell<Vec<Rc<TickFunction>>>,
}

pub fn register(table: &mut Table) {
    table.add("register_tick_function", register_tick_function);
    table.add("unregister_tick_function", unregister_tick_function);
}

fn register_tick_function(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = interp.require_callable(&args.get(0))?;
    let function = TickFunction { target, arguments: args.rest(1), calling: Cell::new(false) };
    interp.state::<Ticks>().functions.borrow_mut().push(Rc::new(function));
    Ok(Value::Bool(true))
}

fn unregister_tick_function(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = interp.require_callable(&args.get(0))?;
    let state = interp.state::<Ticks>();
    let found = state.functions.borrow().iter().position(|known| same_loader(&known.target, &target));
    if let Some(at) = found {
        if state.functions.borrow()[at].calling.get() {
            return Err(interp.error("Registered tick function cannot be unregistered while it is being executed"));
        }
        // Dropped after the borrow ends: destructors may run.
        let old = state.functions.borrow_mut().remove(at);
        drop(old);
    }
    Ok(Value::Null)
}

/// One ticked statement is done, in code that ticks every `every` statements.
pub fn tick(interp: &Interp, every: u32) -> Result<()> {
    let state = interp.state::<Ticks>();
    state.count.set(state.count.get() + 1);
    if state.count.get() < u64::from(every) {
        return Ok(());
    }
    state.count.set(0);
    // The signals that have arrived are handled on a tick too.
    #[cfg(feature = "pcntl")]
    crate::ext::pcntl::dispatch_queued(interp)?;
    // Functions registered or removed by one of them count at once.
    let mut at = 0;
    loop {
        let Some(function) = state.functions.borrow().get(at).cloned() else {
            return Ok(());
        };
        at += 1;
        if function.calling.replace(true) {
            continue;
        }
        let arguments = function.arguments.clone().into_iter().map(Passed::value).collect();
        // No fiber is switched from inside a tick.
        let blocked = interp.fibers_blocked.replace(true);
        let called = interp.call_with_values(&function.target, arguments);
        interp.fibers_blocked.set(blocked);
        function.calling.set(false);
        called?;
    }
}

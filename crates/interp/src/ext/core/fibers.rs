//! The methods of `Fiber`.

use crate::builtin::{method, Args, Builtin, Handler};
use crate::control::Result;
use crate::fiber::{Fiber, Resume};
use crate::interp::Interp;
use blitz_runtime::{Object, Value};
use indexmap::IndexMap;
use std::rc::Rc;

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let mut add = |name: &str, params: &str, required: usize, handler: Handler| {
        table.insert(name.to_string(), Rc::new(method(name, params, required, handler)));
    };
    add("Fiber::__construct", "callback:callable:", 1, construct);
    add("Fiber::start", "args:mixed:v", 0, start);
    add("Fiber::resume", "value:mixed:", 0, resume);
    add("Fiber::throw", "exception:Throwable:", 1, throw);
    add("Fiber::isStarted", "", 0, is_started);
    add("Fiber::isSuspended", "", 0, is_suspended);
    add("Fiber::isRunning", "", 0, is_running);
    add("Fiber::isTerminated", "", 0, is_terminated);
    add("Fiber::getReturn", "", 0, get_return);
    add("Fiber::getCurrent", "", 0, get_current);
    add("Fiber::suspend", "value:mixed:", 0, suspend);
}

fn this(interp: &Interp, args: &Args) -> Result<(Object, Rc<Fiber>)> {
    if let Some(object) = &args.this
        && let Some(fiber) = object.internal::<Fiber>()
    {
        return Ok((object.clone(), fiber));
    }
    Err(interp.throw_new("FiberError", "Cannot switch fibers in current execution context"))
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    if let Some(object) = &args.this {
        if object.internal::<Fiber>().is_some() {
            return Err(interp.throw_new("FiberError", "Cannot call constructor twice"));
        }
        object.set_internal(Rc::new(Fiber::new(args.get(0))));
    }
    Ok(Value::Null)
}

fn start(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, fiber) = this(interp, args)?;
    let arguments = args.rest(0);
    interp.start_fiber(&object, &fiber, arguments)
}

fn resume(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, fiber) = this(interp, args)?;
    interp.resume_fiber(&object, &fiber, Resume::Value(args.get(0)))
}

fn throw(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, fiber) = this(interp, args)?;
    let Some(exception) = args.object(0) else {
        return Ok(Value::Null);
    };
    interp.resume_fiber(&object, &fiber, Resume::Throw(exception))
}

fn is_started(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(this(interp, args)?.1.is_started()))
}

fn is_suspended(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(this(interp, args)?.1.is_suspended()))
}

fn is_running(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(this(interp, args)?.1.is_running()))
}

fn is_terminated(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(this(interp, args)?.1.is_terminated()))
}

fn get_return(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, fiber) = this(interp, args)?;
    interp.fiber_return_value(&fiber)
}

fn get_current(interp: &Interp, _: &mut Args) -> Result<Value> {
    Ok(interp.current_fiber().map_or(Value::Null, Value::Object))
}

fn suspend(interp: &Interp, args: &mut Args) -> Result<Value> {
    interp.suspend_fiber(args.get(0))
}

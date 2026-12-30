//! The virtual machine: frames in a list and one loop over the instructions.
//! Each family of instructions has its own file; the loop only calls them.
//!
//! PHP code calling PHP code pushes a frame. Only a built-in that calls back
//! starts the loop again.

mod arrays;
mod calls;
mod classes;
mod code;
mod exceptions;
mod frame;
mod generators;
mod include;
mod iteration;
mod magic;
mod operators;
mod places;
mod preload;
mod scope;
mod variables;

pub use code::CompiledCode;
pub use frame::{Frame, Temporary, Variable};
pub(crate) use generators::Delegate;
pub(crate) use iteration::Iteration;
pub(crate) use preload::Preload;

use crate::control::{Result, Unwind};
use crate::generator::Yielded;
use crate::interp::Interp;
use blitz_compiler::bytecode::{Instruction, Register};
use blitz_runtime::{Cell, Value};

/// How a run of the loop ends without an exception.
pub enum Outcome {
    /// The value, and the storage when it is returned by reference.
    Returned(Value, Option<Cell>),
    /// A generator's frame, the only one of its loop, is suspended.
    Yielded(Yielded),
}

/// What an instruction asks the loop to do next.
pub enum Next {
    Continue,
    /// A function written in PHP was called.
    Enter(Box<Frame>),
    /// The running frame returns this.
    Leave(Value, Option<Cell>),
    Yield(Box<Yielded>),
}

impl Interp {
    /// Runs a frame, and those it calls, until it returns.
    pub fn run_frame(&self, first: Frame) -> Result<(Value, Option<Cell>)> {
        let (frame, outcome) = self.run_loop(first);
        match outcome {
            Ok(Outcome::Returned(value, cell)) => {
                self.leave(frame)?;
                Ok((value, cell))
            }
            Ok(Outcome::Yielded(_)) => {
                let thrown = self.error("Cannot yield from outside a generator");
                let left = self.leave(frame);
                Err(self.thrown_on_the_way(thrown, left))
            }
            Err(unwind) => {
                let left = self.leave(frame);
                Err(self.thrown_on_the_way(unwind, left))
            }
        }
    }

    /// The loop. The first frame is given back to the caller, the frames it
    /// calls are ended here.
    pub(super) fn run_loop(&self, first: Frame) -> (Frame, Result<Outcome>) {
        let mut first = first;
        let mut called: Vec<Frame> = Vec::new();
        #[cfg(feature = "zend_test")]
        if let Err(unwind) = self.observe_enter(&first) {
            return (first, Err(unwind));
        }
        loop {
            let frame = called.last_mut().unwrap_or(&mut first);
            if frame.globals_seen != self.globals_changes.get() && self.is_global_scope(frame) {
                self.take_up_globals(frame);
            }
            let step = self.step(frame).and_then(|next| {
                self.failed_reference_write()?;
                if self.objects.has_pending_destructors() {
                    self.run_destructors()?;
                }
                if self.collection_due() {
                    self.collect_cycles()?;
                }
                Ok(next)
            });
            let step = step.and_then(|next| match next {
                Next::Continue => Ok(None),
                Next::Enter(callee) => {
                    called.push(*callee);
                    #[cfg(feature = "zend_test")]
                    self.observe_enter(called.last().expect("the frame entered"))?;
                    Ok(None)
                }
                Next::Leave(value, cell) => {
                    // By reference, what is returned is in the storage.
                    #[cfg(feature = "zend_test")]
                    {
                        let returned = cell.as_ref().map_or_else(|| value.clone(), |cell| cell.borrow().clone());
                        self.observe_leave(called.last().unwrap_or(&first), Ok(&returned))?;
                    }
                    let Some(done) = called.pop() else {
                        return Ok(Some(Outcome::Returned(value, cell)));
                    };
                    let dst = done.destination;
                    let included = done.included;
                    self.leave(done)?;
                    if included {
                        self.take_up_included(called.last_mut().unwrap_or(&mut first));
                    }
                    if let Some(dst) = dst {
                        let caller = called.last_mut().unwrap_or(&mut first);
                        match cell {
                            Some(cell) => self.hold(caller, dst, Temporary::Reference(cell)),
                            None => self.store(caller, dst, value),
                        }
                    }
                    Ok(None)
                }
                Next::Yield(yielded) => {
                    // A generator's frame is the only one of its loop.
                    #[cfg(feature = "zend_test")]
                    self.observe_leave(&first, Ok(&yielded.value))?;
                    Ok(Some(Outcome::Yielded(*yielded)))
                }
            });
            let step = match step {
                Err(unwind) => self.unwind(&mut first, &mut called, unwind).map(|()| None),
                step => step,
            };
            match step {
                Ok(None) => {}
                Ok(Some(outcome)) => return (first, Ok(outcome)),
                Err(unwind) => return (first, Err(unwind)),
            }
        }
    }

    /// Tells the observer that a frame begins to run.
    #[cfg(feature = "zend_test")]
    fn observe_enter(&self, frame: &Frame) -> Result<()> {
        match self.observed_frame(frame) {
            Some(observed) => self.observe_begin(&observed),
            None => Ok(()),
        }
    }

    /// Tells the observer that a frame returns, yields or is unwound.
    #[cfg(feature = "zend_test")]
    fn observe_leave(&self, frame: &Frame, returned: std::result::Result<&Value, &Unwind>) -> Result<()> {
        match self.observed_frame(frame) {
            Some(observed) => self.observe_end(&observed, returned),
            None => Ok(()),
        }
    }

    /// Takes frames off until one has a `catch` or `finally` for what was
    /// thrown.
    fn unwind(&self, first: &mut Frame, called: &mut Vec<Frame>, mut unwind: Unwind) -> Result<()> {
        loop {
            let frame = called.last_mut().unwrap_or(first);
            let handled = match &unwind {
                Unwind::Throw(exception) => match self.handle(frame, exception) {
                    Ok(handled) => handled,
                    Err(replaced) => {
                        unwind = replaced;
                        continue;
                    }
                },
                Unwind::CloseGenerator => self.close_into_finally(frame),
                _ => false,
            };
            if handled {
                return Ok(());
            }
            #[cfg(feature = "zend_test")]
            if let Err(later) = self.observe_leave(called.last().unwrap_or(first), Err(&unwind)) {
                unwind = later;
            }
            let Some(frame) = called.pop() else {
                return Err(unwind);
            };
            if let Some(object) = &frame.constructing {
                object.disable_destructor();
            }
            let left = self.leave(frame);
            unwind = self.thrown_on_the_way(unwind, left);
        }
    }

    /// What travels on when ending a frame, which may run destructors, threw
    /// while `unwind` was on its way: the new exception, with the old one as
    /// its previous.
    pub(crate) fn thrown_on_the_way(&self, unwind: Unwind, left: Result<()>) -> Unwind {
        match (unwind, left) {
            (Unwind::Throw(earlier), Err(Unwind::Throw(later))) => {
                self.chain_previous(&later, earlier);
                Unwind::Throw(later)
            }
            (Unwind::Exit, _) => Unwind::Exit,
            (_, Err(later)) => later,
            (unwind, Ok(())) => unwind,
        }
    }

    /// Executes the instruction at the frame's position.
    fn step(&self, frame: &mut Frame) -> Result<Next> {
        let code = frame.code.clone();
        let at = frame.position;
        frame.position += 1;
        self.line.set(code.lines[at]);
        match code.instructions[at] {
            Instruction::LoadThis { dst } => self.load_this(frame, dst)?,
            Instruction::QuietThis { dst } => self.quiet_this(frame, dst),
            Instruction::ReferenceThis { dst } => self.reference_this(frame, dst)?,
            Instruction::Magic { dst, which } => self.magic_constant_instruction(frame, dst, which),
            Instruction::JumpIfNull { value, to } => self.jump_if_null(frame, value, to)?,
            Instruction::Yield { key, value } => return self.yield_value(frame, key, value),
            Instruction::YieldReference { key, place } => return self.yield_reference(frame, key, place),
            Instruction::Received { dst } => self.received(frame, dst)?,
            Instruction::DelegateStart { delegate, source } => self.delegate_start(frame, delegate, source)?,
            Instruction::YieldFrom { dst, delegate } => return self.yield_from(frame, dst, delegate),
            Instruction::PlaceVariable { dst, name } => self.place_variable(frame, dst, name, false)?,
            Instruction::PlaceVariableToUpdate { dst, name } => self.place_variable(frame, dst, name, true)?,
            Instruction::UnsetNamed { name } => self.unset_named(frame, name)?,
            Instruction::RequireVariable { variable } => {
                self.read(frame, variable)?;
            }
            Instruction::UnsetStaticProperty { class, name } => {
                let (class, _) = self.class_of_operand(frame, class)?;
                let name = self.read_name(frame, name)?;
                let class = class.name_str();
                return Err(self.error(format!("Attempt to unset static property {class}::${}", String::from_utf8_lossy(&name))));
            }
            Instruction::QuietNamed { dst, name } => self.quiet_named(frame, dst, name)?,
            Instruction::Include { dst, kind, path } => return self.include_instruction(frame, dst, kind, path),
            Instruction::Eval { dst, code } => return self.eval_instruction(frame, dst, code),
            Instruction::LoadConstant { dst, constant } => {
                self.store(frame, dst, code.constants[constant as usize].clone());
            }
            Instruction::Copy { dst, source } => self.copy(frame, dst, source)?,
            Instruction::Free { register } | Instruction::FreeLeft { register, .. } => self.free(frame, register),

            Instruction::Add { dst, left, right } => self.add(frame, dst, left, right)?,
            Instruction::Subtract { dst, left, right } => self.subtract(frame, dst, left, right)?,
            Instruction::Multiply { dst, left, right } => self.multiply(frame, dst, left, right)?,
            Instruction::Divide { dst, left, right } => self.divide(frame, dst, left, right)?,
            Instruction::Modulo { dst, left, right } => self.modulo(frame, dst, left, right)?,
            Instruction::Power { dst, left, right } => self.power_of(frame, dst, left, right)?,
            Instruction::Concat { dst, left, right } => self.concat(frame, dst, left, right)?,
            Instruction::ShiftLeft { dst, left, right } => self.shift_left(frame, dst, left, right)?,
            Instruction::ShiftRight { dst, left, right } => self.shift_right(frame, dst, left, right)?,
            Instruction::BitAnd { dst, left, right } => self.bit_and(frame, dst, left, right)?,
            Instruction::BitOr { dst, left, right } => self.bit_or(frame, dst, left, right)?,
            Instruction::BitXor { dst, left, right } => self.bit_xor(frame, dst, left, right)?,
            Instruction::BitNot { dst, value } => self.bit_not(frame, dst, value)?,
            Instruction::Not { dst, value } => self.not(frame, dst, value)?,
            Instruction::BoolXor { dst, left, right } => self.bool_xor(frame, dst, left, right)?,
            Instruction::Equal { dst, left, right } => self.equal(frame, dst, left, right)?,
            Instruction::NotEqual { dst, left, right } => self.not_equal(frame, dst, left, right)?,
            Instruction::Identical { dst, left, right } => self.identical_to(frame, dst, left, right)?,
            Instruction::NotIdentical { dst, left, right } => self.not_identical(frame, dst, left, right)?,
            Instruction::Less { dst, left, right } => self.less(frame, dst, left, right)?,
            Instruction::LessOrEqual { dst, left, right } => self.less_or_equal(frame, dst, left, right)?,
            Instruction::Spaceship { dst, left, right } => self.spaceship(frame, dst, left, right)?,
            Instruction::Cast { dst, kind, value } => self.cast_value(frame, dst, kind, value)?,
            Instruction::CaseEqual { dst, subject, value } => self.case_equal(frame, dst, subject, value)?,
            Instruction::CaseIdentical { dst, subject, value } => self.case_identical(frame, dst, subject, value)?,

            Instruction::Jump { to } => self.jump(frame, to)?,
            Instruction::JumpIfTrue { condition, to } => self.jump_if(frame, condition, true, to)?,
            Instruction::JumpIfFalse { condition, to } => self.jump_if(frame, condition, false, to)?,
            Instruction::JumpIfTrueKeep { value, to } => self.jump_if_true_keep(frame, value, to)?,
            Instruction::JumpIfNotNull { value, to } => self.jump_if_not_null(frame, value, to)?,
            Instruction::RequireEnum { object } => self.require_enum(frame, object)?,
            Instruction::RequireArray { value } => self.require_array(frame, value)?,
            Instruction::RequireNoObject { value } => self.require_no_object(frame, value)?,
            Instruction::MatchFailed { subject } => self.match_failed(frame, subject)?,

            Instruction::FetchVariable { dst, name } => self.fetch_variable(frame, dst, name)?,
            Instruction::FetchGlobal { dst, name } => self.fetch_global(frame, dst, name)?,
            Instruction::FetchGlobals { dst } => self.fetch_globals(frame, dst),
            Instruction::FetchElement { dst, base, key } => self.fetch_element(frame, dst, base, key)?,
            Instruction::FetchListElement { dst, base, key } => self.fetch_list_element(frame, dst, base, key)?,
            Instruction::FetchProperty { dst, object, member } => self.fetch_property(frame, dst, object, member)?,
            Instruction::FetchStaticProperty { dst, class, member } => {
                self.fetch_static_property(frame, dst, class, member)?
            }
            Instruction::FetchConstant { dst, name } => self.fetch_constant(frame, dst, name)?,
            Instruction::FetchClassConstant { dst, class, member, constant, computed } => {
                self.fetch_class_constant(frame, dst, class, member, constant, computed)?
            }
            Instruction::FetchClassName { dst, class, constant } => self.fetch_class_name(frame, dst, class, constant)?,

            Instruction::PlaceElement { dst, base, key } => self.place_element(frame, dst, base, key)?,
            Instruction::PlaceAppend { dst, base } => self.place_append(frame, dst, base),
            Instruction::PlaceProperty { dst, object, member } => self.place_property(frame, dst, object, member)?,
            Instruction::PlaceStaticProperty { dst, class, member, assigned, unset } => {
                self.place_static_property(frame, dst, class, member, assigned, unset)?
            }
            Instruction::PlaceGlobal { dst, name } => self.place_global(frame, dst, name)?,

            Instruction::Assign { target, value, dst } => self.assign_target(frame, target, value, dst)?,
            Instruction::AssignRef { target, source, dst } => self.assign_reference(frame, target, source, dst)?,
            Instruction::CompoundAssign { operator, target, value, dst } => {
                self.compound_assign_to(frame, operator, target, value, dst)?
            }
            Instruction::PreIncrement { target, dst } => self.step_target(frame, target, true, false, dst)?,
            Instruction::PreDecrement { target, dst } => self.step_target(frame, target, false, false, dst)?,
            Instruction::PostIncrement { target, dst } => self.step_target(frame, target, true, true, dst)?,
            Instruction::PostDecrement { target, dst } => self.step_target(frame, target, false, true, dst)?,
            Instruction::BindGlobal { variable } => self.bind_global(frame, variable),
            Instruction::BindGlobalNamed { name } => self.bind_global_named(frame, name)?,
            Instruction::BindStaticProperty { class, member, source, dst } => {
                self.bind_static_property_of(frame, class, member, source, dst)?
            }
            Instruction::BindStatic { variable, to } => self.bind_static(frame, variable, to),
            Instruction::InitStatic { variable, value } => self.init_static(frame, variable, value)?,
            Instruction::UnsetVariable { variable } => self.unset_variable(frame, variable),
            Instruction::UnsetElement { base, key } => self.unset_element(frame, base, key)?,
            Instruction::UnsetProperty { object, member } => self.unset_property_of(frame, object, member)?,
            Instruction::UnsetGlobal { name } => self.unset_global(frame, name)?,

            Instruction::QuietVariable { dst, variable } => self.quiet_variable_value(frame, dst, variable),
            Instruction::QuietPlace { dst, place } => self.quiet_place(frame, dst, place)?,
            Instruction::ReferenceableSource { register } => self.referenceable_source(frame, register)?,
            Instruction::QuietElement { dst, base, key } => self.quiet_element(frame, dst, base, key)?,
            Instruction::EmptyElement { dst, base, key } => self.empty_element(frame, dst, base, key)?,
            Instruction::QuietProperty { dst, object, member } => {
                self.quiet_property_of(frame, dst, object, member)?
            }
            Instruction::QuietStaticProperty { dst, class, member } => {
                self.quiet_static_property(frame, dst, class, member)?
            }
            Instruction::QuietGlobal { dst, name } => self.quiet_global(frame, dst, name)?,
            Instruction::IssetVariable { dst, variable } => self.isset_variable(frame, dst, variable),
            Instruction::IssetElement { dst, base, key } => self.isset_element(frame, dst, base, key)?,
            Instruction::IssetProperty { dst, object, member } => self.isset_property(frame, dst, object, member)?,
            Instruction::EmptyProperty { dst, object, member } => self.empty_property(frame, dst, object, member)?,

            Instruction::NewArray { dst } => self.new_array(frame, dst),
            Instruction::ArrayPush { array, value } => self.array_push(frame, array, value)?,
            Instruction::ArrayInsert { array, key, value } => self.array_insert(frame, array, key, value)?,
            Instruction::ArrayBind { array, key, source } => self.array_bind(frame, array, key, source)?,
            Instruction::ArraySpread { array, source } => self.array_spread(frame, array, source)?,

            Instruction::IterateStart { iterator, subject, by_reference, end } => {
                self.iterate_start(frame, iterator, subject, by_reference, end)?
            }
            Instruction::IterateNext { iterator, value, key, end } => {
                self.iterate_next(frame, iterator, value, key, end)?
            }

            Instruction::InitFunction { name } => self.init_function(frame, name)?,
            Instruction::InitInlined { name } => self.init_inlined(frame, name)?,
            Instruction::InitMethod { object, member } => self.init_method(frame, object, member)?,
            Instruction::InitStaticMethod { class, member } => self.init_static_method(frame, class, member)?,
            Instruction::InitNew { dst, class } => self.init_new(frame, dst, class)?,
            Instruction::SendResult { value, name } => self.send_result(frame, value, name)?,
            Instruction::JumpIfByValue { name, to } => self.jump_if_by_value(frame, name, to),
            Instruction::SendPlace { place, name } => self.send_place(frame, place, name)?,
            Instruction::SendUnpack { values } => self.send_unpack(frame, values)?,
            Instruction::MakeCallable { dst } => self.make_callable(frame, dst)?,
            Instruction::InitCallable { callable } => self.init_callable(frame, callable)?,
            Instruction::SendValue { value, name } => self.send_value(frame, value, name)?,
            Instruction::SendVariable { variable, name } => self.send_variable(frame, variable, name)?,
            Instruction::Call { dst } => return self.call(frame, dst),
            Instruction::MakePartial { dst, ref arguments } => self.make_partial(frame, dst, arguments)?,
            Instruction::ParentHook { dst, property, hook } => self.parent_hook(frame, dst, property, hook)?,

            Instruction::JumpIfPassed { parameter, to } => self.jump_if_passed(frame, parameter, to),
            Instruction::SetDefault { parameter, value } => self.set_default(frame, parameter, value)?,
            Instruction::Return { value } => return self.return_value(frame, value, true),
            Instruction::VerifyReturn { value } => self.verify_return(frame, value)?,
            Instruction::ReturnNone { value } => {
                // What a by-reference function returns without a value is no
                // variable either, but the caller still gets a reference.
                let by_ref = frame.function.as_ref().is_some_and(|f| f.decl.returns_ref && !f.decl.is_generator);
                if by_ref {
                    self.notice("Only variable references should be returned by reference")?;
                }
                return self.return_value(frame, value, false).map(|next| match next {
                    Next::Leave(value, None) if by_ref => Next::Leave(value.clone(), Some(value.cell())),
                    next => next,
                });
            }
            Instruction::ReturnReference { place } => return self.return_by_reference(frame, place),
            Instruction::MakeReference { dst, place } => self.make_reference_register(frame, dst, place)?,
            Instruction::DeclareFunction { index } => self.declare_compiled(frame, index)?,
            Instruction::MakeClosure { dst, function, ref captures } => {
                self.make_closure_instruction(frame, dst, function, captures)?
            }
            Instruction::Fail { message } => return Err(self.fail(frame, message)),
            Instruction::Raise { message } => {
                let message = frame.code.constants[message as usize].clone();
                return Err(self.error(String::from_utf8_lossy(&self.to_string(&message)?).into_owned()));
            }
            Instruction::Throw { value } => self.throw(frame, value)?,
            Instruction::CallFinally { state, to } => self.call_finally(frame, state, to),
            Instruction::EndFinally { state } => self.end_finally(frame, state)?,
            Instruction::DeclareClass { index } => self.declare_compiled_class(frame, index)?,
            Instruction::DeclareConstant { name, value, attributes } => {
                self.declare_constant_to(frame, name, value, attributes)?
            }
            Instruction::Instanceof { dst, value, class } => self.instance_of_operand(frame, dst, value, class)?,
            Instruction::Clone { dst, object, with } => self.clone_instruction(frame, dst, object, with)?,
            Instruction::BeginSilence { saved } => self.begin_silence(frame, saved),
            Instruction::EndSilence { saved } => self.end_silence(frame, saved),

            Instruction::Echo { value } => self.echo_value(frame, value)?,
            Instruction::Tick { every } => crate::ext::standard::ticks::tick(self, every)?,
        }
        Ok(Next::Continue)
    }

    fn jump(&self, frame: &mut Frame, to: u32) -> Result<()> {
        // A loop goes round through here.
        if (to as usize) < frame.position {
            self.check_memory_now_and_then()?;
            self.deliver_signals()?;
            if self.aborted.get() {
                return Err(crate::control::Unwind::Exit);
            }
        }
        frame.position = to as usize;
        Ok(())
    }

    fn jump_if(&self, frame: &mut Frame, condition: Register, when: bool, to: u32) -> Result<()> {
        let value = self.read(frame, condition)?;
        if self.truthy(&value)? == when {
            self.jump(frame, to)?;
        }
        Ok(())
    }

    fn jump_if_true_keep(&self, frame: &mut Frame, value: Register, to: u32) -> Result<()> {
        if self.truthy(&self.peek(frame, value)?)? {
            self.jump(frame, to)?;
        }
        Ok(())
    }

    fn jump_if_null(&self, frame: &mut Frame, value: Register, to: u32) -> Result<()> {
        if self.peek(frame, value)?.is_null() {
            self.jump(frame, to)?;
        }
        Ok(())
    }

    /// `zend_ast_evaluate` of a property: only an enum's can be read in a
    /// constant expression. Another value warns when it is read.
    fn require_enum(&self, frame: &mut Frame, object: Register) -> Result<()> {
        if let Value::Object(object) = self.peek(frame, object)?
            && self.class_of(&object).kind != blitz_syntax::ast::ClassKind::Enum
        {
            return Err(self.error("Fetching properties on non-enums in constant expressions is not allowed"));
        }
        Ok(())
    }

    /// `zend_ast_evaluate` of an element: reading one of an object would run
    /// the script's code.
    fn require_no_object(&self, frame: &mut Frame, value: Register) -> Result<()> {
        if matches!(self.peek(frame, value)?, Value::Object(_)) {
            return Err(self.error("Cannot use [] on objects in constant expression"));
        }
        Ok(())
    }

    /// `zend_ast_add_unpacked_element`: a constant expression unpacks arrays.
    fn require_array(&self, frame: &mut Frame, value: Register) -> Result<()> {
        if !matches!(self.peek(frame, value)?, Value::Array(_)) {
            return Err(self.error("Only arrays can be unpacked in constant expression"));
        }
        Ok(())
    }

    fn jump_if_not_null(&self, frame: &mut Frame, value: Register, to: u32) -> Result<()> {
        if !self.peek(frame, value)?.is_null() {
            self.jump(frame, to)?;
        }
        Ok(())
    }
}

//! Calls and returns. Frames are made in one place (`new_frame`), built-ins
//! are called in one place (`call`), and `call_function_by_ref` is how
//! a built-in calls back.

use crate::ext::standard::file::http::ResponseHeaderVariable;
use super::Next;
use super::frame::{Frame, PendingCall, Temporary, Variable, index};
use crate::builtin::{Builtin, Code};
use crate::call::partial::{Origin, PartialArgument};
use crate::compile::literal::literal_type;
use crate::call::callable::Target;
use crate::call::closure::{ClosureCode, ClosureData};
use crate::call::{Context, Function, Passed, PassedValue, visibility_word};
use crate::class::MethodBody;
use super::code::CompiledCode;
use crate::compile::attributes::has_sensitive_parameters;
use crate::control::Result;
use crate::exceptions::is_prelude_step;
use crate::interp::{Interp, PRELUDE_FILE, StackEntry};
use blitz_compiler::bytecode::{self, Capture, ClassOperand, Register};
use blitz_runtime::object::mangle;
use blitz_runtime::{Array, Cell, Key, Object, Slot, Str, Value};
use blitz_syntax::ast::{ExprKind, Modifiers, Span};
use std::rc::Rc;

/// The closures of `name(...)`, by the function they call.
#[derive(Default)]
struct SharedClosures(std::cell::RefCell<std::collections::HashMap<usize, Value>>);

impl Interp {
    pub(super) fn init_function(&self, frame: &mut Frame, name: u32) -> Result<()> {
        let target = self.named_function(&frame.code.names[name as usize])?;
        frame.calls.push(PendingCall::new(target));
        Ok(())
    }

    pub(super) fn init_inlined(&self, frame: &mut Frame, name: u32) -> Result<()> {
        self.init_function(frame, name)?;
        frame.calls.last_mut().expect("the call just prepared").inlined = true;
        Ok(())
    }

    pub(super) fn init_callable(&self, frame: &mut Frame, callable: Register) -> Result<()> {
        let callable = self.read(frame, callable)?;
        let target = self.require_callable(&callable)?;
        if let Target::Builtin(builtin) = &target {
            self.refuse_dynamic_call(&builtin.name)?;
        }
        // `$f()` naming a class is a static call, which `__call` does not
        // take (a callback given to a function does reach it).
        let by_class_name = match &callable {
            Value::String(_) => true,
            Value::Array(array) => matches!(array.get(&0.into()), Some(Value::String(_))),
            _ => false,
        };
        if by_class_name
            && let Target::Magic { method, name, this: Some(_), static_class, .. } = &target
            && method.name.eq_ignore_ascii_case(b"__call")
        {
            return Err(self.error(format!(
                "Non-static method {}::{}() cannot be called statically",
                self.class(*static_class).name_str(),
                String::from_utf8_lossy(name)
            )));
        }
        frame.calls.push(PendingCall::new(target));
        Ok(())
    }

    fn method_name(&self, frame: &mut Frame, member: Register) -> Result<Str> {
        match self.read(frame, member)? {
            Value::String(name) => Ok(name),
            _ => Err(self.error("Method name must be a string")),
        }
    }

    pub(super) fn init_method(&self, frame: &mut Frame, object: Register, member: Register) -> Result<()> {
        let object = self.read(frame, object)?;
        let name = self.method_name(frame, member)?;
        let Value::Object(object) = object else {
            return Err(self.error(format!(
                "Call to a member function {}() on {}",
                String::from_utf8_lossy(&name),
                object.type_name()
            )));
        };
        let target = self.method_target(self.frame_classes().0, object, &name)?;
        let invoked = matches!(target, Target::Closure(_)) && name.eq_ignore_ascii_case(b"__invoke");
        frame.calls.push(PendingCall { invoked, ..PendingCall::new(target) });
        Ok(())
    }

    pub(super) fn init_static_method(&self, frame: &mut Frame, class: ClassOperand, member: Register) -> Result<()> {
        let (class, forwards) = self.class_of_operand(frame, class)?;
        let name = self.method_name(frame, member)?;
        let this = self.calling_scope().1;
        let target = self.static_method(self.frame_classes(), this, class, forwards, name)?;
        frame.calls.push(PendingCall::new(target));
        Ok(())
    }

    pub(super) fn init_new(&self, frame: &mut Frame, dst: Register, class: ClassOperand) -> Result<()> {
        let (class, _) = self.class_of_operand(frame, class)?;
        let object = self.instantiate(&class)?;
        let scope = self.frame_classes().0;
        let target = match class.method(b"__construct").cloned() {
            Some(method) if !self.method_visible(&method, scope) => {
                object.disable_destructor();
                return Err(self.error(format!(
                    "Call to {} {}::__construct() from {}",
                    visibility_word(method.visibility),
                    self.class(method.class_id).name_str(),
                    self.scope_words(scope)
                )));
            }
            Some(method) => Some(Target::Method { method, this: Some(object.clone()), static_class: class.id }),
            None => None,
        };
        self.store(frame, dst, Value::Object(object.clone()));
        frame.calls.push(PendingCall { target, arguments: Vec::new(), constructing: Some(object), inlined: false, invoked: false });
        Ok(())
    }

    /// The name of a named argument, the position the argument takes, and
    /// whether the parameter there takes a reference.
    fn argument_place(&self, frame: &Frame, name: Option<u32>) -> (Option<Str>, usize, bool) {
        let name = name.map(|i| match &frame.code.constants[i as usize] {
            Value::String(name) => name.clone(),
            _ => Str::default(),
        });
        let call = frame.calls.last().expect("a call being prepared");
        let position = call.arguments.len();
        let by_ref = call.target.as_ref().is_some_and(|t| t.by_ref_parameter(position, name.as_ref().map(|n| n.as_slice())));
        (name, position, by_ref)
    }

    fn push_argument(&self, frame: &mut Frame, name: Option<Str>, value: PassedValue) {
        frame.calls.last_mut().expect("a call being prepared").arguments.push(Passed { name, value });
    }

    pub(super) fn send_value(&self, frame: &mut Frame, value: Register, name: Option<u32>) -> Result<()> {
        let value = self.read(frame, value)?;
        let (name, position, by_ref) = self.argument_place(frame, name);
        if by_ref && !prefers_reference(frame) && let Some(target) = frame.calls.last().and_then(|c| c.target.as_ref()) {
            // A named argument has its parameter's number.
            let (position, parameter) = match &name {
                Some(name) => {
                    let name = String::from_utf8_lossy(name).into_owned();
                    let at = (0..=u8::MAX as usize).find(|&i| self.describe_parameter(target, i) == name);
                    (at.unwrap_or(position), name)
                }
                None => (position, self.describe_parameter(target, position)),
            };
            let parameter = match parameter.is_empty() {
                true => parameter,
                false => format!(" (${parameter})"),
            };
            return Err(self.error(format!(
                "{}(): Argument #{}{parameter} could not be passed by reference",
                self.describe_target(target),
                position + 1
            )));
        }
        self.push_argument(frame, name, PassedValue::Value(value));
        Ok(())
    }

    /// The result of a call or an assignment.
    pub(super) fn send_result(&self, frame: &mut Frame, value: Register, name: Option<u32>) -> Result<()> {
        let returned = match value {
            Register::Temporary(i) => match &frame.temporaries[i as usize] {
                Temporary::Reference(cell) => Some(cell.clone()),
                _ => None,
            },
            Register::Variable(_) => None,
        };
        let value = self.read(frame, value)?;
        let (name, _, by_ref) = self.argument_place(frame, name);
        if by_ref && let Some(cell) = returned {
            self.push_argument(frame, name, PassedValue::Ref(cell));
        } else if by_ref && !prefers_reference(frame) {
            self.notice("Only variables should be passed by reference")?;
            self.push_argument(frame, name, PassedValue::Ref(value.cell()));
        } else {
            self.push_argument(frame, name, PassedValue::Value(value));
        }
        Ok(())
    }

    pub(super) fn send_variable(&self, frame: &mut Frame, variable: Register, name: Option<u32>) -> Result<()> {
        let (name, _, by_ref) = self.argument_place(frame, name);
        let value = match by_ref {
            true => PassedValue::Ref(self.reference(frame, index(variable))),
            false => PassedValue::Value(self.read(frame, variable)?),
        };
        self.push_argument(frame, name, value);
        Ok(())
    }

    pub(super) fn jump_if_by_value(&self, frame: &mut Frame, name: Option<u32>, to: u32) {
        if !self.argument_place(frame, name).2 {
            frame.position = to as usize;
        }
    }

    pub(super) fn send_place(&self, frame: &mut Frame, place: Register, name: Option<u32>) -> Result<()> {
        let cell = self.reference_of(frame, place)?;
        let (name, _, _) = self.argument_place(frame, name);
        self.push_argument(frame, name, PassedValue::Ref(cell));
        Ok(())
    }

    /// `...$values`: string keys name parameters.
    pub(super) fn send_unpack(&self, frame: &mut Frame, values: Register) -> Result<()> {
        if self.send_unpacked_elements(frame, values)? {
            return Ok(());
        }
        let pairs: Vec<(Value, Value)> = match self.read(frame, values)? {
            Value::Array(a) => return self.send_array(frame, &a),
            Value::Object(o) if self.instance_of_name(o.class_id(), b"Traversable") => self.iterate_all(&o)?,
            other => {
                let message = format!("Only arrays and Traversables can be unpacked, {} given", other.type_name());
                return Err(self.type_error(message));
            }
        };
        let mut named = false;
        for (key, value) in pairs {
            // A numeric string key counts as the position it names.
            let key = match key {
                Value::String(text) => match Key::from_bytes(&text) {
                    Key::Int(position) => Value::Int(position),
                    Key::Str(_) => Value::String(text),
                },
                other => other,
            };
            let name = match key {
                Value::String(name) => {
                    named = true;
                    Some(name)
                }
                Value::Int(_) if named => {
                    return Err(self.error("Cannot use positional argument after named argument during unpacking"));
                }
                Value::Int(_) => None,
                _ => return Err(self.error("Keys must be of type int|string during argument unpacking")),
            };
            self.check_unpacked_by_reference(frame, name.as_deref().map(Vec::as_slice))?;
            self.push_argument(frame, name, PassedValue::Value(value));
        }
        Ok(())
    }

    /// What an iterator gives has no storage a parameter could refer to.
    fn check_unpacked_by_reference(&self, frame: &Frame, name: Option<&[u8]>) -> Result<()> {
        let call = frame.calls.last().expect("a call being prepared");
        let next = call.arguments.len();
        let position = name.zip(call.target.as_ref()).and_then(|(n, t)| t.parameter_position(n)).unwrap_or(next);
        match &call.target {
            Some(target) if target.by_ref_parameter(position, name) && !prefers_reference(frame) => {
                self.warning(format!(
                    "Cannot pass by-reference argument {} of {}() by unpacking a Traversable, passing by-value instead",
                    position + 1,
                    self.describe_target(target)
                ))
            }
            _ => Ok(()),
        }
    }

    /// An element that is a reference stays one for a by-reference parameter.
    fn send_array(&self, frame: &mut Frame, array: &Array) -> Result<()> {
        let mut named = false;
        for (key, slot) in array.iter() {
            let name = match key {
                Key::Str(name) => {
                    named = true;
                    Some(name.clone())
                }
                Key::Int(_) if named => {
                    return Err(self.error("Cannot use positional argument after named argument during unpacking"));
                }
                Key::Int(_) => None,
            };
            let value = match slot {
                Slot::Ref(cell) if self.takes_by_reference(frame, name.as_ref()) => PassedValue::Ref(cell.clone()),
                _ => PassedValue::Value(slot.get()),
            };
            self.push_argument(frame, name, value);
        }
        Ok(())
    }

    /// Whether the call being prepared takes its next argument by reference.
    fn takes_by_reference(&self, frame: &Frame, name: Option<&Str>) -> bool {
        let call = frame.calls.last().expect("a call being prepared");
        let position = call.arguments.len();
        call.target.as_ref().is_some_and(|t| t.by_ref_parameter(position, name.map(|n| n.as_slice())))
    }

    /// Spreading a variable with an array into by-reference parameters refers
    /// to its elements.
    fn send_unpacked_elements(&self, frame: &mut Frame, values: Register) -> Result<bool> {
        let Register::Variable(i) = values else {
            return Ok(false);
        };
        let call = frame.calls.last().expect("a call being prepared");
        let start = call.arguments.len();
        let wants_references = call.target.as_ref().is_some_and(|t| (0..16).any(|n| t.by_ref_parameter(start + n, None)));
        if !wants_references || !matches!(self.quietly(frame, i as usize), Value::Array(_)) {
            return Ok(false);
        }
        let cell = self.reference(frame, i as usize);
        let mut value = cell.borrow_mut();
        let Value::Array(array) = &mut *value else {
            return Ok(false);
        };
        let call = frame.calls.last_mut().expect("a call being prepared");
        for (key, slot) in Rc::make_mut(array).iter_mut() {
            let position = call.arguments.len();
            let name = match key {
                Key::Str(name) => Some(name.clone()),
                Key::Int(_) => None,
            };
            let by_ref =
                call.target.as_ref().is_some_and(|t| t.by_ref_parameter(position, name.as_ref().map(|n| n.as_slice())));
            let value = if by_ref { PassedValue::Ref(slot.make_ref()) } else { PassedValue::Value(slot.get()) };
            call.arguments.push(Passed { name, value });
        }
        Ok(true)
    }

    pub(super) fn make_callable(&self, frame: &mut Frame, dst: Register) -> Result<()> {
        let call = frame.calls.pop().expect("a call being prepared");
        // `name(...)` gives one closure of a function, wherever it is written.
        let named = matches!(
            frame.code.instructions.get(frame.position.wrapping_sub(2)),
            Some(blitz_compiler::bytecode::Instruction::InitFunction { .. } | blitz_compiler::bytecode::Instruction::InitInlined { .. })
        );
        let value = match call.target {
            Some(Target::Function(function)) if named => {
                self.shared_closure(Rc::as_ptr(&function) as usize, Target::Function(function))?
            }
            Some(Target::Builtin(function)) if named => {
                self.shared_closure(Rc::as_ptr(&function) as usize, Target::Builtin(function))?
            }
            Some(mut target) => {
                if let Target::Magic { variadic, .. } = &mut target {
                    *variadic = true;
                }
                self.closure_from_target(target)?
            }
            None => Value::Null,
        };
        self.store(frame, dst, value);
        Ok(())
    }

    fn shared_closure(&self, function: usize, target: Target) -> Result<Value> {
        let shared = self.state::<SharedClosures>();
        if let Some(closure) = shared.0.borrow().get(&function) {
            return Ok(closure.clone());
        }
        let closure = self.closure_from_target(target)?;
        shared.0.borrow_mut().insert(function, closure.clone());
        Ok(closure)
    }

    pub(super) fn make_partial(&self, frame: &mut Frame, dst: Register, written: &[bytecode::PartialArgument]) -> Result<()> {
        use bytecode::PartialArgument as Written;
        let call = frame.calls.pop().expect("a call being prepared");
        let mut arguments = Vec::new();
        let by_ref = |position, name: Option<&[u8]>| {
            call.target.as_ref().is_some_and(|target| target.by_ref_parameter(position, name))
        };
        let burned = self.burns_constant_arguments();
        for argument in written {
            arguments.push(match *argument {
                Written::Literal(value) => match burned {
                    true => PartialArgument::Constant(self.read(frame, value)?),
                    false => PartialArgument::Positional(self.read(frame, value)?),
                },
                Written::NamedLiteral { name, value } => {
                    let name = constant_name(frame, name).to_vec();
                    match burned {
                        true => PartialArgument::NamedConstant(name, self.read(frame, value)?),
                        false => PartialArgument::Named(name, self.read(frame, value)?),
                    }
                }
                Written::Positional(value) => PartialArgument::Positional(self.read(frame, value)?),
                Written::Variable(variable) if by_ref(arguments.len(), None) => {
                    PartialArgument::Reference(self.reference(frame, index(variable)))
                }
                Written::Variable(variable) => PartialArgument::Positional(self.read(frame, variable)?),
                Written::NamedVariable { name, variable } => {
                    let name = constant_name(frame, name).to_vec();
                    match by_ref(arguments.len(), Some(&name)) {
                        true => PartialArgument::NamedReference(name, self.reference(frame, index(variable))),
                        false => PartialArgument::Named(name, self.read(frame, variable)?),
                    }
                }
                Written::Placeholder => PartialArgument::Placeholder,
                Written::Variadic => PartialArgument::Variadic,
                Written::Named { name, value } => {
                    PartialArgument::Named(constant_name(frame, name).to_vec(), self.read(frame, value)?)
                }
                Written::NamedPlaceholder(name) => {
                    PartialArgument::NamedPlaceholder(constant_name(frame, name).to_vec())
                }
                Written::Unpack(value) => PartialArgument::Unpack(self.read(frame, value)?),
            });
        }
        let Some(target) = call.target else {
            if let Some(object) = &call.constructing {
                object.disable_destructor();
            }
            return Err(self.error("Cannot use partial application on a constructor"));
        };
        if let Some(object) = &call.constructing {
            object.disable_destructor();
            return Err(self.error("Cannot use partial application on a constructor"));
        }
        let (class, _) = self.frame_classes();
        let origin = Origin {
            place: self.place_of_closure(frame.function.as_deref(), class, &self.file.borrow()),
            file: self.file.borrow().clone(),
            strict: frame.unit.strict_types,
            namespace: Rc::new(frame.code.namespace.clone()),
            method: call.invoked,
            class,
        };
        let span = Span { line: self.line.get(), ..Span::default() };
        let closure = self.partial_application(origin, target, arguments, span)?;
        self.store(frame, dst, closure);
        Ok(())
    }

    pub(super) fn parent_hook(&self, frame: &mut Frame, dst: Register, property: u32, hook: u32) -> Result<()> {
        let call = frame.calls.pop().expect("a call being prepared");
        let scope = self.frame_classes().0.map(|id| self.class(id));
        let Some(parent) = scope.and_then(|c| c.parent.clone()) else {
            return Err(self.error("Cannot use \"parent\" when current class scope has no parent"));
        };
        let this = self.calling_scope().1;
        let name = constant_name(frame, property);
        let hook = constant_name(frame, hook);
        let value = self.run_parent_hook(&parent, this, &name, &hook, call.arguments)?;
        self.store(frame, dst, value.unwrap_or_default());
        Ok(())
    }

    pub(super) fn call(&self, frame: &mut Frame, dst: Option<Register>) -> Result<Next> {
        let PendingCall { target, arguments, constructing, inlined, .. } = frame.calls.pop().expect("a call being prepared");
        let Some(target) = target else {
            // A class without a constructor takes any arguments but named ones.
            if let Some(name) = arguments.iter().find_map(|a| a.name.as_ref()) {
                return Err(self.error(format!("Unknown named parameter ${}", String::from_utf8_lossy(name))));
            }
            return Ok(Next::Continue);
        };
        if let Some((function, context)) = self.code_target(&target) {
            self.check_deprecated_function(&function)?;
            if dst.is_none() && constructing.is_none() {
                self.check_discarded(&function, None)?;
            }
            let code = self.code_of(&function)?;
            let mut callee = match self.new_frame(function, code, context, arguments) {
                Ok(callee) => callee,
                Err(unwind) => {
                    if let Some(object) = constructing {
                        object.disable_destructor();
                    }
                    return Err(unwind);
                }
            };
            if callee.function.as_ref().is_some_and(|f| f.decl.is_generator) {
                let generator = self.suspend_new(callee)?;
                if let Some(dst) = dst {
                    self.store(frame, dst, generator);
                }
                return Ok(Next::Continue);
            }
            callee.destination = dst;
            callee.constructing = constructing;
            return Ok(Next::Enter(Box::new(callee)));
        }
        if dst.is_none() {
            self.check_discarded_target(&target)?;
        }
        self.inline_next.set(inlined);
        self.discard_next.set(dst.is_none());
        let result = match &target {
            Target::Builtin(builtin) if matches!(builtin.code, Code::WithFrame(_)) => {
                self.call_with_variables(frame, builtin, arguments).map(|value| (value, None))
            }
            Target::Method { method, .. } if matches!(&method.body, MethodBody::Native(b) if b.name == "Closure::getCurrent") => match &frame.closure {
                // `zend_closures.c`: the closure whose code asks.
                Some(closure) => Ok((Value::Object(closure.clone()), None)),
                None => Err(self.error("Current function is not a closure")),
            },
            _ => self.call_target_by_ref(&target, arguments),
        };
        // A half-built object is not destructed.
        if let Some(object) = constructing
            && result.is_err()
        {
            object.disable_destructor();
        }
        self.set_response_header(frame);
        let (value, cell) = result?;
        if let Some(dst) = dst {
            match cell {
                Some(cell) => self.hold(frame, dst, Temporary::Reference(cell)),
                None => self.store(frame, dst, value),
            }
        }
        Ok(Next::Continue)
    }

    /// For a target that is PHP code: what a frame for it needs.
    fn code_target(&self, target: &Target) -> Option<(Rc<Function>, Context)> {
        let (function, context) = match target {
            Target::Function(function) => (function.clone(), Context::default()),
            Target::Method { method, this, static_class } => {
                let MethodBody::Code(function) = &method.body else {
                    return None;
                };
                let context = Context {
                    this: this.clone().filter(|_| !method.is_static),
                    class: function.class.or(Some(method.class_id)),
                    static_class: Some(*static_class),
                    bound: Vec::new(),
            closure: None,
                };
                (function.clone(), context)
            }
            Target::Closure(object) => {
                let closure = object.internal::<ClosureData>()?;
                let ClosureCode::Code(function) = &closure.code else {
                    return None;
                };
                // A by-value variable starts from the captured value on every
                // call; a reference is shared.
                let bound = closure
                    .bound
                    .iter()
                    .map(|(name, slot)| {
                        let cell = match slot {
                            Slot::Ref(cell) => cell.clone(),
                            Slot::Value(value) => value.clone().cell(),
                        };
                        (name.clone(), cell)
                    })
                    .collect();
                let context = Context {
                    this: closure.this.clone(),
                    class: closure.scope,
                    static_class: closure.static_class,
                    bound,
                    closure: Some(object.clone()),
                };
                (function.clone(), context)
            }
            _ => return None,
        };
        Some((function, context))
    }

    /// The `http` wrapper writes `$http_response_header` where it was called
    /// from.
    fn set_response_header(&self, frame: &mut Frame) {
        let state = self.state::<ResponseHeaderVariable>();
        if !state.waiting.get() {
            return;
        }
        let Some(lines) = state.take() else { return };
        let found = frame.code.variables.iter().position(|name| name.as_slice() == b"http_response_header");
        if let Some(i) = found {
            let cell = self.reference(frame, i);
            drop(cell.replace(lines));
        }
    }

    /// `compact`, `extract` and their kind work on the caller's variables.
    fn call_with_variables(&self, frame: &mut Frame, builtin: &Rc<Builtin>, arguments: Vec<Passed>) -> Result<Value> {
        let file = self.file.borrow().clone();
        let mut view = crate::frame::Frame::new(file, frame.unit.strict_types);
        view.function = frame.function.clone();
        (view.class, view.static_class) = self.frame_classes();
        view.this = self.calling_scope().1;
        view.args = frame.arguments.clone();
        if self.is_global_scope(frame) || builtin.name == "extract" {
            view.vars = self.scope_table(frame);
        } else {
            for (name, cell) in frame.vars.borrow().iter() {
                view.bind(name, cell.clone());
            }
            for i in 0..frame.variables.len() {
                if !matches!(self.quietly(frame, i), Value::Uninit) {
                    let cell = self.reference(frame, i);
                    view.bind(&frame.code.variables[i], cell);
                }
            }
        }
        let vars = view.vars.clone();
        let result = self.call_builtin_in(Some(&mut view), builtin, None, arguments);
        if builtin.name == "extract" {
            // `EXTR_REFS` gives names other storage.
            for i in 0..frame.variables.len() {
                let cell = vars.borrow().get(&frame.code.variables[i]).cloned();
                if let Some(cell) = cell {
                    frame.variables[i] = Variable::Reference(cell);
                }
            }
        }
        result
    }

    /// A call of a PHP function from outside the loop, with the storage it
    /// returned when it is declared `function &name()`.
    pub fn call_function_by_ref(
        &self,
        function: &Rc<Function>,
        context: Context,
        arguments: Vec<Passed>,
    ) -> Result<(Value, Option<Cell>)> {
        self.check_deprecated_function(function)?;
        self.call_unchecked(function, context, arguments)
    }

    /// The same without saying that the function is deprecated, for a caller
    /// that has said it under another name.
    pub(crate) fn call_unchecked(
        &self,
        function: &Rc<Function>,
        context: Context,
        arguments: Vec<Passed>,
    ) -> Result<(Value, Option<Cell>)> {
        let code = self.code_of(function)?;
        let frame = self.new_frame(function.clone(), code, context, arguments)?;
        if function.decl.is_generator {
            return Ok((self.suspend_new(frame)?, None));
        }
        self.run_frame(frame)
    }

    /// A call of a generator function makes the generator: the frame,
    /// parameters bound, is kept for later.
    fn suspend_new(&self, mut frame: Frame) -> Result<Value> {
        // The kept frame must not hold on to the caller's `$this`.
        let (outer, outer_scope) = (std::mem::take(&mut frame.outer), std::mem::take(&mut frame.outer_scope));
        let generator = self.frame_generator(Box::new(frame));
        let inner = self.scope.replace(outer_scope);
        drop(inner);
        self.stack.borrow_mut().pop();
        *self.file.borrow_mut() = outer.0;
        self.line.set(outer.1);
        generator
    }

    /// Whether the call about to be made comes from a built-in function, so
    /// that it has no line of the script. The private steps of a method that
    /// is no frame are part of that method.
    fn called_by_built_in(&self) -> bool {
        let stack = self.stack.borrow();
        let caller = stack.iter().rev().find(|e| !(e.internal && is_prelude_step(e)));
        if caller.is_some_and(|e| e.inlined) {
            return false;
        }
        stack.last().map_or(self.shutting_down.get(), |e| e.internal && !e.inlined)
    }

    /// Makes the frame of a call and binds the arguments to the parameters.
    fn new_frame(
        &self,
        function: Rc<Function>,
        code: CompiledCode,
        context: Context,
        arguments: Vec<Passed>,
    ) -> Result<Frame> {
        self.check_stack()?;
        self.check_memory_now_and_then()?;
        self.deliver_signals()?;
        // A call made by a built-in function has no file of its own.
        // At shutdown it is PHP itself that calls the outermost function.
        let from_internal = self.called_by_built_in();
        let outer = (self.file.borrow().clone(), self.line.get());
        // Inside a method that is no frame, the call is the script's.
        // With no file there is none to find: PHP itself is calling.
        let site = if outer.0.is_empty() { outer.clone() } else { self.location() };
        let call_site = (!from_internal).then(|| site.clone());
        let built_in = function.file.as_slice() == PRELUDE_FILE;
        let class = context.class.map(|id| (self.class(id).name.clone(), context.this.is_none()));
        self.stack.borrow_mut().push(StackEntry {
            function: function.name.clone(),
            class,
            object: context.this.clone(),
            args: arguments.iter().filter(|a| a.name.is_none()).map(Passed::slot).collect(),
            named_args: Vec::new(),
            file: if from_internal { Rc::default() } else { site.0 },
            line: site.1,
            sensitive: None,
            secret: 0,
            internal: built_in,
            inlined: built_in && self.inline_next.replace(false),
        });
        *self.file.borrow_mut() = function.file.clone();
        self.line.set(function.decl.span.line);
        let scope = (context.class, context.this, context.static_class.or(context.class));
        let outer_scope = self.scope.replace(scope);
        let mut frame = Frame::new(code.function, code.unit);
        frame.function = Some(function);
        frame.call_site = call_site;
        frame.outer = outer;
        frame.outer_scope = outer_scope;
        frame.closure = context.closure;
        self.bind_superglobals(&mut frame);
        for (name, cell) in context.bound {
            if let Some(i) = frame.code.variables.iter().position(|v| *v == name) {
                frame.variables[i] = Variable::Reference(cell);
            }
        }
        match self.bind_arguments(&mut frame, arguments).and_then(|()| self.promote(&mut frame)) {
            Ok(()) => {
                self.share_parameters(&mut frame);
                self.trace_arguments(&frame)?;
                Ok(frame)
            }
            Err(unwind) => {
                let _ = self.leave(frame);
                Err(unwind)
            }
        }
    }

    /// PHP's traces show what a parameter holds when they are made, not what
    /// was passed: each given parameter shares its storage with the argument
    /// that traces keep.
    fn share_parameters(&self, frame: &mut Frame) {
        let function = frame.function.clone().expect("a function frame");
        let fixed = function.decl.parameters.iter().take_while(|p| !p.variadic);
        for (index, _) in fixed.enumerate().take(frame.arguments.len()) {
            if matches!(frame.variables[index], Variable::Value(Value::Uninit)) {
                continue;
            }
            frame.arguments[index] = Slot::Ref(self.reference(frame, index));
        }
    }

    /// What traces show for the call just entered: the arguments with the
    /// defaults a named argument jumped over, sensitive ones hidden.
    fn trace_arguments(&self, frame: &Frame) -> Result<()> {
        let function = frame.function.clone().expect("a function frame");
        let parameters = &function.decl.parameters;
        let arguments = frame.arguments.clone();
        let mut named = Vec::new();
        if let Some(last) = parameters.iter().position(|p| p.variadic)
            && let Value::Array(rest) = self.quietly(frame, last)
        {
            for (key, value) in rest.iter() {
                if let Key::Str(name) = key {
                    named.push((name.clone(), value.get()));
                }
            }
        }
        if let Some(entry) = self.stack.borrow_mut().last_mut() {
            entry.args = arguments;
            entry.named_args = named;
            entry.sensitive = has_sensitive_parameters(&function).then(|| function.clone());
        }
        Ok(())
    }

    pub(crate) fn sensitive_value(&self, value: Value) -> Result<Value> {
        let class = self.require_class(b"SensitiveParameterValue")?;
        let object = self.instantiate(&class)?;
        let key = mangle(b"value", Some(b"SensitiveParameterValue"));
        object.props.borrow_mut().set(Key::from_bytes(&key), value);
        Ok(Value::Object(object))
    }

    /// Ends a frame: its variables go, which may run destructors, and the
    /// caller's place is restored.
    pub(super) fn leave(&self, mut frame: Frame) -> Result<()> {
        self.drop_live(&mut frame, 0);
        let Frame { function, included, outer, outer_scope, variables, temporaries, vars, closure, .. } = frame;
        drop(temporaries);
        if function.is_none() && !included {
            // What a `return` inside a loop let go of goes while the script
            // is still running.
            return self.run_destructors();
        }
        let inner = self.scope.replace(outer_scope);
        drop(inner);
        drop(variables);
        drop(vars);
        drop(closure);
        // What the call's variables let go of is destroyed with the caller
        // as the running code.
        self.stack.borrow_mut().pop();
        *self.file.borrow_mut() = outer.0;
        self.line.set(outer.1);
        self.run_destructors()
    }

    fn bind_arguments(&self, frame: &mut Frame, arguments: Vec<Passed>) -> Result<()> {
        let function = frame.function.clone().expect("a function frame");
        let classes = self.frame_classes();
        let parameters = &function.decl.parameters;
        let fixed = parameters.iter().take_while(|p| !p.variadic).count();
        let variadic = parameters.get(fixed);
        let mut slots: Vec<Option<PassedValue>> = (0..fixed).map(|_| None).collect();
        let mut rest: Vec<(Option<Str>, PassedValue)> = Vec::new();
        let mut positional = 0;
        // Positional arguments before the first named one, and those that
        // follow one (from a second `...`) beyond the parameters.
        let mut leading = 0;
        let mut trailing = Vec::new();
        let mut named = false;
        for passed in arguments {
            match passed.name {
                None => {
                    if named {
                        // It goes after the last parameter filled so far.
                        positional = positional.max(slots.iter().rposition(Option::is_some).map_or(0, |i| i + 1));
                        if positional >= fixed {
                            trailing.push(passed.slot());
                        }
                    } else {
                        frame.arguments.push(passed.slot());
                        leading += 1;
                    }
                    if positional < fixed {
                        slots[positional] = Some(passed.value);
                    } else if variadic.is_some() {
                        rest.push((None, passed.value));
                    }
                    positional += 1;
                }
                Some(name) => {
                    named = true;
                    let shown = String::from_utf8_lossy(&name).into_owned();
                    match parameters[..fixed].iter().position(|p| p.name.name == *name) {
                        Some(i) if slots[i].is_some() => {
                            return Err(self.error(format!("Named parameter ${shown} overwrites previous argument")));
                        }
                        Some(i) => slots[i] = Some(passed.value),
                        None if variadic.is_some() => rest.push((Some(name), passed.value)),
                        None => return Err(self.error(format!("Unknown named parameter ${shown}"))),
                    }
                }
            }
        }

        // PHP's own methods take no more arguments than they declare.
        if positional > fixed
            && variadic.is_none()
            && function.file.as_slice() == PRELUDE_FILE
            && let Some(class) = classes.0
            && self.class(class).name.starts_with(b"Reflection")
        {
            let at_most = if parameters.iter().all(|p| p.default.is_none()) { "exactly" } else { "at most" };
            return Err(self.argument_count_error(format!(
                "{}() expects {at_most} {fixed} argument{}, {positional} given",
                self.function_display_name(&function, classes.0),
                if fixed == 1 { "" } else { "s" },
            )));
        }
        // PHP counts as required every parameter up to the last one without a
        // default.
        let required = parameters[..fixed].iter().rposition(|p| p.default.is_none()).map_or(0, |i| i + 1);
        frame.passed = slots.iter().map(Option::is_some).collect();
        // For `func_get_args()` the parameters a named argument jumped over
        // count as passed, with their defaults.
        if let Some(last) = slots.iter().rposition(Option::is_some)
            && named
        {
            for index in leading..=last {
                let value = match (&slots[index], &parameters[index].default) {
                    (Some(PassedValue::Value(value)), _) => Slot::Value(value.clone()),
                    (Some(PassedValue::Ref(cell)), _) => Slot::Ref(cell.clone()),
                    (None, Some(default)) => match self.evaluate_constant(default, classes.0) {
                        Ok(value) => Slot::Value(value),
                        // A constant that is not there is thrown by the
                        // instruction that gives the default, and the trace
                        // shows null.
                        Err(_) if matches!(default.kind, ExprKind::Constant(_)) => Slot::Value(Value::Null),
                        Err(e) => return Err(e),
                    },
                    (None, None) => break,
                };
                frame.arguments.push(value);
            }
        }
        frame.arguments.append(&mut trailing);
        // Internal methods count their arguments before they look at any.
        if function.file.as_slice() == PRELUDE_FILE && !named && positional < required {
            return Err(self.too_few_arguments(classes.0, &function, positional, positional, required, false, &frame.call_site));
        }
        for (index, (parameter, slot)) in parameters.iter().zip(slots).enumerate() {
            self.line.set(parameter.span.line);
            match slot {
                Some(PassedValue::Value(value)) => {
                    let value = self.coerce_parameter(classes, &function, parameter, index, value, &frame.call_site)?;
                    frame.variables[index] = Variable::Value(value);
                }
                Some(PassedValue::Ref(cell)) => {
                    if parameter.type_.is_some() {
                        let value = cell.borrow().clone();
                        let value = self.coerce_parameter(classes, &function, parameter, index, value, &frame.call_site)?;
                        *cell.borrow_mut() = value;
                    }
                    frame.variables[index] = Variable::Reference(cell);
                }
                // The instructions at the start of the body give the default.
                // Before a required parameter a literal default does not count.
                None if parameter.default.as_ref().is_some_and(|d| index >= required || named && literal_type(d).is_none()) => {}
                None => {
                    return Err(self.too_few_arguments(
                        classes.0,
                        &function,
                        index,
                        positional,
                        required,
                        named,
                        &frame.call_site,
                    ));
                }
            }
        }

        if let Some(parameter) = variadic {
            // Positional arguments are listed before named ones.
            rest.sort_by_key(|(name, _)| name.is_some());
            let mut array = Array::new();
            for (offset, (name, value)) in rest.into_iter().enumerate() {
                let slot = match value {
                    PassedValue::Ref(cell) => Slot::Ref(cell),
                    PassedValue::Value(value) => Slot::Value(self.coerce_parameter(
                        classes,
                        &function,
                        parameter,
                        fixed + offset,
                        value,
                        &frame.call_site,
                    )?),
                };
                match name {
                    Some(name) => array.set_slot(Key::from_str_value(&name), slot),
                    None => {
                        array.push_slot(slot);
                    }
                }
            }
            frame.variables[fixed] = Variable::Value(Value::array(array));
        }
        Ok(())
    }

    /// Constructor parameters declared with a visibility become properties.
    /// One that is left to its default is written with that instruction.
    fn promote(&self, frame: &mut Frame) -> Result<()> {
        let Some(this) = self.calling_scope().1 else {
            return Ok(());
        };
        let function = frame.function.clone().expect("a function frame");
        for (i, parameter) in function.decl.parameters.iter().enumerate() {
            let given = frame.passed.get(i) == Some(&true);
            if (parameter.modifiers != Modifiers::default() || parameter.hooks.is_some()) && given {
                self.promote_one(frame, &this, i)?;
            }
        }
        Ok(())
    }

    fn promote_one(&self, frame: &mut Frame, this: &Object, i: usize) -> Result<()> {
        let name = Rc::new(frame.code.variables[i].clone());
        // `&$parameter` makes the property and the argument one variable.
        if frame.function.as_ref().is_some_and(|f| f.decl.parameters[i].by_ref) {
            let cell = self.reference(frame, i);
            return self.bind_property(this, &name, cell);
        }
        let value = self.quietly(frame, i);
        self.write_property(this, &name, value)
    }

    pub(super) fn jump_if_passed(&self, frame: &mut Frame, parameter: u32, to: u32) {
        if frame.passed.get(parameter as usize) == Some(&true) {
            frame.position = to as usize;
        }
    }

    pub(super) fn set_default(&self, frame: &mut Frame, parameter: u32, value: Register) -> Result<()> {
        let value = self.read(frame, value)?;
        let function = frame.function.clone().expect("a function frame");
        let i = parameter as usize;
        let declared = &function.decl.parameters[i];
        let classes = self.frame_classes();
        let value = self.coerce_parameter(classes, &function, declared, i, value, &frame.call_site)?;
        self.store(frame, Register::Variable(parameter), value);
        if (declared.modifiers != Modifiers::default() || declared.hooks.is_some())
            && let Some(this) = self.calling_scope().1
        {
            self.promote_one(frame, &this, i)?;
        }
        Ok(())
    }

    pub(super) fn return_value(&self, frame: &mut Frame, value: Register, written: bool) -> Result<Next> {
        let value = self.read(frame, value)?;
        let value = self.typed_return(frame, value, written)?;
        Ok(Next::Leave(value, None))
    }

    pub(super) fn verify_return(&self, frame: &mut Frame, register: Register) -> Result<()> {
        let value = self.read(frame, register)?;
        let value = self.typed_return(frame, value, true)?;
        self.store(frame, register, value);
        Ok(())
    }

    /// The value as the function's declared return type takes it.
    fn typed_return(&self, frame: &Frame, value: Value, written: bool) -> Result<Value> {
        let Some(function) = frame.function.clone() else {
            return Ok(value);
        };
        match &function.decl.return_type {
            Some(type_) if !function.decl.is_generator => {
                self.check_return(self.frame_classes(), &function, type_, value, written)
            }
            _ => Ok(value),
        }
    }

    pub(super) fn return_by_reference(&self, frame: &mut Frame, place: Register) -> Result<Next> {
        let cell = match place {
            Register::Variable(i) => self.reference(frame, i as usize),
            Register::Temporary(i) => match &frame.temporaries[i as usize] {
                Temporary::Value(_) => {
                    // The type is verified before the return remarks on it.
                    let value = self.read(frame, place)?;
                    let value = self.typed_return(frame, value, true)?;
                    self.notice("Only variable references should be returned by reference")?;
                    return Ok(Next::Leave(value.clone(), Some(value.cell())));
                }
                _ => self.reference_of(frame, place)?,
            },
        };
        let mut value = cell.borrow().clone();
        if let Some(function) = frame.function.clone()
            && let Some(type_) = &function.decl.return_type
        {
            value = self.check_return(self.frame_classes(), &function, type_, value, true)?;
            *cell.borrow_mut() = value.clone();
        }
        Ok(Next::Leave(value, Some(cell)))
    }

    pub(super) fn make_reference_register(&self, frame: &mut Frame, dst: Register, place: Register) -> Result<()> {
        let temporary = match place {
            Register::Temporary(i) if matches!(frame.temporaries[i as usize], Temporary::Value(_)) => {
                Temporary::Value(self.read(frame, place)?)
            }
            Register::Temporary(_) => Temporary::Reference(self.reference_of(frame, place)?),
            Register::Variable(i) => Temporary::Reference(self.reference(frame, i as usize)),
        };
        self.hold(frame, dst, temporary);
        Ok(())
    }

    pub(super) fn make_closure_instruction(
        &self,
        frame: &mut Frame,
        dst: Register,
        function: u32,
        captures: &[Capture],
    ) -> Result<()> {
        let code = frame.unit.functions[function as usize].clone();
        let decl = code.decl.clone().expect("a closure has a declaration");
        let constant = decl.modifiers.is_static
            && captures.is_empty()
            && frame.function.is_some()
            && !code.instructions.iter().any(|i| matches!(i, blitz_compiler::bytecode::Instruction::BindStatic { .. }));
        let key = (Rc::as_ptr(&code) as usize, self.calling_scope().2);
        if constant && let Some((_, closure)) = self.static_closures.borrow().get(&key) {
            let closure = closure.clone();
            self.store(frame, dst, closure);
            return Ok(());
        }
        let mut bound = Vec::new();
        for capture in captures {
            let i = index(capture.variable);
            let slot = if capture.by_ref {
                Slot::Ref(self.reference(frame, i))
            } else if capture.written {
                Slot::Value(self.read(frame, capture.variable)?)
            } else {
                match self.quietly(frame, i) {
                    Value::Uninit => continue,
                    value => Slot::Value(value),
                }
            };
            bound.push((frame.code.variables[i].clone(), slot));
        }
        let (scope, this, called) = self.calling_scope();
        let file = self.file.borrow().clone();
        let namespace = Rc::new(code.namespace.clone());
        let closure = self.closure_function(
            frame.function.as_deref(),
            scope,
            &file,
            frame.unit.strict_types,
            namespace,
            &decl,
        );
        let value = self.make_closure(ClosureData {
            code: ClosureCode::Code(Rc::new(closure)),
            this: this.filter(|_| !decl.modifiers.is_static),
            scope,
            static_class: called,
            bound,
        })?;
        if constant {
            self.static_closures.borrow_mut().insert(key, (code.clone(), value.clone()));
        }
        self.store(frame, dst, value);
        Ok(())
    }

    pub(super) fn declare_compiled(&self, frame: &mut Frame, function: u32) -> Result<()> {
        let decl = frame.unit.functions[function as usize].decl.clone().expect("a declared function");
        let file = self.file.borrow().clone();
        self.declare_function(&decl, &file, frame.unit.strict_types, false)
    }
}

fn constant_name(frame: &Frame, index: u32) -> Str {
    match &frame.code.constants[index as usize] {
        Value::String(name) => name.clone(),
        _ => Str::default(),
    }
}

fn prefers_reference(frame: &Frame) -> bool {
    matches!(frame.calls.last().and_then(|c| c.target.as_ref()), Some(Target::Builtin(b)) if b.prefers_reference())
}

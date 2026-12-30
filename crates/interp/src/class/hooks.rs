//! `parent::$name::get()` and `parent::$name::set($value)`: a property hook
//! calling the hook it overrides.

use crate::call::{Context, Passed};
use crate::class::Class;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Key, Object, Value};

impl Interp {
    /// Calls the parent's hook, or reads or writes its plain storage.
    pub fn run_parent_hook(
        &self,
        parent_class: &Class,
        this: Option<Object>,
        name: &[u8],
        hook: &[u8],
        arguments: Vec<Passed>,
    ) -> Result<Option<Value>> {
        let Some(info) = parent_class.properties.get(name).cloned() else {
            return Err(self.error(format!(
                "Undefined property {}::${}",
                parent_class.name_str(),
                String::from_utf8_lossy(name)
            )));
        };
        let Some(this) = this else {
            return Ok(None);
        };
        if info.visibility == blitz_syntax::ast::Visibility::Private {
            return Err(self.error(format!(
                "Cannot access private property {}::${}",
                parent_class.name_str(),
                String::from_utf8_lossy(name)
            )));
        }
        let is_set = hook == b"set";
        let function = if is_set { info.set_hook.clone() } else { info.get_hook.clone() };
        if let Some(function) = function {
            let written_in = function.class.filter(|&id| self.class(id).kind != blitz_syntax::ast::ClassKind::Trait);
            let context = Context {
                this: Some(this.clone()),
                class: Some(written_in.unwrap_or(info.class_id)),
                static_class: Some(this.class_id()),
                bound: Vec::new(),
            closure: None,
            };
            let stores = is_set && function.decl.arrow_body;
            let result = self.call_function_by_ref(&function, context, arguments)?.0;
            if stores {
                self.store_backing(&this, &Key::Str(info.key.clone()), result)?;
                return Ok(Some(Value::Null));
            }
            return Ok(Some(result));
        }
        // Without a hook, the parent's property is its plain storage, with
        // the parameters of a hook that only stores.
        let expected = usize::from(is_set);
        if let Some(named) = arguments.iter().find_map(|a| a.name.as_ref())
            && !(is_set && named.as_slice() == b"value")
        {
            return Err(self.error(format!("Unknown named parameter ${}", String::from_utf8_lossy(named))));
        }
        if arguments.len() != expected {
            let property = format!("{}::${}", parent_class.name_str(), String::from_utf8_lossy(name));
            return Err(self.argument_count_error(format!(
                "{property}::{}() expects exactly {expected} argument{}, {} given",
                String::from_utf8_lossy(hook),
                if is_set { "" } else { "s" },
                arguments.len()
            )));
        }
        let key = Key::Str(info.key.clone());
        let this = match this.is_lazy_property(&key) {
            true => self.lazy_target(&this)?,
            false => this,
        };
        if is_set {
            let value = self.typed_value(&info, arguments.first().map(Passed::get).unwrap_or_default())?;
            this.props.borrow_mut().set(key, value.clone());
            return Ok(Some(value));
        }
        let value = this.props.borrow().get(&key);
        if matches!(value, None | Some(Value::Uninit)) && info.type_.is_some() {
            return Err(self.error(format!(
                "Typed property {}::${} must not be accessed before initialization",
                self.class_of(&this).name_str(),
                String::from_utf8_lossy(name)
            )));
        }
        Ok(Some(value.unwrap_or_default()))
    }
}

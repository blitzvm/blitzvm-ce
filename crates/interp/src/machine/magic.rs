//! The magic constants that depend on what is running.

use super::frame::Frame;
use crate::interp::Interp;
use blitz_compiler::bytecode::Register;
use blitz_runtime::Value;
use blitz_syntax::ast::MagicConstant;
use std::rc::Rc;

impl Interp {
    pub(super) fn magic_constant_instruction(&self, frame: &mut Frame, dst: Register, which: MagicConstant) {
        let value = self.magic_value(frame, which);
        self.store(frame, dst, value);
    }

    fn magic_value(&self, frame: &Frame, which: MagicConstant) -> Value {
        let class = self.frame_classes().0.map(|c| self.class(c));
        let function = frame.function.as_ref();
        // A trait method keeps the name it was written with under an alias.
        let name = function.map(|f| {
            let written = &f.decl.name.name;
            match f.trait_name.is_some() && !written.is_empty() && !f.name.contains(&b'$') {
                true => Rc::new(written.clone()),
                false => f.name.clone(),
            }
        });
        match which {
            MagicConstant::File => Value::String(self.file.borrow().clone()),
            MagicConstant::Dir => Value::str(crate::include::directory(&self.file.borrow())),
            MagicConstant::Class => class.map_or_else(|| Value::from(""), |c| Value::String(c.name.clone())),
            MagicConstant::Trait => {
                function.and_then(|f| f.trait_name.clone()).map_or_else(|| Value::from(""), Value::String)
            }
            MagicConstant::Function => name.map_or_else(|| Value::from(""), Value::String),
            // A hook is named after where it is written, also in a trait.
            MagicConstant::Method => match (function, name, function
                .filter(|f| f.name.starts_with(b"$"))
                .and_then(|f| f.class)
                .map(|id| self.class(id))
                .or(class))
            {
                (Some(f), Some(name), Some(class)) if !name.starts_with(b"{closure") => {
                    let mut full = f.trait_name.clone().unwrap_or_else(|| class.name.clone()).to_vec();
                    full.extend_from_slice(b"::");
                    full.extend_from_slice(&name);
                    Value::str(full)
                }
                (_, Some(name), _) => Value::String(name),
                _ => Value::from(""),
            },
            // A hook is called `$property::get`.
            MagicConstant::Property => function
                .and_then(|f| f.name.strip_prefix(b"$"))
                .and_then(|name| name.windows(2).position(|w| w == b"::").map(|end| Value::str(&name[..end])))
                .unwrap_or_else(|| Value::from("")),
            // The compiler knows the others.
            MagicConstant::Line | MagicConstant::Namespace => Value::from(""),
        }
    }
}

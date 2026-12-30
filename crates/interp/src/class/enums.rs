//! Enums: the case objects and `cases()`, `from()`, `tryFrom()`.

use super::{Class, ClassConstantInfo, ConstantState, Method, MethodBody, PropertyInfo};
use crate::builtin::{Args, method, parse_type};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use blitz_syntax::ast::{EnumCase, Expr, ExprKind, Visibility};
use std::cell::RefCell;
use std::rc::Rc;

impl Interp {
    /// A case is a class constant whose value is the case's object, made when
    /// first used. Until then it holds the expression of the backing value.
    pub(super) fn add_enum_case(&self, class: &mut Class, case: &EnumCase) -> Result<()> {
        self.line.set(case.span.line);
        let value = case.value.clone().unwrap_or(Expr { kind: ExprKind::Null, span: case.span });
        let info = ClassConstantInfo {
            name: Rc::new(case.name.name.clone()),
            state: RefCell::new(ConstantState::Pending(Rc::new(value))),
            referenced: std::cell::Cell::new(false),
            visibility: Visibility::Public,
            is_final: false,
            is_case: true,
            class_id: class.id,
            type_: None,
            attributes: case.attributes.clone(),
            doc_comment: case.doc_comment.clone(),
        };
        self.add_constant(class, info, true)
    }

    pub(super) fn add_enum_methods(&self, class: &mut Class) {
        let backed = class.enum_backing.is_some();
        let int_backed = class.enum_backing == Some("int");
        let mut add = |name: &str, params: &str, required: usize, handler: crate::builtin::Handler| {
            let full = format!("{}::{name}", class.name_str());
            let builtin = method(&full, params, required, handler);
            class.methods.insert(
                name.to_ascii_lowercase().into_bytes(),
                Rc::new(Method {
                    name: Rc::new(name.as_bytes().to_vec()),
                    body: MethodBody::Native(Rc::new(builtin)),
                    visibility: Visibility::Public,
                    is_static: true,
                    is_final: true,
                    class_id: class.id,
                    declared: None,
                }),
            );
        };
        add("cases", "", 0, cases);
        if backed {
            // The parameter converts as one of the backing type does.
            let params = match int_backed {
                true => "value:int:",
                false => "value:string|int:",
            };
            add("from", params, 1, from);
            add("tryFrom", params, 1, try_from);
        }
        add_enum_properties(class);
    }
}

/// `name` and, for a backed enum, `value`: public readonly properties of
/// every case.
fn add_enum_properties(class: &mut Class) {
    let value = class.enum_backing.map(|backing| ("value", backing));
    for (name, type_) in std::iter::once(("name", "string")).chain(value) {
        let key = Rc::new(name.as_bytes().to_vec());
        let info = PropertyInfo {
            name: key.clone(),
            key,
            class_id: class.id,
            visibility: Visibility::Public,
            set_visibility: Visibility::Protected,
            is_static: false,
            is_readonly: true,
            is_final: false,
            is_abstract: false,
            type_: parse_type(type_),
            default: None,
            get_hook: None,
            set_hook: None,
            is_virtual: false,
            attributes: Vec::new(),
            doc_comment: None,
        };
        class.properties.insert(name.as_bytes().to_vec(), Rc::new(info));
    }
}

/// The enum a native static method was called on.
fn enum_of(interp: &Interp, args: &Args) -> Result<Rc<Class>> {
    let name = args.function.name.split("::").next().unwrap_or_default();
    interp.require_class(name.as_bytes())
}

fn case_names(class: &Class) -> Vec<Vec<u8>> {
    class.constants.iter().filter(|(_, c)| c.is_case).map(|(n, _)| n.clone()).collect()
}

fn cases(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class = enum_of(interp, args)?;
    let mut values = Vec::new();
    for name in case_names(&class) {
        values.push(interp.class_constant(&class, &name)?);
    }
    Ok(Value::array(Array::from_values(values)))
}

fn find_case(interp: &Interp, args: &mut Args) -> Result<(Rc<Class>, Value, Option<Value>)> {
    let class = enum_of(interp, args)?;
    let wanted = match (class.enum_backing, args.get(0)) {
        (Some("string"), Value::Int(i)) => Value::from(i.to_string()),
        (_, wanted) => wanted,
    };
    for name in case_names(&class) {
        let case = interp.class_constant(&class, &name)?;
        if let Value::Object(object) = &case {
            let value = object.props.borrow().get_str("value");
            if value.is_some_and(|v| interp.identical(&v, &wanted).unwrap_or(false)) {
                return Ok((class, wanted, Some(case)));
            }
        }
    }
    Ok((class, wanted, None))
}

fn from(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (class, wanted, case) = find_case(interp, args)?;
    case.ok_or_else(|| {
        let shown = match &wanted {
            Value::String(s) => format!("\"{}\"", String::from_utf8_lossy(s)),
            other => blitz_runtime::convert::to_int(other).to_string(),
        };
        interp.throw_new("ValueError", format!("{shown} is not a valid backing value for enum {}", class.name_str()))
    })
}

fn try_from(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(find_case(interp, args)?.2.unwrap_or_default())
}

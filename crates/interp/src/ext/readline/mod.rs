//! The readline extension on libedit (`blitz-edit`).
//!
//! Behaviour follows php-src ext/readline/readline.c (BSD-3-Clause, The PHP
//! Group and Contributors; see THIRD_PARTY_NOTICES.md).

pub(crate) mod shell;

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_edit::{Completer, Editor};
use blitz_runtime::{Array, Value};
use std::cell::RefCell;

pub const EXTENSION: Extension = Extension {
    name: "readline",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: "",
    constants: "READLINE_LIB\tstring\tlibedit\n",
    ini: &[("cli.pager", ""), ("cli.prompt", r"\b \> ")],
    owns: |name| name == "readline" || name.starts_with("readline_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

#[derive(Default)]
struct State {
    completion: RefCell<Option<Value>>,
    handler: RefCell<Option<Value>>,
}

impl Drop for State {
    fn drop(&mut self) {
        // The terminal is left as it was found.
        if self.handler.get_mut().is_some()
            && let Some(editor) = Editor::get()
        {
            editor.remove_handler();
        }
    }
}

fn register(table: &mut Table) {
    table.add("readline", readline);
    table.add("readline_info", info);
    table.add("readline_add_history", add_history);
    table.add("readline_clear_history", clear_history);
    table.add("readline_list_history", list_history);
    table.add("readline_read_history", read_history);
    table.add("readline_write_history", write_history);
    table.add("readline_completion_function", completion_function);
    table.add("readline_callback_handler_install", handler_install);
    table.add("readline_callback_read_char", read_char);
    table.add("readline_callback_handler_remove", handler_remove);
    table.add("readline_redisplay", redisplay);
    table.add("readline_on_new_line", on_new_line);
}

fn editor(interp: &Interp) -> Result<Editor> {
    Editor::get().ok_or_else(|| interp.error("The line editor is in use by another thread"))
}

/// Runs `call` with a completer that asks the script's completion function,
/// and throws what that function threw.
fn completing<R>(interp: &Interp, call: impl FnOnce(Option<&mut Completer<'_>>) -> R) -> Result<R> {
    let Some(function) = interp.state::<State>().completion.borrow().clone() else {
        return Ok(call(None));
    };
    let mut thrown: Option<Unwind> = None;
    let mut completer = |word: &[u8], start: usize, end: usize| {
        let given = vec![Value::str(word.to_vec()), Value::Int(start as i64), Value::Int(end as i64)];
        match candidates(interp, &function, given) {
            Ok(found) => found,
            Err(unwind) => {
                thrown = Some(unwind);
                None
            }
        }
    };
    let result = call(Some(&mut completer));
    match thrown {
        Some(unwind) => Err(unwind),
        None => Ok(result),
    }
}

fn candidates(interp: &Interp, function: &Value, given: Vec<Value>) -> Result<Option<Vec<Vec<u8>>>> {
    let Value::Array(found) = interp.call_value(function, given)? else {
        return Ok(None);
    };
    let mut words = Vec::new();
    for (_, word) in found.iter() {
        words.push(interp.to_string(&word.get())?.to_vec());
    }
    Ok(Some(words))
}

fn readline(interp: &Interp, args: &mut Args) -> Result<Value> {
    let editor = editor(interp)?;
    let prompt = args.non_null(0).map(|_| args.str(0));
    let line = completing(interp, |completer| editor.read_line(prompt.as_ref().map(|p| p.as_slice()), completer))?;
    Ok(line.map_or(Value::Bool(false), Value::str))
}

fn info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let editor = editor(interp)?;
    if args.non_null(0).is_none() {
        let mut all = Array::new();
        let entries = [
            ("line_buffer", Value::str(editor.line_buffer())),
            ("point", Value::Int(editor.point())),
            ("end", Value::Int(editor.end())),
            ("library_version", Value::str(editor.library_version())),
            ("readline_name", Value::str(editor.readline_name())),
            ("attempted_completion_over", Value::Int(editor.attempted_completion_over())),
        ];
        for (name, value) in entries {
            all.set_str(name, value);
        }
        return Ok(Value::array(all));
    }
    let what = args.str(0);
    let value = args.non_null(1).map(|_| args.get(1));
    let is = |name: &str| what.eq_ignore_ascii_case(name.as_bytes());
    if is("line_buffer") {
        let old = editor.line_buffer();
        if let Some(value) = value {
            editor.set_line_buffer(&interp.to_string(&value)?);
        }
        return Ok(Value::str(old));
    }
    if is("point") {
        return Ok(Value::Int(editor.point()));
    }
    if is("end") {
        return Ok(Value::Int(editor.end()));
    }
    if is("library_version") {
        return Ok(Value::str(editor.library_version()));
    }
    if is("readline_name") {
        let old = editor.readline_name();
        if let Some(value) = value {
            editor.set_readline_name(&interp.to_string(&value)?);
        }
        return Ok(Value::str(old));
    }
    if is("attempted_completion_over") {
        let old = editor.attempted_completion_over();
        if let Some(value) = value {
            editor.set_attempted_completion_over(blitz_runtime::convert::to_int(&value));
        }
        return Ok(Value::Int(old));
    }
    Ok(Value::Null)
}

fn add_history(interp: &Interp, args: &mut Args) -> Result<Value> {
    editor(interp)?.add_history(&args.str(0));
    Ok(Value::Bool(true))
}

fn clear_history(interp: &Interp, _args: &mut Args) -> Result<Value> {
    editor(interp)?.clear_history();
    Ok(Value::Bool(true))
}

fn list_history(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let lines = editor(interp)?.history();
    let mut list = Array::new();
    for line in lines {
        list.push(Value::str(line));
    }
    Ok(Value::array(list))
}

fn history_path(interp: &Interp, args: &Args) -> Result<Option<Vec<u8>>> {
    let Some(_) = args.non_null(0) else {
        return Ok(None);
    };
    let path = args.str(0).to_vec();
    crate::ext::standard::file::check_path(interp, &args.function.name, 1, "filename", &path)?;
    Ok(Some(path))
}

fn read_history(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut path = history_path(interp, args)?;
    if let Some(written) = &path {
        let Some(full) = basedir::checked(interp, &args.function.name, written)? else {
            return Ok(Value::Bool(false));
        };
        path = Some(full);
    }
    Ok(Value::Bool(editor(interp)?.read_history(path.as_deref())))
}

fn write_history(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut path = history_path(interp, args)?;
    if let Some(written) = &path {
        let Some(full) = basedir::checked(interp, &args.function.name, written)? else {
            return Ok(Value::Bool(false));
        };
        path = Some(full);
    }
    Ok(Value::Bool(editor(interp)?.write_history(path.as_deref())))
}

fn completion_function(interp: &Interp, args: &mut Args) -> Result<Value> {
    *interp.state::<State>().completion.borrow_mut() = Some(args.get(0));
    Ok(Value::Bool(true))
}

fn handler_install(interp: &Interp, args: &mut Args) -> Result<Value> {
    let editor = editor(interp)?;
    let state = interp.state::<State>();
    let old = state.handler.replace(Some(args.get(1)));
    if old.is_some() {
        editor.remove_handler();
    }
    drop(old);
    editor.install_handler(&args.str(0));
    Ok(Value::Bool(true))
}

fn read_char(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let editor = editor(interp)?;
    let Some(function) = interp.state::<State>().handler.borrow().clone() else {
        return Ok(Value::Null);
    };
    let mut thrown: Option<Unwind> = None;
    let mut handler = |line: Option<Vec<u8>>| {
        let line = line.map_or(Value::Null, Value::str);
        if let Err(unwind) = interp.call_value(&function, vec![line]) {
            thrown = Some(unwind);
        }
    };
    completing(interp, |completer| editor.read_key(&mut handler, completer))?;
    match thrown {
        Some(unwind) => Err(unwind),
        None => Ok(Value::Null),
    }
}

fn handler_remove(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let editor = editor(interp)?;
    let old = interp.state::<State>().handler.take();
    if old.is_some() {
        editor.remove_handler();
    }
    Ok(Value::Bool(old.is_some()))
}

fn redisplay(interp: &Interp, _args: &mut Args) -> Result<Value> {
    editor(interp)?.redisplay();
    Ok(Value::Null)
}

fn on_new_line(interp: &Interp, _args: &mut Args) -> Result<Value> {
    editor(interp)?.on_new_line();
    Ok(Value::Null)
}

//! `opcache.preload`: a script run before the request, whose functions and
//! classes the request then has, while everything else it did is undone.
//!
//! Behaviour follows accel_preload and preload_link in php-src
//! ext/opcache/ZendAccelerator.c (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

use crate::control::{Result, Unwind};
use crate::errors::E_WARNING;
use crate::interp::Interp;
use blitz_compiler::bytecode;
use blitz_runtime::{Str, Value};
use blitz_syntax::ast::{ClassDecl, ClassKind, Member};
use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::rc::Rc;

#[derive(Default)]
pub struct Preload {
    /// The script is running now.
    running: bool,
    /// The files whose declarations were preloaded.
    files: HashSet<Vec<u8>>,
    /// Top-level classes of files compiled without being run, still to be
    /// linked.
    pending: Vec<Pending>,
    /// Anonymous classes with a parent or an interface, in the files that
    /// ran: one that cannot be linked in the end is remarked on.
    anonymous: Vec<Pending>,
    /// A pending class is being linked: a fatal error is kept, not reported.
    linking: bool,
    error: Option<LinkError>,
}

/// Message, file and line.
type LinkError = (Vec<u8>, Str, u32);

struct Pending {
    unit: Rc<bytecode::Unit>,
    class: u32,
    file: Str,
    /// Why linking it failed.
    error: Option<LinkError>,
}

impl Interp {
    /// Runs the `opcache.preload` script, if opcache is switched on and one
    /// is named. A script that does not finish stops the start.
    pub(crate) fn preload(&self) -> Result<()> {
        let path = self.ini.get("opcache.preload").unwrap_or_default();
        if path.is_empty() || !self.ini.get_bool("opcache.enable") || !self.ini.get_bool("opcache.enable_cli") {
            return Ok(());
        }
        self.check_preload_user()?;
        let full = crate::include::real_path(&path).unwrap_or_else(|| path.to_vec());
        let Ok(source) = std::fs::read(crate::include::os_path(&full)) else {
            return Err(self.fatal([b"Failed opening required '".as_slice(), &path, b"'"].concat()));
        };

        // What the request does not keep.
        let globals: HashSet<Vec<u8>> = self.globals.borrow().keys().cloned().collect();
        let constants: HashSet<Vec<u8>> = self.constants.borrow().keys().cloned().collect();
        let included = self.included.borrow().clone();
        let reporting = self.errors.reporting.get();

        self.preloading.borrow_mut().running = true;
        self.included.borrow_mut().insert(full.clone());
        self.init_globals(&full);
        let ran = self.compile_main(&source, &full).and_then(|unit| self.run_script(&unit));
        if let Err(unwind) = ran {
            if let Unwind::Throw(exception) = unwind {
                self.uncaught(exception);
            }
            self.exit_status.set(255);
            return Err(Unwind::Exit);
        }

        // The end of its request.
        self.shutting_down.set(true);
        self.run_shutdown_functions();
        self.shutting_down.set(false);
        let names: Vec<Vec<u8>> = self.globals.borrow().keys().rev().filter(|name| !globals.contains(*name)).cloned().collect();
        for name in names {
            let cell = self.globals.borrow_mut().shift_remove(&name);
            drop(cell);
            self.run_destructors()?;
        }
        self.ob_end_all()?;
        self.errors.handlers.borrow_mut().clear();
        self.errors.exception_handlers.borrow_mut().clear();
        self.errors.last.take();
        self.errors.reporting.set(reporting);
        self.autoloaders.borrow_mut().clear();
        self.shutdown_functions.borrow_mut().clear();
        self.constants.borrow_mut().retain(|name, _| constants.contains(name));
        for (name, _) in self.ini.all() {
            self.ini.restore(&name);
        }
        // Printing and headers then do not count against the request.
        self.output.started.take();
        self.output.headers.borrow_mut().clear();

        let mut files: Vec<Vec<u8>> = self.included.borrow().iter().filter(|file| !included.contains(*file)).cloned().collect();
        files.push(full);
        self.preloading.borrow_mut().files.extend(files);
        *self.included.borrow_mut() = included;

        self.link_preloaded()?;
        self.reset_statics();
        self.preloading.borrow_mut().running = false;
        Ok(())
    }

    /// `opcache.preload_user` only means something to root.
    fn check_preload_user(&self) -> Result<()> {
        let user = self.ini.get("opcache.preload_user").unwrap_or_default();
        let root = std::fs::metadata("/proc/self").is_ok_and(|process| process.uid() == 0);
        if !user.is_empty() && !root && self.ini.get_int("opcache.log_verbosity_level") >= 2 {
            let now = self.call_value(&Value::from("date"), vec![Value::from("D M d H:i:s Y")])?;
            eprintln!(
                "{} ({}): Warning \"opcache.preload_user\" is ignored because the current user is not \"root\"",
                String::from_utf8_lossy(&self.to_string(&now)?),
                std::process::id()
            );
        }
        Ok(())
    }

    /// Remembers the anonymous classes of a file that the preload script runs.
    pub(super) fn note_preloaded_anonymous(&self, unit: &Rc<bytecode::Unit>, file: &Str) {
        let mut preload = self.preloading.borrow_mut();
        if preload.running && !file.ends_with(b"eval()'d code") {
            preload.anonymous.extend(anonymous_classes(unit, file));
        }
    }

    /// Links what was compiled without being run, in whatever order its
    /// parents allow, and says what could not be.
    fn link_preloaded(&self) -> Result<()> {
        let mut pending = std::mem::take(&mut self.preloading.borrow_mut().pending);
        loop {
            let before = pending.len();
            let mut left = Vec::new();
            for mut class in pending {
                let decl = &class.unit.classes[class.class as usize];
                if class.error.is_some() || self.find_class(&decl.full_name).is_some() || self.missing_dependency(decl).is_some()
                {
                    left.push(class);
                    continue;
                }
                class.error = self.link_class(&class)?;
                if class.error.is_some() {
                    left.push(class);
                }
            }
            pending = left;
            if pending.len() == before {
                break;
            }
        }
        for class in pending {
            let decl = &class.unit.classes[class.class as usize];
            if let Some((error, file, line)) = class.error {
                let mut message = format!("Can't preload unlinked class {}: ", String::from_utf8_lossy(&decl.full_name)).into_bytes();
                message.extend(error);
                self.diagnose_at(E_WARNING, &message, file, line)?;
                continue;
            }
            let name = String::from_utf8_lossy(&decl.full_name);
            let message = match self.missing_dependency(decl) {
                _ if self.find_class(&decl.full_name).is_some() => format!("Can't preload already declared class {name}"),
                Some((kind, missing)) => format!(
                    "Can't preload unlinked class {name}: Unknown {kind} {}",
                    String::from_utf8_lossy(&missing)
                ),
                None => continue,
            };
            self.diagnose_at(E_WARNING, message.as_bytes(), class.file.clone(), decl.span.line)?;
        }
        let anonymous = std::mem::take(&mut self.preloading.borrow_mut().anonymous);
        for class in anonymous {
            let decl = &class.unit.classes[class.class as usize];
            let base = decl.extends.as_ref().or_else(|| decl.implements.first());
            if let Some(base) = base
                && let Some((kind, missing)) = self.missing_dependency(decl)
            {
                let message = format!(
                    "Can't preload unlinked class {}@anonymous: Unknown {kind} {}",
                    String::from_utf8_lossy(&base.resolved),
                    String::from_utf8_lossy(&missing)
                );
                self.diagnose_at(E_WARNING, message.as_bytes(), class.file.clone(), decl.span.line)?;
            }
        }
        Ok(())
    }

    /// Declares one pending class. What would be a fatal error leaves it
    /// undeclared and is returned.
    fn link_class(&self, class: &Pending) -> Result<Option<LinkError>> {
        let decl = &class.unit.classes[class.class as usize];
        let obligations = self.variance.borrow().len();
        self.register_unit(&class.unit);
        let back = self.file.replace(class.file.clone());
        self.preloading.borrow_mut().linking = true;
        let declared = self.declare_class(decl, &class.file, class.unit.strict_types);
        let error = {
            let mut preload = self.preloading.borrow_mut();
            preload.linking = false;
            preload.error.take()
        };
        *self.file.borrow_mut() = back;
        match (declared, error) {
            (Err(Unwind::Exit), Some(error)) => {
                // Nothing of the attempt stays.
                self.variance.borrow_mut().truncate(obligations);
                self.delayed_diagnostics.borrow_mut().clear();
                self.class_names.borrow_mut().shift_remove(&decl.full_name.to_ascii_lowercase());
                Ok(Some(error))
            }
            (declared, _) => declared.map(|_| None),
        }
    }

    /// Takes a fatal error for `link_class`, if one is at work.
    pub(crate) fn catch_link_error(&self, message: &[u8], file: &Str, line: u32) -> bool {
        let mut preload = self.preloading.borrow_mut();
        if preload.linking {
            preload.error = Some((message.to_vec(), file.clone(), line));
        }
        preload.linking
    }

    /// The first class a declaration names that is not there.
    fn missing_dependency(&self, decl: &ClassDecl) -> Option<(&'static str, Vec<u8>)> {
        let absent = |name: &[u8]| self.find_class(name).is_none();
        if let Some(parent) = &decl.extends
            && absent(&parent.resolved)
        {
            return Some(("parent", parent.resolved.clone()));
        }
        // What an interface extends is listed as implemented.
        let kind = if decl.kind == ClassKind::Interface { "parent" } else { "interface" };
        if let Some(interface) = decl.implements.iter().find(|name| absent(&name.resolved)) {
            return Some((kind, interface.resolved.clone()));
        }
        decl.members.iter().find_map(|member| match member {
            Member::TraitUse(uses) => {
                let missing = uses.traits.iter().find(|name| absent(&name.resolved))?;
                Some(("trait", missing.resolved.clone()))
            }
            _ => None,
        })
    }

    /// The request starts with every `static` as it was declared.
    fn reset_statics(&self) {
        for function in self.functions.borrow().values() {
            function.statics.borrow_mut().clear();
        }
        // Parents come before their children.
        let classes = self.classes.borrow().clone();
        for class in classes.iter().filter(|class| !class.internal) {
            let mut statics = class.parent.as_ref().map(|parent| parent.statics.borrow().clone()).unwrap_or_default();
            for (name, info) in &class.properties {
                if info.class_id != class.id {
                    continue;
                }
                statics.remove(name);
                if info.is_static && info.default.is_none() {
                    let value = if info.type_.is_some() { Value::Uninit } else { Value::Null };
                    statics.insert(name.clone(), value.cell());
                }
            }
            *class.statics.borrow_mut() = statics;
            for method in class.methods.values() {
                if let Some(function) = method.function() {
                    function.statics.borrow_mut().clear();
                }
            }
        }
    }

    /// `opcache_compile_file` while preloading: the file's functions and
    /// classes are declared without it running. `None` at any other time.
    pub(crate) fn preload_file(&self, path: &[u8]) -> Result<Option<bool>> {
        if !self.preloading.borrow().running {
            return Ok(None);
        }
        let from = self.file.borrow().clone();
        let found = self.resolve_include(&from, path);
        let Some((full, source)) = found.and_then(|full| {
            let source = std::fs::read(crate::include::os_path(&full)).ok()?;
            Some((full, source))
        }) else {
            self.warning([b"opcache_compile_file(".as_slice(), path, b"): Failed to open stream: No such file or directory"].concat())?;
            return Ok(Some(false));
        };
        let unit = self.compile(&source, &full).map_err(|error| self.compile_error(error, &full))?;
        let compiled = self.compiling(|| blitz_compiler::compile_file(&unit.program)).map_err(|m| self.not_compiled(m))?;
        let compiled = Rc::new(compiled);
        self.register_unit(&compiled);
        let back = self.file.replace(unit.file.clone());
        let declared = compiled.hoisted.iter().try_for_each(|&index| {
            let decl = compiled.functions[index as usize].decl.clone().expect("a declared function");
            self.declare_function(&decl, &unit.file, unit.strict, true)
        });
        *self.file.borrow_mut() = back;
        declared?;
        let mut preload = self.preloading.borrow_mut();
        preload.files.insert(full);
        preload.anonymous.extend(anonymous_classes(&compiled, &unit.file));
        preload.pending.extend(compiled.top_classes.iter().map(|&class| Pending {
            unit: compiled.clone(),
            class,
            file: unit.file.clone(),
            error: None,
        }));
        drop(preload);
        self.emit_delayed_diagnostics()?;
        Ok(Some(true))
    }

    /// Whether a declaration about to be made is one that preloading already
    /// made: PHP keeps the preloaded file without its declarations.
    pub(crate) fn was_preloaded(&self, existing: (&[u8], u32), file: &[u8], line: u32) -> bool {
        let preload = self.preloading.borrow();
        !preload.running && existing == (file, line) && preload.files.contains(file)
    }
}

fn anonymous_classes<'a>(unit: &'a Rc<bytecode::Unit>, file: &'a Str) -> impl Iterator<Item = Pending> + 'a {
    let classes = unit.classes.iter().enumerate().filter(|(_, decl)| decl.name.is_none());
    classes.map(|(class, _)| Pending { unit: unit.clone(), class: class as u32, file: file.clone(), error: None })
}

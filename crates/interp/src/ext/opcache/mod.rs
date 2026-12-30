//! The opcache extension of a program that keeps no compiled code: what PHP
//! answers while the accelerator is disabled. Its functions and settings are
//! there, nothing is cached or optimized, and they say so.
//!
//! Behaviour follows php-src ext/opcache/zend_accelerator_module.c 
//! (BSD-3-Clause, The PHP Group and Contributors; see
//! THIRD_PARTY_NOTICES.md).

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

pub const NAME: &str = "Zend OPcache";

pub const EXTENSION: Extension = Extension {
    name: NAME,
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: "",
    constants: "",
    ini: &INI,
    owns: |name| name.starts_with("opcache_"),
    start: |_| Ok(()),
    alter,
};

/// How `opcache_get_configuration` gives a setting.
#[derive(Clone, Copy)]
enum Kind {
    Bool,
    Int,
    Float,
    Text,
    /// Written in megabytes, given in bytes.
    Megabytes,
    /// Written in percent, given as a fraction.
    Percent,
}

/// The settings in the order PHP lists the directives.
const SETTINGS: [(&str, &str, Kind); 54] = [
    ("opcache.enable", "1", Kind::Bool),
    ("opcache.enable_cli", "0", Kind::Bool),
    ("opcache.use_cwd", "1", Kind::Bool),
    ("opcache.validate_timestamps", "1", Kind::Bool),
    ("opcache.validate_permission", "0", Kind::Bool),
    ("opcache.validate_root", "0", Kind::Bool),
    ("opcache.dups_fix", "0", Kind::Bool),
    ("opcache.revalidate_path", "0", Kind::Bool),
    ("opcache.log_verbosity_level", "1", Kind::Int),
    ("opcache.memory_consumption", "128", Kind::Megabytes),
    ("opcache.interned_strings_buffer", "8", Kind::Int),
    ("opcache.max_accelerated_files", "10000", Kind::Int),
    ("opcache.max_wasted_percentage", "5", Kind::Percent),
    ("opcache.force_restart_timeout", "180", Kind::Int),
    ("opcache.revalidate_freq", "2", Kind::Int),
    ("opcache.preferred_memory_model", "", Kind::Text),
    ("opcache.blacklist_filename", "", Kind::Text),
    ("opcache.max_file_size", "0", Kind::Int),
    ("opcache.error_log", "", Kind::Text),
    ("opcache.protect_memory", "0", Kind::Bool),
    ("opcache.save_comments", "1", Kind::Bool),
    ("opcache.record_warnings", "0", Kind::Bool),
    ("opcache.enable_file_override", "0", Kind::Bool),
    ("opcache.optimization_level", "0x7FFEBFFF", Kind::Int),
    ("opcache.lockfile_path", "/tmp", Kind::Text),
    ("opcache.file_cache", "", Kind::Text),
    ("opcache.file_cache_read_only", "0", Kind::Bool),
    ("opcache.file_cache_only", "0", Kind::Bool),
    ("opcache.file_cache_consistency_checks", "1", Kind::Bool),
    ("opcache.file_update_protection", "2", Kind::Int),
    ("opcache.opt_debug_level", "0", Kind::Int),
    ("opcache.restrict_api", "", Kind::Text),
    ("opcache.huge_code_pages", "0", Kind::Bool),
    ("opcache.preload", "", Kind::Text),
    ("opcache.preload_user", "", Kind::Text),
    ("opcache.jit", "disable", Kind::Text),
    ("opcache.jit_buffer_size", "64M", Kind::Int),
    ("opcache.jit_debug", "0", Kind::Int),
    ("opcache.jit_bisect_limit", "0", Kind::Int),
    ("opcache.jit_blacklist_root_trace", "16", Kind::Int),
    ("opcache.jit_blacklist_side_trace", "8", Kind::Int),
    ("opcache.jit_hot_func", "127", Kind::Int),
    ("opcache.jit_hot_loop", "61", Kind::Int),
    ("opcache.jit_hot_return", "8", Kind::Int),
    ("opcache.jit_hot_side_exit", "8", Kind::Int),
    ("opcache.jit_max_exit_counters", "8192", Kind::Int),
    ("opcache.jit_max_loop_unrolls", "8", Kind::Int),
    ("opcache.jit_max_polymorphic_calls", "2", Kind::Int),
    ("opcache.jit_max_recursive_calls", "2", Kind::Int),
    ("opcache.jit_max_recursive_returns", "2", Kind::Int),
    ("opcache.jit_max_root_traces", "1024", Kind::Int),
    ("opcache.jit_max_side_traces", "128", Kind::Int),
    ("opcache.jit_prof_threshold", "0.005", Kind::Float),
    ("opcache.jit_max_trace_length", "1024", Kind::Int),
];

const INI: [(&str, &str); 54] = {
    let mut ini = [("", ""); 54];
    let mut at = 0;
    while at < SETTINGS.len() {
        ini[at] = (SETTINGS[at].0, SETTINGS[at].1);
        at += 1;
    }
    ini
};

/// The settings only the configuration can set (`PHP_INI_SYSTEM`).
pub fn is_system_setting(name: &str) -> bool {
    matches!(
        name,
        "opcache.blacklist_filename"
        | "opcache.enable_cli"
        | "opcache.enable_file_override"
        | "opcache.error_log"
        | "opcache.file_cache"
        | "opcache.file_cache_consistency_checks"
        | "opcache.file_cache_only"
        | "opcache.file_cache_read_only"
        | "opcache.force_restart_timeout"
        | "opcache.huge_code_pages"
        | "opcache.interned_strings_buffer"
        | "opcache.jit_buffer_size"
        | "opcache.jit_hot_func"
        | "opcache.jit_hot_loop"
        | "opcache.jit_hot_return"
        | "opcache.jit_max_exit_counters"
        | "opcache.jit_max_root_traces"
        | "opcache.jit_max_side_traces"
        | "opcache.lockfile_path"
        | "opcache.log_verbosity_level"
        | "opcache.max_accelerated_files"
        | "opcache.max_file_size"
        | "opcache.max_wasted_percentage"
        | "opcache.memory_consumption"
        | "opcache.opt_debug_level"
        | "opcache.optimization_level"
        | "opcache.preferred_memory_model"
        | "opcache.preload"
        | "opcache.preload_user"
        | "opcache.protect_memory"
        | "opcache.record_warnings"
        | "opcache.restrict_api"
        | "opcache.save_comments"
        | "opcache.use_cwd"
        | "opcache.validate_permission"
        | "opcache.validate_root"
    )
}

/// It may be turned off, but not on again (`OnEnable`).
fn alter(interp: &Interp, name: &str, value: &[u8]) -> Result<bool> {
    if name != "opcache.enable" || !crate::ini::parse_bool(value) || interp.ini.get_bool(name) {
        return Ok(true);
    }
    interp.warning("Zend OPcache can't be temporarily enabled (it may be only disabled until the end of request)")?;
    Ok(false)
}

fn register(table: &mut Table) {
    table.add("opcache_compile_file", compile_file);
    table.add("opcache_get_configuration", get_configuration);
    table.add("opcache_get_status", |interp, _| {
        allowed(interp)?;
        Ok(Value::Bool(false))
    });
    table.add("opcache_invalidate", invalidate);
    table.add("opcache_is_script_cached", is_script_cached);
    table.add("opcache_is_script_cached_in_file_cache", is_script_cached);
    // There is no JIT to keep a function from.
    table.add("opcache_jit_blacklist", |_, _| Ok(Value::Null));
    table.add("opcache_reset", reset);
}

/// `validate_api_restriction`: the script that uses the API has to be under
/// the path `opcache.restrict_api` names.
fn allowed(interp: &Interp) -> Result<bool> {
    let prefix = interp.ini.get("opcache.restrict_api").unwrap_or_default();
    if prefix.is_empty() || interp.path_translated.borrow().starts_with(&prefix) {
        return Ok(true);
    }
    interp.warning("Zend OPcache API is restricted by \"restrict_api\" configuration directive")?;
    Ok(false)
}

fn is_script_cached(interp: &Interp, _args: &mut Args) -> Result<Value> {
    allowed(interp)?;
    Ok(Value::Bool(false))
}

fn compile_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    if let Some(done) = interp.preload_file(&args.str(0))? {
        return Ok(Value::Bool(done));
    }
    interp.notice("Zend OPcache has not been properly started, can't compile file")?;
    Ok(Value::Bool(false))
}

/// No compiled code is kept from one request to the next, so there is never
/// anything to drop. PHP's answer is false on the command line.
fn reset(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(allowed(interp)? && interp.sapi.is_web()))
}

fn invalidate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = crate::include::os_path(&args.str(0)).exists();
    Ok(Value::Bool(allowed(interp)? && interp.sapi.is_web() && path))
}

fn get_configuration(interp: &Interp, _args: &mut Args) -> Result<Value> {
    if !allowed(interp)? {
        return Ok(Value::Bool(false));
    }
    let mut directives = Array::new();
    for (name, _, kind) in SETTINGS {
        let text = interp.ini.get(name).unwrap_or_default();
        let number = || crate::ini::parse_quantity(&text);
        let fraction = || blitz_runtime::convert::to_float(&Value::str(text.to_vec()));
        let value = match kind {
            Kind::Bool => Value::Bool(crate::ini::parse_bool(&text)),
            Kind::Int => Value::Int(number()),
            Kind::Float => Value::Float(fraction()),
            Kind::Text => Value::str(text.to_vec()),
            Kind::Megabytes => Value::Int(number().saturating_mul(1 << 20)),
            Kind::Percent => Value::Float(fraction() / 100.0),
        };
        directives.set_str(name, value);
    }
    let mut version = Array::new();
    let number = interp.constants.borrow().get(b"PHP_VERSION".as_slice()).cloned().unwrap_or_default();
    version.set_str("version", number);
    version.set_str("opcache_product_name", Value::from(NAME));
    let mut configuration = Array::new();
    configuration.set_str("directives", Value::array(directives));
    configuration.set_str("version", Value::array(version));
    configuration.set_str("blacklist", Value::array(Array::new()));
    Ok(Value::array(configuration))
}

//! Global constants: the built-in ones and `const` / `define()`.

use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Resource, Value};
use indexmap::IndexMap;
use blitz_syntax::ast::{Attribute, Name};
use std::cell::RefCell;
use std::rc::Rc;

/// `name\ttype\tvalue` as printed by PHP 8.6 itself.
const BUILTIN_CONSTANTS: &str = include_str!("stubs/constants.tsv");

/// Name, version and reason, as PHP's stubs give them.
const DEPRECATED_CONSTANTS: &[(&str, &str, &str)] = &[
    ("CURLOPT_BINARYTRANSFER", "8.4", "as it had no effect since 5.1.2"),
    ("DOM_PHP_ERR", "8.4", "as it is no longer used"),
    ("ENCHANT_ISPELL", "8.0", "as enchant_broker_get_dict_path() and enchant_broker_set_dict_path() are deprecated"),
    ("ENCHANT_MYSPELL", "8.0", "as enchant_broker_get_dict_path() and enchant_broker_set_dict_path() are deprecated"),
    ("E_STRICT", "8.4", "the error level was removed"),
    ("FILTER_SANITIZE_STRING", "8.1", "use htmlspecialchars() instead"),
    ("FILTER_SANITIZE_STRIPPED", "8.1", "use htmlspecialchars() instead"),
    ("PGSQL_LIBPQ_VERSION_STR", "8.0", "as it is the same as PGSQL_LIBPQ_VERSION"),
    ("SID", "8.4", "as GET/POST sessions were deprecated"),
    ("SOAP_FUNCTIONS_ALL", "8.4", "as enabling all functions is a possible security concern"),
    ("SORT_LOCALE_STRING", "8.6", "use one of the Collator::*sort*() methods instead"),
    ("ASSERT_ACTIVE", "8.3", "as assert_options() is deprecated"),
    ("ASSERT_CALLBACK", "8.3", "as assert_options() is deprecated"),
    ("ASSERT_BAIL", "8.3", "as assert_options() is deprecated"),
    ("ASSERT_WARNING", "8.3", "as assert_options() is deprecated"),
    ("ASSERT_EXCEPTION", "8.3", "as assert_options() is deprecated"),
    ("FILE_TEXT", "8.1", "as the constant has no effect"),
    ("FILE_BINARY", "8.1", "as the constant has no effect"),
    ("DATE_RFC7231", "8.5", "as this format ignores the associated timezone and always uses GMT"),
    ("SUNFUNCS_RET_TIMESTAMP", "8.4", "as date_sunrise() and date_sunset() were deprecated in 8.1"),
    ("SUNFUNCS_RET_STRING", "8.4", "as date_sunrise() and date_sunset() were deprecated in 8.1"),
    ("SUNFUNCS_RET_DOUBLE", "8.4", "as date_sunrise() and date_sunset() were deprecated in 8.1"),
    ("MT_RAND_PHP", "8.3", "as it uses a biased non-standard variant of Mt19937"),
    ("U_MULTIPLE_DECIMAL_SEPERATORS", "8.3", "use U_MULTIPLE_DECIMAL_SEPARATORS instead"),
    ("MYSQLI_STORE_RESULT_COPY_DATA", "8.4", "as the mysqli_store_result() parameter is unused since 8.1"),
    ("MYSQLI_NO_DATA", "8.1", "as it was unused"),
    ("MYSQLI_DATA_TRUNCATED", "8.1", "as it was unused"),
    ("MYSQLI_SERVER_QUERY_NO_GOOD_INDEX_USED", "8.1", "as it was unused"),
    ("MYSQLI_SERVER_QUERY_NO_INDEX_USED", "8.1", "as it was unused"),
    ("MYSQLI_SERVER_QUERY_WAS_SLOW", "8.1", "as it was unused"),
    ("MYSQLI_SERVER_PS_OUT_PARAMS", "8.1", "as it was unused"),
    ("MYSQLI_REFRESH_GRANT", "8.4", "as mysqli_refresh() is deprecated"),
    ("MYSQLI_REFRESH_LOG", "8.4", "as mysqli_refresh() is deprecated"),
    ("MYSQLI_REFRESH_TABLES", "8.4", "as mysqli_refresh() is deprecated"),
    ("MYSQLI_REFRESH_HOSTS", "8.4", "as mysqli_refresh() is deprecated"),
    ("MYSQLI_REFRESH_STATUS", "8.4", "as mysqli_refresh() is deprecated"),
    ("MYSQLI_REFRESH_THREADS", "8.4", "as mysqli_refresh() is deprecated"),
    ("MYSQLI_REFRESH_REPLICA", "8.4", "as mysqli_refresh() is deprecated"),
    ("MYSQLI_REFRESH_SLAVE", "8.4", "as mysqli_refresh() is deprecated"),
    ("MYSQLI_REFRESH_MASTER", "8.4", "as mysqli_refresh() is deprecated"),
    ("MYSQLI_REFRESH_BACKUP_LOG", "8.4", "as mysqli_refresh() is deprecated"),
    ("MYSQLI_IS_MARIADB", "8.2", "as it is always false"),
];

/// The version and reason with which PHP's stubs mark a built-in constant as
/// deprecated.
pub(crate) fn builtin_deprecation(name: &[u8]) -> Option<(&'static str, &'static str)> {
    let found = DEPRECATED_CONSTANTS.iter().find(|(known, _, _)| known.as_bytes() == name);
    found.map(|&(_, since, message)| (since, message))
}

/// `name\textension`, the grouping PHP 8.6 reports.
const CONSTANT_GROUPS: &str = include_str!("stubs/constant-groups.tsv");

/// The constants under the extension that defines each, as
/// `get_defined_constants(true)` gives them; those a script defined are under
/// `user`, last.
pub fn by_extension(interp: &Interp) -> Array {
    let groups: IndexMap<&[u8], &str> = CONSTANT_GROUPS
        .lines()
        .filter_map(|line| line.split_once('\t').map(|(name, group)| (name.as_bytes(), group)))
        .collect();
    let mut grouped: IndexMap<&str, Array> = IndexMap::new();
    let mut user = Array::new();
    for (name, value) in interp.constants.borrow().iter() {
        let list = match groups.get(name.as_slice()) {
            Some(group) => grouped.entry(group).or_default(),
            None => &mut user,
        };
        list.set(Key::from_bytes(name), value.clone());
    }
    if !user.is_empty() {
        grouped.insert("user", user);
    }
    let mut result = Array::new();
    for (group, list) in grouped {
        result.set(Key::from_bytes(group.as_bytes()), Value::array(list));
    }
    result
}

pub fn define_all(interp: &Interp) {
    let mut constants = interp.constants.borrow_mut();
    let optional = crate::ext::optional::loaded().flat_map(|extension| extension.constants.lines());
    for line in BUILTIN_CONSTANTS.lines().chain(optional) {
        let mut fields = line.split('\t');
        let (Some(name), Some(kind), Some(text)) = (fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        let value = match kind {
            "int" => Value::Int(text.parse().unwrap_or(0)),
            "float" => Value::Float(text.parse().unwrap_or(f64::NAN)),
            "bool" => Value::Bool(text == "1"),
            "string" => Value::str(unescape(text)),
            _ => Value::Null,
        };
        constants.insert(name.as_bytes().to_vec(), value);
    }
    constants.insert(b"PHP_BUILD_DATE".to_vec(), Value::from(env!("PHP_BUILD_DATE")));
    constants.insert(b"PHP_SAPI".to_vec(), Value::from(interp.sapi.name()));
    // Only the command line has the standard streams as constants.
    let streams: &[_] = if interp.sapi == crate::web::Sapi::Cli { &[("STDIN", 1, 0u8), ("STDOUT", 2, 1), ("STDERR", 3, 2)] } else { &[] };
    for &(name, id, stream) in streams {
        let resource = Resource {
            id,
            kind: "stream",
            data: RefCell::new(Some(Box::new(crate::ext::standard::file::Stream::standard(stream)))),
        };
        constants.insert(name.as_bytes().to_vec(), Value::Resource(Rc::new(resource)));
    }
    for (name, value) in crate::ext::openssl::constants() {
        constants.insert(name.as_bytes().to_vec(), value);
    }
    #[cfg(feature = "enchant")]
    if let Some((name, value)) = crate::ext::enchant::version_constant() {
        constants.insert(name.as_bytes().to_vec(), value);
    }
    #[cfg(feature = "pgsql")]
    {
        for name in crate::ext::pgsql::absent_constants() {
            constants.shift_remove(name.as_bytes());
        }
        for (name, value) in crate::ext::pgsql::constants() {
            constants.insert(name.as_bytes().to_vec(), value);
        }
    }
    if let Ok(binary) = std::env::current_exe() {
        use std::os::unix::ffi::OsStringExt;
        constants.insert(b"PHP_BINARY".to_vec(), Value::str(binary.into_os_string().into_vec()));
    }
}

/// Undoes C escapes: `\n`, `\000`, `\\`.
fn unescape(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut bytes = text.bytes().peekable();
    while let Some(b) = bytes.next() {
        if b != b'\\' {
            out.push(b);
            continue;
        }
        match bytes.next() {
            Some(b'n') => out.push(b'\n'),
            Some(b't') => out.push(b'\t'),
            Some(b'r') => out.push(b'\r'),
            Some(b'f') => out.push(0x0c),
            Some(b'v') => out.push(0x0b),
            Some(b'a') => out.push(7),
            Some(b'b') => out.push(8),
            Some(digit @ b'0'..=b'7') => {
                let mut value = u32::from(digit - b'0');
                for _ in 0..2 {
                    if let Some(&next @ b'0'..=b'7') = bytes.peek() {
                        value = value * 8 + u32::from(next - b'0');
                        bytes.next();
                    }
                }
                out.push(value as u8);
            }
            Some(other) => out.push(other),
            None => out.push(b'\\'),
        }
    }
    out
}

/// Constant names match exactly except for the namespace part.
pub fn constant_key(name: &[u8]) -> Vec<u8> {
    let name = name.strip_prefix(b"\\").unwrap_or(name);
    let split = name.iter().rposition(|&b| b == b'\\').map_or(0, |i| i + 1);
    let mut key = name[..split].to_ascii_lowercase();
    key.extend_from_slice(&name[split..]);
    key
}

/// Where the offset of a file's `__halt_compiler()` is kept.
pub fn halt_offset_key(file: &[u8]) -> Vec<u8> {
    [b"__COMPILER_HALT_OFFSET__\0", file].concat()
}

impl Interp {
    pub fn find_constant(&self, name: &[u8]) -> Option<Value> {
        if name.strip_prefix(b"\\").unwrap_or(name) == b"__COMPILER_HALT_OFFSET__" {
            return self.constants.borrow().get(&halt_offset_key(&self.file.borrow())).cloned();
        }
        if let Some(value) = self.constants.borrow().get(&constant_key(name)) {
            return Some(value.clone());
        }
        // `true`, `false` and `null` in any letter case.
        match name.strip_prefix(b"\\").unwrap_or(name).to_ascii_lowercase().as_slice() {
            b"true" => Some(Value::Bool(true)),
            b"false" => Some(Value::Bool(false)),
            b"null" => Some(Value::Null),
            _ => None,
        }
    }

    pub fn read_constant(&self, name: &Name) -> Result<Value> {
        let found = self
            .find_constant(&name.resolved)
            .or_else(|| name.fallback.as_ref().and_then(|f| self.find_constant(f)));
        match found {
            Some(value) => {
                self.check_constant_use(name)?;
                Ok(value)
            }
            None => Err(self.error(format!(
                "Undefined constant \"{}\"",
                String::from_utf8_lossy(&name.resolved)
            ))),
        }
    }

    /// Returns false (with a warning) if the name is taken.
    pub fn define_constant(&self, name: &[u8], value: Value) -> Result<bool> {
        if let Some((word, since)) = retiring_word(name) {
            let since = if word == "_" { "8.6" } else { since };
            self.deprecated(format!("Calling a constant \"{word}\" is deprecated since {since}"))?;
        }
        if name == b"__COMPILER_HALT_OFFSET__" || self.find_constant(name).is_some() {
            self.warning(format!(
                "Constant {} already defined, this will be an error in PHP 9",
                String::from_utf8_lossy(name)
            ))?;
            return Ok(false);
        }
        self.constants.borrow_mut().insert(constant_key(name), value);
        let file = Some(self.location().0);
        self.declare_constant(name, ConstantDeclaration { attributes: Vec::new(), file });
        Ok(true)
    }

    pub fn define_user_constant(&self, name: &[u8], value: Value, attributes: &[Attribute]) -> Result<()> {
        if self.define_constant(name, value)? {
            let declaration = ConstantDeclaration {
                attributes: attributes.to_vec(),
                file: Some(self.file.borrow().clone()),
            };
            self.declare_constant(name, declaration);
        }
        Ok(())
    }

    fn check_constant_use(&self, name: &Name) -> Result<()> {
        let declarations = self.state::<ConstantDeclarations>();
        let written = std::iter::once(&name.resolved).chain(name.fallback.as_ref());
        for written in written {
            let declaration = declarations.0.borrow().get(&constant_key(written)).cloned();
            if let Some(declaration) = declaration {
                return self.check_deprecated_constant(written, &declaration.attributes);
            }
        }
        self.check_builtin_constant(name.fallback.as_ref().filter(|_| self.find_constant(&name.resolved).is_none()).unwrap_or(&name.resolved))
    }

    /// The built-in constants PHP calls deprecated.
    pub fn check_builtin_constant(&self, name: &[u8]) -> Result<()> {
        let name = name.strip_prefix(b"\\").unwrap_or(name);
        let found = DEPRECATED_CONSTANTS.iter().find(|(n, ..)| n.as_bytes() == name);
        if let Some((name, since, why)) = found {
            return self.deprecated(format!("Constant {name} is deprecated since {since}, {why}"));
        }
        if name.starts_with(b"MHASH_") && self.find_constant(name).is_some() {
            return self.deprecated(format!(
                "Constant {} is deprecated since 8.5, as the mhash*() functions were deprecated",
                String::from_utf8_lossy(name)
            ));
        }
        Ok(())
    }

    fn declare_constant(&self, name: &[u8], declaration: ConstantDeclaration) {
        self.state::<ConstantDeclarations>().0.borrow_mut().insert(constant_key(name), Rc::new(declaration));
    }

    /// Where a `const` or `define()` constant came from; none for built-in ones.
    pub fn constant_declaration(&self, name: &[u8]) -> Option<Rc<ConstantDeclaration>> {
        self.state::<ConstantDeclarations>().0.borrow().get(&constant_key(name)).cloned()
    }
}

/// What reflection tells about a user constant besides its value.
pub struct ConstantDeclaration {
    pub attributes: Vec<Attribute>,
    pub file: Option<blitz_runtime::Str>,
}

#[derive(Default)]
struct ConstantDeclarations(RefCell<std::collections::HashMap<Vec<u8>, Rc<ConstantDeclaration>>>);

/// The word a name ends in that PHP is taking for itself, and the version
/// that says so of class names.
pub(crate) fn retiring_word(name: &[u8]) -> Option<(&'static str, &'static str)> {
    let last = name.rsplit(|&b| b == b'\\').next().unwrap_or(name);
    match last {
        b"_" => Some(("_", "8.4")),
        _ if last.eq_ignore_ascii_case(b"let") => Some(("let", "8.6")),
        _ if last.eq_ignore_ascii_case(b"is") => Some(("is", "8.6")),
        _ => None,
    }
}

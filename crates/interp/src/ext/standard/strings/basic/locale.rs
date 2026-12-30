//! `setlocale`, `localeconv` and `nl_langinfo`.
//!
//! Only the "C" and "C.UTF-8" locales are provided: the system's locales are
//! reached through the C library, which this interpreter does not call.
//!
//! Follows `ext/standard/string.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use std::cell::RefCell;

/// The categories, in the order of their numbers; `LC_ALL` comes after the
/// first six of them.
const CATEGORIES: [&str; 12] = [
    "LC_CTYPE", "LC_NUMERIC", "LC_TIME", "LC_COLLATE", "LC_MONETARY", "LC_MESSAGES", "LC_PAPER", "LC_NAME",
    "LC_ADDRESS", "LC_TELEPHONE", "LC_MEASUREMENT", "LC_IDENTIFICATION",
];
const LC_ALL: i64 = 6;

/// The locale of each category. PHP starts with `LC_CTYPE` at "C.UTF-8".
#[derive(Clone)]
struct Locales([&'static str; 12]);

impl Default for Locales {
    fn default() -> Locales {
        let mut all = ["C"; 12];
        all[0] = "C.UTF-8";
        Locales(all)
    }
}

#[derive(Default)]
struct Current(RefCell<Locales>);

impl Locales {
    /// The answer for a category number.
    fn name(&self, category: i64) -> Value {
        if category == LC_ALL {
            if self.0.iter().all(|&name| name == self.0[0]) {
                return Value::from(self.0[0]);
            }
            let parts: Vec<String> = CATEGORIES.iter().zip(self.0).map(|(c, name)| format!("{c}={name}")).collect();
            return Value::from(parts.join(";"));
        }
        usize::try_from(category).ok().and_then(|at| self.0.get(at)).map_or(Value::Bool(false), |&name| Value::from(name))
    }

    fn choose(&mut self, category: i64, name: &'static str) {
        if category == LC_ALL {
            self.0 = [name; 12];
        } else if let Some(slot) = usize::try_from(category).ok().and_then(|at| self.0.get_mut(at)) {
            *slot = name;
        }
    }
}

/// What `setlocale` has chosen, for a worker to put back after a request.
pub(crate) fn save(interp: &Interp) -> [&'static str; 12] {
    interp.state::<Current>().0.borrow().0
}

pub(crate) fn put_back(interp: &Interp, saved: [&'static str; 12]) {
    interp.state::<Current>().0.borrow_mut().0 = saved;
}

/// Whether `LC_CTYPE` is a UTF-8 locale.
pub(crate) fn utf8_ctype(interp: &Interp) -> bool {
    interp.state::<Current>().0.borrow().0[0] == "C.UTF-8"
}

pub fn register(table: &mut Table) {
    table.add("setlocale", setlocale);
    table.add("localeconv", localeconv);
    table.add("nl_langinfo", nl_langinfo);
}

/// The names are tried in turn; the first one that exists is returned.
fn setlocale(interp: &Interp, args: &mut Args) -> Result<Value> {
    let names = match args.get(1) {
        Value::Array(names) => {
            if args.len() > 2 {
                return Err(interp.argument_count_error(format!(
                    "setlocale() expects exactly 2 arguments when argument #2 ($locales) is an array, {} given",
                    args.len()
                )));
            }
            names.values().collect()
        }
        _ => args.rest(1),
    };
    let many = args.len() > 2;
    // The arguments are checked here, not where parameters are, all before
    // any is used.
    if interp.current_file_is_strict() && !matches!(args.get(1), Value::Array(_)) {
        for (position, name) in names.iter().enumerate() {
            if matches!(name, Value::String(_) | Value::Null) {
                continue;
            }
            let expected = match position {
                0 => "#2 ($locales) must be of type array|string|null".to_string(),
                _ => format!("#{} must be of type ?string", position + 2),
            };
            return Err(interp.type_error(format!("setlocale(): Argument {expected}, {} given", name.type_name())));
        }
    }
    for (position, name) in names.into_iter().enumerate() {
        if many && matches!(name, Value::Array(_)) {
            let text = format!("setlocale(): Argument #{} must be of type ?string, array given", position + 2);
            return Err(interp.type_error(text));
        }
        let name = interp.to_string(&name)?;
        if name.contains(&0) {
            let argument = match many {
                true => format!("#{}", position + 2),
                false => "#2 ($locales)".to_string(),
            };
            return Err(interp.value_error(format!("setlocale(): Argument {argument} must not contain any null bytes")));
        }
        if name.len() >= 255 {
            interp.warning("setlocale(): Specified locale name is too long")?;
            continue;
        }
        let category = args.int(0);
        let current = interp.state::<Current>();
        let chosen = match name.as_slice() {
            // "0" asks for the current locale.
            b"0" => return Ok(current.0.borrow().name(category)),
            // "" asks for the environment's.
            b"" | b"C" | b"POSIX" => "C",
            b"C.UTF-8" | b"C.utf8" => "C.UTF-8",
            _ => continue,
        };
        current.0.borrow_mut().choose(category, chosen);
        return Ok(current.0.borrow().name(category));
    }
    Ok(Value::Bool(false))
}

fn localeconv(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    let mut result = Array::new();
    let texts = [
        ("decimal_point", "."),
        ("thousands_sep", ""),
        ("int_curr_symbol", ""),
        ("currency_symbol", ""),
        ("mon_decimal_point", ""),
        ("mon_thousands_sep", ""),
        ("positive_sign", ""),
        ("negative_sign", ""),
    ];
    for (key, text) in texts {
        result.set_str(key, text);
    }
    // CHAR_MAX means "not specified".
    for key in [
        "int_frac_digits",
        "frac_digits",
        "p_cs_precedes",
        "p_sep_by_space",
        "n_cs_precedes",
        "n_sep_by_space",
        "p_sign_posn",
        "n_sign_posn",
    ] {
        result.set_str(key, Value::Int(127));
    }
    result.set_str("grouping", Array::new());
    result.set_str("mon_grouping", Array::new());
    Ok(Value::array(result))
}

/// The items of the "C" locale, under the numbers PHP's constants have.
fn nl_langinfo(_interp: &Interp, args: &mut Args) -> Result<Value> {
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
        "November", "December",
    ];
    let item = args.int(0);
    let text = match item {
        14 => "ANSI_X3.4-1968",
        65536 => ".",
        65537 => "",
        327680 => "^[yY]",
        327681 => "^[nN]",
        131072..=131078 => &DAYS[(item - 131072) as usize][..3],
        131079..=131085 => DAYS[(item - 131079) as usize],
        131086..=131097 => &MONTHS[(item - 131086) as usize][..3],
        131098..=131109 => MONTHS[(item - 131098) as usize],
        131110 => "AM",
        131111 => "PM",
        131112 => "%a %b %e %H:%M:%S %Y",
        131113 => "%m/%d/%y",
        131114 => "%H:%M:%S",
        131115 => "%I:%M:%S %p",
        262159 => "-",
        _ => return Ok(Value::Bool(false)),
    };
    Ok(Value::from(text))
}

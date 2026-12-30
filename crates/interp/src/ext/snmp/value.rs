//! A variable of an answer as a PHP value (`php_snmp_getvalue`).
//!
//! Follows `ext/snmp/snmp.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::warning;
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_netsnmp::Variable;
use blitz_runtime::{Array, Value};

const VALUE_PLAIN: i64 = 1;
const VALUE_OBJECT: i64 = 2;

pub fn value(interp: &Interp, args: &Args, variable: Variable, retrieval: i64) -> Result<Value> {
    let text = if retrieval & VALUE_PLAIN == 0 { library_text(interp, args, variable)? } else { plain(interp, args, variable)? };
    if retrieval & VALUE_OBJECT == 0 {
        return Ok(text);
    }
    let mut properties = Array::new();
    properties.set_str("type", Value::Int(i64::from(variable.kind())));
    properties.set_str("value", text);
    Ok(Value::Object(interp.new_std_class(properties)?))
}

/// As the library translates it. It does not say how much room it needs, so
/// the room is doubled until the text fits.
fn library_text(interp: &Interp, args: &Args, variable: Variable) -> Result<Value> {
    let mut room = 512;
    let mut wanted = variable.length().max(256);
    loop {
        if let Some(text) = variable.print(room) {
            return Ok(Value::str(text));
        }
        if wanted > 512 * 1024 {
            warning(interp, args, b"snprint_value() asks for a buffer more than 512k, Net-SNMP bug?")?;
            return Ok(Value::str(""));
        }
        wanted *= 2;
        room = wanted + 1;
    }
}

fn plain(interp: &Interp, args: &Args, variable: Variable) -> Result<Value> {
    Ok(match variable.kind() {
        // BIT STRING, OCTET STRING, Opaque.
        0x03 | 0x04 | 0x44 => Value::str(variable.bytes()),
        0x05 => Value::Null,
        0x06 => Value::str(blitz_netsnmp::print_oid(variable.object_id())),
        // IpAddress.
        0x40 => Value::str(variable.bytes().iter().take(4).map(u8::to_string).collect::<Vec<_>>().join(".")),
        // Counter, Gauge, TimeTicks, UInteger.
        0x41 | 0x42 | 0x43 | 0x47 => Value::str((variable.integer() as u64).to_string()),
        0x02 => Value::str(variable.integer().to_string()),
        // The Opaque float, double and 64-bit types.
        0x78 => Value::str(format!("{:.6}", variable.float())),
        0x79 => Value::str(format!("{:.6}", variable.double())),
        0x7a => Value::str((variable.counter64() as i64).to_string()),
        0x46 | 0x7b => Value::str(variable.counter64().to_string()),
        other => {
            warning(interp, args, format!("Unknown value type: {other}").as_bytes())?;
            Value::str("Unknown value type")
        }
    })
}

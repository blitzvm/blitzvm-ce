//! The `gmp_*` functions.

use super::numbers::{self, Round};
use super::{by_zero, create, held, parse, power, value_of, Held};
use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use num_bigint::{BigInt, BigUint, Sign};
use std::cell::RefCell;
use std::rc::Rc;

pub fn register(table: &mut Table) {
    table.add("gmp_init", gmp_init);
    table.add("gmp_import", gmp_import);
    table.add("gmp_export", gmp_export);
    table.add("gmp_intval", |i, a| Ok(Value::Int(numbers::low_int(&read(i, a, 0, "gmp_intval", "num")?))));
    table.add("gmp_strval", gmp_strval);
    table.add("gmp_add", |i, a| two(i, a, "gmp_add", |x, y| x + y));
    table.add("gmp_sub", |i, a| two(i, a, "gmp_sub", |x, y| x - y));
    table.add("gmp_mul", |i, a| two(i, a, "gmp_mul", |x, y| x * y));
    table.add("gmp_gcd", |i, a| two(i, a, "gmp_gcd", |x, y| numbers::gcd(&x, &y)));
    table.add("gmp_lcm", |i, a| two(i, a, "gmp_lcm", |x, y| numbers::lcm(&x, &y)));
    table.add("gmp_and", |i, a| two(i, a, "gmp_and", |x, y| x & y));
    table.add("gmp_or", |i, a| two(i, a, "gmp_or", |x, y| x | y));
    table.add("gmp_xor", |i, a| two(i, a, "gmp_xor", |x, y| x ^ y));
    table.add("gmp_neg", |i, a| one(i, a, "gmp_neg", |x| -x));
    table.add("gmp_abs", |i, a| one(i, a, "gmp_abs", |x| numbers::absolute(&x)));
    table.add("gmp_com", |i, a| one(i, a, "gmp_com", |x| -x - 1));
    table.add("gmp_div_q", |i, a| {
        let (quotient, _) = division(i, a, "gmp_div_q")?;
        create(i, quotient)
    });
    table.add("gmp_div", |i, a| {
        let (quotient, _) = division(i, a, "gmp_div")?;
        create(i, quotient)
    });
    table.add("gmp_div_r", |i, a| {
        let (_, remainder) = division(i, a, "gmp_div_r")?;
        create(i, remainder)
    });
    table.add("gmp_div_qr", |i, a| {
        let (quotient, remainder) = division(i, a, "gmp_div_qr")?;
        pair(i, quotient, remainder)
    });
    table.add("gmp_mod", |i, a| {
        let (x, y) = divisor(i, a, "gmp_mod", "Modulo by zero")?;
        create(i, numbers::modulo(&x, &y))
    });
    table.add("gmp_divexact", |i, a| {
        let (x, y) = divisor(i, a, "gmp_divexact", "Division by zero")?;
        create(i, x / y)
    });
    table.add("gmp_fact", gmp_fact);
    table.add("gmp_binomial", gmp_binomial);
    table.add("gmp_pow", gmp_pow);
    table.add("gmp_powm", gmp_powm);
    table.add("gmp_sqrt", |i, a| {
        let x = non_negative(i, a, "gmp_sqrt")?;
        create(i, x.sqrt())
    });
    table.add("gmp_sqrtrem", |i, a| {
        let x = non_negative(i, a, "gmp_sqrtrem")?;
        let root = x.sqrt();
        let rest = x - &root * &root;
        pair(i, root, rest)
    });
    table.add("gmp_root", |i, a| {
        let (x, nth) = root_arguments(i, a, "gmp_root")?;
        create(i, x.nth_root(nth))
    });
    table.add("gmp_rootrem", |i, a| {
        let (x, nth) = root_arguments(i, a, "gmp_rootrem")?;
        let root = x.nth_root(nth);
        let rest = x - power(i, &root, u64::from(nth))?;
        pair(i, root, rest)
    });
    table.add("gmp_perfect_square", |i, a| {
        Ok(Value::Bool(numbers::is_square(&read(i, a, 0, "gmp_perfect_square", "num")?)))
    });
    table.add("gmp_perfect_power", |i, a| {
        Ok(Value::Bool(numbers::is_power(&read(i, a, 0, "gmp_perfect_power", "num")?)))
    });
    table.add("gmp_prob_prime", |i, a| {
        let x = read(i, a, 0, "gmp_prob_prime", "num")?;
        let repetitions = if a.len() < 2 { 10 } else { a.int(1) };
        Ok(Value::Int(numbers::probable_prime(&x, repetitions)))
    });
    table.add("gmp_nextprime", |i, a| {
        let mut x = read(i, a, 0, "gmp_nextprime", "num")?.max(BigInt::from(1)) + 1;
        while numbers::probable_prime(&x, 10) == 0 {
            x += 1;
        }
        create(i, x)
    });
    table.add("gmp_gcdext", gmp_gcdext);
    table.add("gmp_invert", gmp_invert);
    table.add("gmp_jacobi", |i, a| symbol(i, a, "gmp_jacobi"));
    table.add("gmp_legendre", |i, a| symbol(i, a, "gmp_legendre"));
    table.add("gmp_kronecker", |i, a| symbol(i, a, "gmp_kronecker"));
    table.add("gmp_cmp", |i, a| {
        let (x, y) = both(i, a, "gmp_cmp")?;
        Ok(Value::Int(x.cmp(&y) as i64))
    });
    table.add("gmp_sign", |i, a| {
        Ok(Value::Int(match read(i, a, 0, "gmp_sign", "num")?.sign() {
            Sign::Minus => -1,
            Sign::NoSign => 0,
            Sign::Plus => 1,
        }))
    });
    table.add("gmp_random_seed", gmp_random_seed);
    table.add("gmp_random_bits", gmp_random_bits);
    table.add("gmp_random_range", gmp_random_range);
    table.add("gmp_setbit", |i, a| {
        let set = a.len() < 3 || a.bool(2);
        change_bit(i, a, "gmp_setbit", set)
    });
    table.add("gmp_clrbit", |i, a| change_bit(i, a, "gmp_clrbit", false));
    table.add("gmp_testbit", |i, a| {
        let x = read(i, a, 0, "gmp_testbit", "num")?;
        let index = bit_index(i, a, "gmp_testbit")?;
        Ok(Value::Bool(x.bit(index)))
    });
    table.add("gmp_scan0", |i, a| scan(i, a, "gmp_scan0", false));
    table.add("gmp_scan1", |i, a| scan(i, a, "gmp_scan1", true));
    table.add("gmp_popcount", |i, a| {
        let x = read(i, a, 0, "gmp_popcount", "num")?;
        Ok(Value::Int(if x.sign() == Sign::Minus { -1 } else { ones(x.magnitude()) }))
    });
    table.add("gmp_hamdist", |i, a| {
        let (x, y) = both(i, a, "gmp_hamdist")?;
        if (x.sign() == Sign::Minus) != (y.sign() == Sign::Minus) {
            return Ok(Value::Int(-1));
        }
        // Of two negative numbers the differing bits are those of their
        // complements.
        let differing = x ^ y;
        Ok(Value::Int(ones(differing.magnitude())))
    });
}

fn ones(value: &BigUint) -> i64 {
    value.iter_u64_digits().map(|digit| i64::from(digit.count_ones())).sum()
}

fn argument_error(interp: &Interp, function: &str, number: usize, name: &str, text: &str) -> Unwind {
    interp.value_error(format!("{function}(): Argument #{number} (${name}) {text}"))
}

/// A `GMP|string|int` argument.
fn read(interp: &Interp, args: &Args, index: usize, function: &str, name: &str) -> Result<BigInt> {
    let value = args.get(index);
    if let Some(held) = held(&value) {
        return Ok(held.0.borrow().clone());
    }
    match &value {
        Value::Int(i) => return Ok(BigInt::from(*i)),
        Value::String(text) => {
            return parse(text, 0)
                .ok_or_else(|| argument_error(interp, function, index + 1, name, "is not an integer string"));
        }
        // `zend_parse_arg_long_weak`, outside strict mode.
        Value::Null | Value::Bool(_) | Value::Float(_) if !interp.current_file_is_strict() => {
            let fits = match value {
                Value::Float(f) => f >= i64::MIN as f64 && f < i64::MAX as f64,
                _ => true,
            };
            if fits {
                if value.is_null() {
                    interp.deprecated(format!(
                        "{function}(): Passing null to parameter #{} (${name}) of type GMP|string|int is deprecated",
                        index + 1
                    ))?;
                }
                return Ok(BigInt::from(interp.int_operand(&value)?));
            }
        }
        _ => {}
    }
    Err(interp.type_error(format!(
        "{function}(): Argument #{} (${name}) must be of type GMP|string|int, {} given",
        index + 1,
        value.type_name()
    )))
}

fn both(interp: &Interp, args: &Args, function: &str) -> Result<(BigInt, BigInt)> {
    Ok((read(interp, args, 0, function, "num1")?, read(interp, args, 1, function, "num2")?))
}

fn one(interp: &Interp, args: &mut Args, function: &str, operation: fn(BigInt) -> BigInt) -> Result<Value> {
    let x = read(interp, args, 0, function, "num")?;
    create(interp, operation(x))
}

fn two(interp: &Interp, args: &mut Args, function: &str, operation: fn(BigInt, BigInt) -> BigInt) -> Result<Value> {
    let (x, y) = both(interp, args, function)?;
    create(interp, operation(x, y))
}

fn pair(interp: &Interp, first: BigInt, second: BigInt) -> Result<Value> {
    let mut out = Array::new();
    out.push(create(interp, first)?);
    out.push(create(interp, second)?);
    Ok(Value::array(out))
}

/// Two arguments of which the second is not zero.
fn divisor(interp: &Interp, args: &Args, function: &str, message: &str) -> Result<(BigInt, BigInt)> {
    let (x, y) = both(interp, args, function)?;
    if y.sign() == Sign::NoSign {
        return Err(by_zero(interp, &format!("{function}(): Argument #2 ($num2) {message}")));
    }
    Ok((x, y))
}

fn division(interp: &Interp, args: &Args, function: &str) -> Result<(BigInt, BigInt)> {
    let (x, y) = divisor(interp, args, function, "Division by zero")?;
    let round = match if args.len() < 3 { 0 } else { args.int(2) } {
        0 => Round::Zero,
        1 => Round::Up,
        2 => Round::Down,
        _ => {
            let text = "must be one of GMP_ROUND_ZERO, GMP_ROUND_PLUSINF, or GMP_ROUND_MINUSINF";
            return Err(argument_error(interp, function, 3, "rounding_mode", text));
        }
    };
    Ok(numbers::divide(&x, &y, round))
}

pub fn check_base(interp: &Interp, base: i64, function: &str) -> Result<u32> {
    if base != 0 && !(2..=62).contains(&base) {
        return Err(argument_error(interp, function, 2, "base", "must be 0 or between 2 and 62"));
    }
    Ok(base as u32)
}

/// The argument of `gmp_init` and of the constructor.
pub fn initial(interp: &Interp, value: &Value, base: u32, function: &str) -> Result<BigInt> {
    match value {
        Value::String(text) => parse(text, base)
            .ok_or_else(|| argument_error(interp, function, 1, "num", "is not an integer string")),
        Value::Int(i) => Ok(BigInt::from(*i)),
        Value::Float(_) => Ok(BigInt::from(interp.int_operand(value)?)),
        Value::Bool(b) => Ok(BigInt::from(i64::from(*b))),
        Value::Null => Ok(BigInt::from(0)),
        Value::Object(object) if held(value).is_some() => Ok(value_of(object)),
        _ => Err(interp.type_error(format!(
            "{function}(): Argument #1 ($num) must be of type string|int, {} given",
            value.type_name()
        ))),
    }
}

fn gmp_init(interp: &Interp, args: &mut Args) -> Result<Value> {
    let base = if args.len() < 2 { 0 } else { args.int(1) };
    let base = check_base(interp, base, "gmp_init")?;
    let value = initial(interp, &args.get(0), base, "gmp_init")?;
    create(interp, value)
}

fn gmp_strval(interp: &Interp, args: &mut Args) -> Result<Value> {
    let x = read(interp, args, 0, "gmp_strval", "num")?;
    let base = if args.len() < 2 { 10 } else { args.int(1) };
    if base < 2 && base > -2 || !(-36..=62).contains(&base) {
        return Err(argument_error(interp, "gmp_strval", 2, "base", "must be between 2 and 62, or -2 and -36"));
    }
    Ok(Value::str(numbers::write(&x, base)))
}

/// The order of the words and of the bytes in a word, from the flags of
/// `gmp_import` and `gmp_export`: whether the lowest comes first.
fn layout(interp: &Interp, function: &str, size: i64, flags: i64) -> Result<(bool, bool)> {
    if size < 1 {
        return Err(argument_error(interp, function, 2, "word_size", "must be greater than or equal to 1"));
    }
    let lowest_word = match flags & 3 {
        2 => true,
        0 | 1 => false,
        _ => return Err(argument_error(interp, function, 3, "flags", "cannot use multiple word order options")),
    };
    let lowest_byte = match flags & 28 {
        4 => true,
        8 => false,
        0 | 16 => cfg!(target_endian = "little"),
        _ => return Err(argument_error(interp, function, 3, "flags", "cannot use multiple endian options")),
    };
    Ok((lowest_word, lowest_byte))
}

fn gmp_import(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(0);
    let size = if args.len() < 2 { 1 } else { args.int(1) };
    let flags = if args.len() < 3 { 17 } else { args.int(2) };
    let (lowest_word, lowest_byte) = layout(interp, "gmp_import", size, flags)?;
    if data.len() as u64 % size as u64 != 0 {
        let text = "must be a multiple of argument #2 ($word_size)";
        return Err(argument_error(interp, "gmp_import", 1, "data", text));
    }
    let mut words: Vec<Vec<u8>> = data.chunks(size as usize).map(<[u8]>::to_vec).collect();
    if lowest_word {
        words.reverse();
    }
    if lowest_byte {
        words.iter_mut().for_each(|word| word.reverse());
    }
    create(interp, BigInt::from(BigUint::from_bytes_be(&words.concat())))
}

fn gmp_export(interp: &Interp, args: &mut Args) -> Result<Value> {
    let x = read(interp, args, 0, "gmp_export", "num")?;
    let size = if args.len() < 2 { 1 } else { args.int(1) };
    let flags = if args.len() < 3 { 17 } else { args.int(2) };
    let (lowest_word, lowest_byte) = layout(interp, "gmp_export", size, flags)?;
    if x.sign() == Sign::NoSign {
        return Ok(Value::from(""));
    }
    if size > i64::MAX / 4 {
        return Err(argument_error(interp, "gmp_export", 2, "word_size", "is too large for argument #1 ($num)"));
    }
    let mut bytes = x.magnitude().to_bytes_be();
    let size = size as usize;
    let length = bytes.len().div_ceil(size).saturating_mul(size);
    interp.check_allocation(length)?;
    bytes.splice(0..0, std::iter::repeat_n(0, length - bytes.len()));
    let mut words: Vec<Vec<u8>> = bytes.chunks(size).map(<[u8]>::to_vec).collect();
    if lowest_word {
        words.reverse();
    }
    if lowest_byte {
        words.iter_mut().for_each(|word| word.reverse());
    }
    Ok(Value::str(words.concat()))
}

fn gmp_fact(interp: &Interp, args: &mut Args) -> Result<Value> {
    let x = read(interp, args, 0, "gmp_fact", "num")?;
    let Ok(n) = u64::try_from(&x) else {
        let text = format!("must be between 0 and {}", u64::MAX);
        return Err(argument_error(interp, "gmp_fact", 1, "num", &text));
    };
    // The result has about n times the bits of n.
    let bits = n.saturating_mul(u64::from(64 - n.leading_zeros()));
    interp.check_allocation(usize::try_from(bits / 8).unwrap_or(usize::MAX))?;
    create(interp, (2..=n).fold(BigInt::from(1), |product, i| product * i))
}

fn gmp_binomial(interp: &Interp, args: &mut Args) -> Result<Value> {
    let n = read(interp, args, 0, "gmp_binomial", "n")?;
    let Ok(k) = u64::try_from(args.int(1)) else {
        let text = format!("must be between 0 and {}", u64::MAX);
        return Err(argument_error(interp, "gmp_binomial", 2, "k", &text));
    };
    interp.check_allocation(usize::try_from(k.saturating_mul(n.bits()) / 8).unwrap_or(usize::MAX))?;
    create(interp, numbers::binomial(&n, k))
}

fn gmp_pow(interp: &Interp, args: &mut Args) -> Result<Value> {
    let base = read(interp, args, 0, "gmp_pow", "num")?;
    let Ok(exponent) = u64::try_from(args.int(1)) else {
        let text = format!("must be between 0 and {}", u64::MAX);
        return Err(argument_error(interp, "gmp_pow", 2, "exponent", &text));
    };
    let result = power(interp, &base, exponent)?;
    create(interp, result)
}

fn gmp_powm(interp: &Interp, args: &mut Args) -> Result<Value> {
    let base = read(interp, args, 0, "gmp_powm", "num")?;
    let exponent = read(interp, args, 1, "gmp_powm", "exponent")?;
    let modulus = read(interp, args, 2, "gmp_powm", "modulus")?;
    if exponent.sign() == Sign::Minus {
        return Err(argument_error(interp, "gmp_powm", 2, "exponent", "must be greater than or equal to 0"));
    }
    if modulus.sign() == Sign::NoSign {
        return Err(by_zero(interp, "gmp_powm(): Argument #3 ($modulus) Modulo by zero"));
    }
    let modulus = numbers::absolute(&modulus);
    create(interp, numbers::modulo(&base, &modulus).modpow(&exponent, &modulus))
}

fn non_negative(interp: &Interp, args: &Args, function: &str) -> Result<BigInt> {
    let x = read(interp, args, 0, function, "num")?;
    if x.sign() == Sign::Minus {
        return Err(argument_error(interp, function, 1, "num", "must be greater than or equal to 0"));
    }
    Ok(x)
}

fn root_arguments(interp: &Interp, args: &Args, function: &str) -> Result<(BigInt, u32)> {
    let x = read(interp, args, 0, function, "num")?;
    let nth = args.int(1);
    if nth <= 0 {
        let text = format!("must be between 1 and {}", u64::MAX);
        return Err(argument_error(interp, function, 2, "nth", &text));
    }
    if nth % 2 == 0 && x.sign() == Sign::Minus {
        return Err(argument_error(interp, function, 2, "nth", "must be odd if argument #1 ($num) is negative"));
    }
    // Beyond the number of bits every root is 1; its parity stays.
    let nth = u32::try_from(nth).unwrap_or(u32::MAX - u32::from(nth % 2 == 0));
    Ok((x, nth))
}

fn gmp_gcdext(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (x, y) = both(interp, args, "gmp_gcdext")?;
    let (g, s, t) = numbers::gcd_extended(&x, &y);
    let mut out = Array::new();
    out.set_str("g", create(interp, g)?);
    out.set_str("s", create(interp, s)?);
    out.set_str("t", create(interp, t)?);
    Ok(Value::array(out))
}

fn gmp_invert(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (x, y) = both(interp, args, "gmp_invert")?;
    if y.sign() == Sign::NoSign {
        return Err(by_zero(interp, "Division by zero"));
    }
    match numbers::invert(&x, &y) {
        Some(inverse) => create(interp, inverse),
        None => Ok(Value::Bool(false)),
    }
}

fn symbol(interp: &Interp, args: &mut Args, function: &str) -> Result<Value> {
    let (x, y) = both(interp, args, function)?;
    Ok(Value::Int(numbers::kronecker(&x, &y)))
}

/// The state of the generator (splitmix64); a script that seeds it gets the
/// same numbers each time, though not those of libgmp.
#[derive(Default)]
struct Random(RefCell<Option<u64>>);

fn random_below_bits(interp: &Interp, bits: u64) -> Result<BigUint> {
    let state: Rc<Random> = interp.state();
    let seed = *state.0.borrow();
    let mut seed = match seed {
        Some(seed) => seed,
        None => {
            let bytes = crate::ext::random::system_bytes(interp, 8)?;
            bytes.iter().fold(0, |seed, &byte| seed << 8 | u64::from(byte))
        }
    };
    interp.check_allocation((bits / 8) as usize)?;
    let mut bytes = Vec::with_capacity((bits / 8) as usize + 8);
    while (bytes.len() as u64) * 8 < bits {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut word = seed;
        word = (word ^ (word >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        word = (word ^ (word >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        bytes.extend_from_slice(&(word ^ (word >> 31)).to_le_bytes());
    }
    *state.0.borrow_mut() = Some(seed);
    let excess = bytes.len() as u64 * 8 - bits;
    Ok(BigUint::from_bytes_le(&bytes) >> excess)
}

fn gmp_random_seed(interp: &Interp, args: &mut Args) -> Result<Value> {
    let seed = read(interp, args, 0, "gmp_random_seed", "seed")?;
    let state: Rc<Random> = interp.state();
    *state.0.borrow_mut() = Some(numbers::low_int(&seed) as u64);
    Ok(Value::Null)
}

fn gmp_random_bits(interp: &Interp, args: &mut Args) -> Result<Value> {
    let bits = args.int(0);
    if !(1..=i64::from(i32::MAX)).contains(&bits) {
        let text = format!("must be between 1 and {}", i32::MAX);
        return Err(argument_error(interp, "gmp_random_bits", 1, "bits", &text));
    }
    let value = random_below_bits(interp, bits as u64)?;
    create(interp, value.into())
}

fn gmp_random_range(interp: &Interp, args: &mut Args) -> Result<Value> {
    let min = read(interp, args, 0, "gmp_random_range", "min")?;
    let max = read(interp, args, 1, "gmp_random_range", "max")?;
    if max <= min {
        let text = "must be less than argument #2 ($max)";
        return Err(argument_error(interp, "gmp_random_range", 1, "min", text));
    }
    let span = (&max - &min + 1u32).magnitude().clone();
    // Numbers of as many bits until one falls in the range.
    loop {
        let value = random_below_bits(interp, span.bits())?;
        if value < span {
            return create(interp, min + BigInt::from(value));
        }
    }
}

fn bit_index(interp: &Interp, args: &Args, function: &str) -> Result<u64> {
    let index = args.int(1);
    if index < 0 || index / 64 >= i64::from(i32::MAX) {
        let text = format!("must be between 0 and {} * 64", i32::MAX);
        let name = if function.starts_with("gmp_scan") { "start" } else { "index" };
        return Err(argument_error(interp, function, 2, name, &text));
    }
    Ok(index as u64)
}

fn change_bit(interp: &Interp, args: &mut Args, function: &str, set: bool) -> Result<Value> {
    let index = bit_index(interp, args, function)?;
    let Some(held): Option<Rc<Held>> = held(&args.get(0)) else { return Ok(Value::Null) };
    interp.check_allocation((index / 8) as usize)?;
    held.0.borrow_mut().set_bit(index, set);
    Ok(Value::Null)
}

/// The first bit from `start` that is `wanted`; -1 when there is none.
fn scan(interp: &Interp, args: &mut Args, function: &str, wanted: bool) -> Result<Value> {
    let x = read(interp, args, 0, function, "num1")?;
    let mut index = bit_index(interp, args, function)?;
    let negative = x.sign() == Sign::Minus;
    while index <= x.bits() {
        if x.bit(index) == wanted {
            return Ok(Value::Int(index as i64));
        }
        index += 1;
    }
    // Above the number every bit is that of its sign.
    Ok(Value::Int(if negative == wanted { index as i64 } else { -1 }))
}

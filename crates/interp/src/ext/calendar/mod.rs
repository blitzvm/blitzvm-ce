//! The calendar extension.
//!
//! Ported from php-src `ext/calendar` (`calendar.c`, `easter.c`, `cal_unix.c`),
//! BSD-3-Clause, see THIRD_PARTY_NOTICES.md. The date of Easter is based, as in
//! `easter.c`, on code by Simon Kershaw.

mod days;
mod jewish;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use days::Date;

pub const EXTENSION: Extension = Extension {
    name: "calendar",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: "",
    constants: include_str!("constants.tsv"),
    ini: &[],
    owns: |name| {
        name.starts_with("cal_")
            || name.starts_with("easter_")
            || name.starts_with("jd") || name.ends_with("tojd")
    },
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

struct Calendar {
    name: &'static str,
    symbol: &'static str,
    to_day: fn(i64, i64, i64) -> i64,
    from_day: fn(i64) -> Date,
    months: &'static [&'static str],
    short_months: &'static [&'static str],
    longest_month: i64,
}

/// In the order of the `CAL_*` numbers.
const CALENDARS: [Calendar; 4] = [
    Calendar {
        name: "Gregorian",
        symbol: "CAL_GREGORIAN",
        to_day: days::from_gregorian,
        from_day: days::gregorian,
        months: &days::MONTHS,
        short_months: &days::MONTHS_SHORT,
        longest_month: 31,
    },
    Calendar {
        name: "Julian",
        symbol: "CAL_JULIAN",
        to_day: days::from_julian,
        from_day: days::julian,
        months: &days::MONTHS,
        short_months: &days::MONTHS_SHORT,
        longest_month: 31,
    },
    Calendar {
        name: "Jewish",
        symbol: "CAL_JEWISH",
        to_day: jewish::from_jewish,
        from_day: jewish::jewish,
        months: &jewish::MONTHS_LEAP,
        short_months: &jewish::MONTHS_LEAP,
        longest_month: 30,
    },
    Calendar {
        name: "French",
        symbol: "CAL_FRENCH",
        to_day: days::from_french,
        from_day: days::french,
        months: &days::FRENCH_MONTHS,
        short_months: &days::FRENCH_MONTHS,
        longest_month: 30,
    },
];
const JEWISH: i64 = 2;
const FRENCH: i64 = 3;

fn register(table: &mut Table) {
    table.add("cal_info", cal_info);
    table.add("cal_days_in_month", cal_days_in_month);
    table.add("cal_to_jd", cal_to_jd);
    table.add("cal_from_jd", cal_from_jd);
    table.add("jdtogregorian", |_, args| Ok(written(days::gregorian(args.int(0)))));
    table.add("jdtojulian", |_, args| Ok(written(days::julian(args.int(0)))));
    table.add("jdtofrench", |_, args| Ok(written(days::french(args.int(0)))));
    table.add("jdtojewish", jdtojewish);
    table.add("gregoriantojd", |_, args| Ok(Value::Int(days::from_gregorian(args.int(2), args.int(0), args.int(1)))));
    table.add("juliantojd", |_, args| Ok(Value::Int(days::from_julian(args.int(2), args.int(0), args.int(1)))));
    table.add("frenchtojd", |_, args| Ok(Value::Int(days::from_french(args.int(2), args.int(0), args.int(1)))));
    table.add("jewishtojd", jewishtojd);
    table.add("jddayofweek", jddayofweek);
    table.add("jdmonthname", jdmonthname);
    table.add("easter_date", easter_date);
    table.add("easter_days", easter_days);
    table.add("unixtojd", unixtojd);
    table.add("jdtounix", jdtounix);
}

/// `month/day/year`
fn written(date: Date) -> Value {
    Value::from(format!("{}/{}/{}", date.month, date.day, date.year).as_str())
}

/// The calendar numbered by argument `number` of `function`.
fn calendar(interp: &Interp, id: i64, function: &str, number: usize) -> Result<&'static Calendar> {
    usize::try_from(id).ok().and_then(|id| CALENDARS.get(id)).ok_or_else(|| {
        interp.value_error(format!("{function}(): Argument #{number} ($calendar) must be a valid calendar ID"))
    })
}

fn check_month(interp: &Interp, month: i64, function: &str) -> Result<()> {
    if month <= 0 || month > i64::from(i32::MAX) - 1 {
        return Err(interp.value_error(format!(
            "{function}(): Argument #2 ($month) must be between 1 and {}",
            i32::MAX - 1
        )));
    }
    Ok(())
}

fn check_year(interp: &Interp, year: i64, function: &str, number: usize) -> Result<()> {
    if year > i64::from(i32::MAX) - 1 {
        return Err(interp.value_error(format!(
            "{function}(): Argument #{number} ($year) must be less than {}",
            i32::MAX - 1
        )));
    }
    Ok(())
}

fn info(calendar: &Calendar) -> Value {
    let named = |names: &[&str]| {
        let mut out = Array::new();
        for (month, name) in names.iter().enumerate().skip(1) {
            out.set(blitz_runtime::Key::Int(month as i64), Value::from(*name));
        }
        Value::array(out)
    };
    let mut out = Array::new();
    out.set_str("months", named(calendar.months));
    out.set_str("abbrevmonths", named(calendar.short_months));
    out.set_str("maxdaysinmonth", calendar.longest_month);
    out.set_str("calname", Value::from(calendar.name));
    out.set_str("calsymbol", Value::from(calendar.symbol));
    Value::array(out)
}

fn cal_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let id = if args.len() == 0 { -1 } else { args.int(0) };
    if id == -1 {
        let mut all = Array::new();
        for calendar in &CALENDARS {
            all.push(info(calendar));
        }
        return Ok(Value::array(all));
    }
    Ok(info(calendar(interp, id, "cal_info", 1)?))
}

fn cal_days_in_month(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (id, month, year) = (args.int(0), args.int(1), args.int(2));
    let calendar = calendar(interp, id, "cal_days_in_month", 1)?;
    check_month(interp, month, "cal_days_in_month")?;
    check_year(interp, year, "cal_days_in_month", 3)?;
    let start = (calendar.to_day)(year, month, 1);
    if start == 0 {
        return Err(interp.value_error("Invalid date"));
    }
    let mut next = (calendar.to_day)(year, month + 1, 1);
    if next == 0 {
        next = (calendar.to_day)(if year == -1 { 1 } else { year + 1 }, 1, 1);
        if id == FRENCH && next == 0 {
            // The French calendar ends on 0014-13-05.
            next = 2380953;
        }
    }
    Ok(Value::Int(next - start))
}

fn cal_to_jd(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (id, month, day, year) = (args.int(0), args.int(1), args.int(2), args.int(3));
    let calendar = calendar(interp, id, "cal_to_jd", 1)?;
    check_month(interp, month, "cal_to_jd")?;
    if i32::try_from(day).is_err() {
        return Err(interp.value_error(format!(
            "cal_to_jd(): Argument #3 ($day) must be between {} and {}",
            i32::MIN,
            i32::MAX
        )));
    }
    check_year(interp, year, "cal_to_jd", 4)?;
    Ok(Value::Int((calendar.to_day)(year, month, day)))
}

fn cal_from_jd(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (number, id) = (args.int(0), args.int(1));
    let calendar = calendar(interp, id, "cal_from_jd", 2)?;
    let date = (calendar.from_day)(number);
    let mut out = Array::new();
    out.set_str("date", written(date));
    out.set_str("month", date.month);
    out.set_str("day", date.day);
    out.set_str("year", date.year);
    if id != JEWISH || date.year > 0 {
        let weekday = days::weekday(number);
        out.set_str("dow", weekday as i64);
        out.set_str("abbrevdayname", Value::from(days::WEEKDAYS_SHORT[weekday]));
        out.set_str("dayname", Value::from(days::WEEKDAYS[weekday]));
    } else {
        out.set_str("dow", Value::Null);
        out.set_str("abbrevdayname", Value::from(""));
        out.set_str("dayname", Value::from(""));
    }
    let (short, long) = if id == JEWISH {
        let name = jewish::month_name(date.year, date.month);
        (name, name)
    } else {
        (calendar.short_months[date.month as usize], calendar.months[date.month as usize])
    };
    out.set_str("abbrevmonth", Value::from(short));
    out.set_str("monthname", Value::from(long));
    Ok(Value::array(out))
}

fn jdtojewish(interp: &Interp, args: &mut Args) -> Result<Value> {
    let number = args.int(0);
    let date = jewish::jewish(number);
    if args.len() < 2 || !args.bool(1) {
        return Ok(written(date));
    }
    if date.year <= 0 || date.year > 9999 {
        return Err(interp.value_error("Year out of range (0-9999)"));
    }
    let flags = if args.len() < 3 { 0 } else { args.int(2) };
    let mut text = jewish::hebrew_number(date.day, flags);
    text.push(b' ');
    text.extend_from_slice(jewish::hebrew_month_name(date.year, date.month));
    text.push(b' ');
    text.extend(jewish::hebrew_number(date.year, flags));
    Ok(Value::str(text))
}

fn jewishtojd(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (month, day, year) = (args.int(0), args.int(1), args.int(2));
    if i32::try_from(year).is_err() {
        return Err(interp.value_error(format!(
            "jewishtojd(): Argument #3 ($year) must be between {} and {}",
            i32::MIN,
            i32::MAX
        )));
    }
    Ok(Value::Int(jewish::from_jewish(year, month, day)))
}

fn jddayofweek(_: &Interp, args: &mut Args) -> Result<Value> {
    let weekday = days::weekday(args.int(0));
    let mode = if args.len() < 2 { 0 } else { args.int(1) };
    Ok(match mode {
        1 => Value::from(days::WEEKDAYS[weekday]),
        2 => Value::from(days::WEEKDAYS_SHORT[weekday]),
        _ => Value::Int(weekday as i64),
    })
}

fn jdmonthname(_: &Interp, args: &mut Args) -> Result<Value> {
    let (number, mode) = (args.int(0), args.int(1));
    let name = match mode {
        1 => days::MONTHS[days::gregorian(number).month as usize],
        2 => days::MONTHS_SHORT[days::julian(number).month as usize],
        3 => days::MONTHS[days::julian(number).month as usize],
        4 => {
            let date = jewish::jewish(number);
            jewish::month_name(date.year, date.month)
        }
        5 => days::FRENCH_MONTHS[days::french(number).month as usize],
        _ => days::MONTHS_SHORT[days::gregorian(number).month as usize],
    };
    Ok(Value::from(name))
}

/// The days from the 21st of March to Easter, and the year asked for.
fn easter(interp: &Interp, args: &mut Args, function: &str, as_time: bool) -> Result<(i64, i64)> {
    let year = match args.get(0) {
        Value::Null => {
            let now = interp.call_value(&Value::from("date"), vec![Value::from("Y")])?;
            blitz_runtime::convert::to_int(&now)
        }
        _ => args.int(0),
    };
    let method = if args.len() < 2 { 0 } else { args.int(1) };
    let problem = |text: String| interp.value_error(format!("{function}(): Argument #1 ($year) {text}"));
    let last = i64::MAX / 5 * 4;
    if year <= 0 || year > last {
        return Err(problem(format!("must be between 1 and {last}")));
    }
    if as_time && year < 1970 {
        return Err(problem("must be a year after 1970 (inclusive)".to_string()));
    }
    if as_time && year > 2_000_000_000 {
        return Err(problem("must be a year before 2.000.000.000 (inclusive)".to_string()));
    }
    let (roman, always_gregorian, always_julian) = (method == 1, method == 2, method == 3);
    let julian = year <= 1582 && !always_gregorian
        || (1583..=1752).contains(&year) && !roman && !always_gregorian
        || always_julian;
    let golden: i64 = year % 19 + 1;
    let (sunday, mut full_moon) = if julian {
        ((year + year / 4 + 5).rem_euclid(7), (3 - 11 * golden - 7).rem_euclid(30))
    } else {
        let solar = (year - 1600) / 100 - (year - 1600) / 400;
        let lunar = ((year - 1400) / 100 * 8) / 25;
        ((year + year / 4 - year / 100 + year / 400).rem_euclid(7), (3 - 11 * golden + solar - lunar).rem_euclid(30))
    };
    if full_moon == 29 || full_moon == 28 && golden > 11 {
        full_moon -= 1;
    }
    Ok((full_moon + (4 - full_moon - sunday).rem_euclid(7) + 1, year))
}

fn easter_days(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(easter(interp, args, "easter_days", false)?.0))
}

fn easter_date(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (after, year) = easter(interp, args, "easter_date", true)?;
    let (month, day) = if after < 11 { (3, after + 21) } else { (4, after - 10) };
    let midnight = [0, 0, 0, month, day, year].map(Value::Int).to_vec();
    interp.call_value(&Value::from("mktime"), midnight)
}

fn unixtojd(interp: &Interp, args: &mut Args) -> Result<Value> {
    let time = match args.get(0) {
        Value::Null => None,
        _ => Some(args.int(0)),
    };
    if time.is_some_and(|time| time < 0) {
        return Err(interp.value_error("unixtojd(): Argument #1 ($timestamp) must be greater than or equal to 0"));
    }
    let mut date_args = vec![Value::from("Y n j")];
    date_args.extend(time.map(Value::Int));
    let text = interp.call_value(&Value::from("date"), date_args)?;
    let text = interp.to_string(&text)?;
    let mut fields = text.split(|&b| b == b' ').map(|field| std::str::from_utf8(field).ok()?.parse::<i64>().ok());
    Ok(match (fields.next().flatten(), fields.next().flatten(), fields.next().flatten()) {
        (Some(year), Some(month), Some(day)) => Value::Int(days::from_gregorian(year, month, day)),
        _ => Value::Bool(false),
    })
}

fn jdtounix(interp: &Interp, args: &mut Args) -> Result<Value> {
    const EPOCH: i64 = 2440588;
    const SECONDS_PER_DAY: i64 = 24 * 3600;
    let day = args.int(0);
    if day < EPOCH || day - EPOCH > i64::MAX / SECONDS_PER_DAY {
        return Err(interp.value_error(format!(
            "jdtounix(): Argument #1 ($julian_day) jday must be between 2440588 and {}",
            i64::MAX / SECONDS_PER_DAY + EPOCH
        )));
    }
    Ok(Value::Int((day - EPOCH) * SECONDS_PER_DAY))
}

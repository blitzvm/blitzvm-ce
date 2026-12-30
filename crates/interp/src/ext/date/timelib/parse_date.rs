//! `strtotime`'s grammar. A text is a series of tokens (a date, a time, a zone,
//! relative words); the rules are timelib's, in its order.
//
// A close port of `parse_date.re` of timelib, Copyright (c) 2015-2023
// Derick Rethans and contributors, under the MIT License (see
// THIRD_PARTY_NOTICES.md).

use super::calendar::{daynr_from_weeknr, valid_date, valid_time};
use super::parse_zone::parse_zone;
use super::scan::{Cursor, Grammar, Messages, Unit};
use super::*;

const DEFINITIONS: &[(&str, &str)] = &[
    ("nbsp", r"\xc2\xa0"),
    ("nnbsp", r"\xe2\x80\xaf"),
    ("space", r"[ \t]+|(?:{nbsp})+|(?:{nnbsp})+"),
    ("frac", r"\.[0-9]+"),
    ("hour24", r"[01]?[0-9]|2[0-4]"),
    ("hour24lz", r"[01][0-9]|2[0-4]"),
    ("hour12", r"0?[1-9]|1[0-2]"),
    ("minute", r"[0-5]?[0-9]"),
    ("minutelz", r"[0-5][0-9]"),
    ("second", r"{minute}|60"),
    ("secondlz", r"{minutelz}|60"),
    ("meridian", r"[AaPp]\.?[Mm]\.?[\x00\t ]"),
    ("tz", r"\(?[A-Za-z]{1,6}\)?|[A-Z][a-z]+(?:[_/\-][A-Za-z]+)+"),
    ("tzcorrection", r"(?:GMT)?[+\-](?:{hour24}(?::?{minute})?|{hour24lz}{minutelz}{secondlz}|{hour24lz}:{minutelz}:{secondlz})"),
    ("daysuf", r"st|nd|rd|th"),
    ("month", r"0?[0-9]|1[0-2]"),
    ("day", r"(?:[0-2]?[0-9]|3[01]){daysuf}?"),
    ("year", r"[0-9]{1,4}"),
    ("year2", r"[0-9]{2}"),
    ("year4", r"[0-9]{4}"),
    ("year4withsign", r"[+\-]?[0-9]{4}"),
    ("yearx", r"[+\-][0-9]{5,19}"),
    ("dayofyear", r"00[1-9]|0[1-9][0-9]|[1-2][0-9][0-9]|3[0-5][0-9]|36[0-6]"),
    ("weekofyear", r"0[1-9]|[1-4][0-9]|5[0-3]"),
    ("monthlz", r"0[0-9]|1[0-2]"),
    ("daylz", r"0[0-9]|[1-2][0-9]|3[01]"),
    ("dayfulls", r"(?i:sundays|mondays|tuesdays|wednesdays|thursdays|fridays|saturdays)"),
    ("dayfull", r"(?i:sunday|monday|tuesday|wednesday|thursday|friday|saturday)"),
    ("dayabbr", r"(?i:sun|mon|tue|wed|thu|fri|sat)"),
    ("daytext", r"{dayfulls}|{dayfull}|{dayabbr}|(?i:weekdays|weekday)"),
    ("monthfull", r"(?i:january|february|march|april|may|june|july|august|september|october|november|december)"),
    ("monthabbr", r"(?i:jan|feb|mar|apr|may|jun|jul|aug|sept|sep|oct|nov|dec)"),
    ("monthroman", r"I|II|III|IV|V|VI|VII|VIII|IX|X|XI|XII"),
    ("monthtext", r"{monthfull}|{monthabbr}|{monthroman}"),
    ("timetiny12", r"{hour12}(?:{space})?{meridian}"),
    ("timeshort12", r"{hour12}[:.]{minutelz}(?:{space})?{meridian}"),
    ("timelong12", r"{hour12}[:.]{minute}[:.]{secondlz}(?:{space})?{meridian}"),
    ("timetiny24", r"(?i:t){hour24}"),
    ("timeshort24", r"(?i:t)?{hour24}[:.]{minute}"),
    ("timelong24", r"(?i:t)?{hour24}[:.]{minute}[:.]{second}"),
    ("iso8601long", r"(?i:t)?{hour24}[:.]{minute}[:.]{second}{frac}"),
    ("iso8601normtz", r"(?i:t)?{hour24}[:.]{minute}[:.]{secondlz}(?:{space})?(?:{tzcorrection}|{tz})"),
    ("datenoyear", r"{monthtext}[ .\t\-]*{day}(?:[,.stndrh\t ]+|\x00)"),
];

#[derive(Clone, Copy)]
enum Rule {
    Yesterday,
    Now,
    Noon,
    Midnight,
    Tomorrow,
    Timestamp,
    TimestampMicro,
    FirstLastDayOf,
    BackFrontOf,
    WeekdayOf,
    Time12,
    MssqlTime,
    Time24,
    GnuNoColon,
    IsoNoColon,
    American,
    IsoDate4,
    IsoDate2,
    IsoDateX,
    GnuDateShorter,
    GnuDateShort,
    DateFull,
    PointedDate4,
    PointedDate2,
    DateNoDay,
    DateNoDayReverse,
    DateText,
    DateNoYearReverse,
    DateNoColon,
    XmlRpc,
    PgYearDay,
    IsoWeekDay,
    IsoWeek,
    PgTextShort,
    PgTextReverse,
    CommonLog,
    Year4,
    Ago,
    DayText,
    RelativeTextWeek,
    RelativeText,
    MonthText,
    Zone,
    DateTime12,
    DateTime24,
    Relative,
    Skip,
    Unexpected,
}

/// In the order of the scanner: of two equally long matches the first counts.
const RULES: &[(Rule, &str)] = &[
    (Rule::Yesterday, r"(?i:yesterday)"),
    (Rule::Now, r"(?i:now)"),
    (Rule::Noon, r"(?i:noon)"),
    (Rule::Midnight, r"(?i:midnight|today)"),
    (Rule::Tomorrow, r"(?i:tomorrow)"),
    (Rule::Timestamp, r"@-?[0-9]+"),
    (Rule::TimestampMicro, r"@-?[0-9]+\.[0-9]{0,6}"),
    (Rule::FirstLastDayOf, r"(?i:first day of|last day of)"),
    (Rule::BackFrontOf, r"(?i:back of |front of )(?:{hour24})(?:(?:{space})?{meridian})?"),
    (
        Rule::WeekdayOf,
        r"(?i:first|second|third|fourth|fifth|sixth|seventh|eight|eighth|ninth|tenth|eleventh|twelfth|next|last|previous|this)(?:{space})(?:{dayfulls}|{dayfull}|{dayabbr})(?:{space})(?i:of)",
    ),
    (Rule::Time12, r"{timetiny12}|{timeshort12}|{timelong12}"),
    (Rule::MssqlTime, r"{hour12}:{minutelz}:{secondlz}[:.][0-9]+{meridian}"),
    (Rule::Time24, r"{timetiny24}|{timeshort24}|{timelong24}|{iso8601long}"),
    (Rule::GnuNoColon, r"(?i:t)?{hour24lz}{minutelz}"),
    (Rule::IsoNoColon, r"(?i:t)?{hour24lz}{minutelz}{secondlz}"),
    (Rule::American, r"{month}/{day}(?:/{year})?"),
    (Rule::IsoDate4, r"{year4withsign}-{monthlz}-{daylz}|{year4}/{monthlz}/{daylz}/?|{year4}/{month}/{day}"),
    (Rule::IsoDate2, r"{year2}-{monthlz}-{daylz}"),
    (Rule::IsoDateX, r"{yearx}-{monthlz}-{daylz}"),
    (Rule::GnuDateShorter, r"{year4}-{month}"),
    (Rule::GnuDateShort, r"{year}-{month}-{day}"),
    (Rule::DateFull, r"{day}[ \t.\-]*(?:{monthtext})[ \t.\-]*{year}"),
    (Rule::PointedDate4, r"{day}[.\t\-]{month}[.\-]{year4}"),
    (Rule::PointedDate2, r"{day}[.\t]{month}\.{year2}"),
    (Rule::DateNoDay, r"{monthtext}[ .\t\-]*{year4}"),
    (Rule::DateNoDayReverse, r"{year4}[ .\t\-]*(?:{monthtext})"),
    (Rule::DateText, r"{monthtext}[ .\t\-]*{day}[,.stndrh\t ]+(?:{year})|{datenoyear}"),
    (Rule::DateNoYearReverse, r"{day}[ .\t\-]*(?:{monthtext})"),
    (Rule::DateNoColon, r"{year4}{monthlz}{daylz}"),
    (
        Rule::XmlRpc,
        concat!(
            r"{year4}{monthlz}{daylz}T{hour24}:{minutelz}:{secondlz}",
            r"|{year4}{monthlz}{daylz}(?i:t){hour24}{minutelz}{secondlz}",
            r"|{year4}-{monthlz}-{daylz}T{hour24lz}:{minutelz}:{secondlz}{frac}(?:{tzcorrection})?",
            r"|{year4}-{month}-{day}T{hour24}:{minute}:{second}",
            r"|{year4}:{monthlz}:{daylz} {hour24lz}:{minutelz}:{secondlz}",
        ),
    ),
    (Rule::PgYearDay, r"{year4}[.\-]?(?:{dayofyear})"),
    (Rule::IsoWeekDay, r"{year4}-?W(?:{weekofyear})-?[0-7]"),
    (Rule::IsoWeek, r"{year4}-?W(?:{weekofyear})"),
    (Rule::PgTextShort, r"{monthabbr}-{daylz}-{year}"),
    (Rule::PgTextReverse, r"{year}-{monthabbr}-{daylz}"),
    (Rule::CommonLog, r"{day}/{monthabbr}/{year4}:{hour24lz}:{minutelz}:{secondlz}(?:{space}){tzcorrection}"),
    (Rule::Year4, r"{year4}"),
    (Rule::Ago, r"ago"),
    (Rule::DayText, r"{daytext}"),
    (Rule::RelativeTextWeek, r"(?i:next|last|previous|this)(?:{space})(?i:week)"),
    (
        Rule::RelativeText,
        r"(?i:first|second|third|fourth|fifth|sixth|seventh|eight|eighth|ninth|tenth|eleventh|twelfth|next|last|previous|this)(?:{space})(?:(?i:ms)|(?i:µs)|(?i:msec|millisecond|µsec|microsecond|usec|sec|second|min|minute|hour|day|fortnight|forthnight|month|year)(?i:s)?|(?i:weeks)|{daytext})",
    ),
    (Rule::MonthText, r"{monthfull}|{monthabbr}"),
    (Rule::Zone, r"{tzcorrection}|{tz}"),
    (Rule::DateTime12, r"{datenoyear}(?:{timeshort12}|{timelong12})"),
    (Rule::DateTime24, r"{datenoyear}(?:{timeshort24}|{timelong24}|{iso8601normtz})"),
    (
        Rule::Relative,
        r"[+\-]*[ \t]*[0-9]{1,13}(?:{space})?(?:(?i:ms)|(?i:µs)|(?i:msec|millisecond|µsec|microsecond|usec|sec|second|min|minute|hour|day|fortnight|forthnight|month|year)(?i:s)?|(?i:weeks)|{daytext}|(?i:week))",
    ),
    (Rule::Skip, r"[.,]|{space}|\x00|\n"),
    (Rule::Unexpected, r"(?s-u:.)"),
];

/// The compiled grammar.
pub fn grammar() -> Grammar {
    let patterns: Vec<&str> = RULES.iter().map(|(_, pattern)| *pattern).collect();
    Grammar::new(DEFINITIONS, &patterns)
}

struct Scanner {
    time: Time,
    messages: Messages,
    /// Where the current token starts, and its first byte.
    position: usize,
    character: u8,
}

/// Why a rule gave up on its token.
struct Stop;

type Step = Result<(), Stop>;

impl Scanner {
    fn error(&mut self, text: &'static str) {
        self.messages.error(self.position, self.character, text);
    }

    fn have_time(&mut self) -> Step {
        if self.time.have_time != 0 {
            self.error("Double time specification");
            return Err(Stop);
        }
        self.time.have_time = 1;
        (self.time.h, self.time.i, self.time.s, self.time.us) = (0, 0, 0, 0);
        Ok(())
    }

    fn unhave_time(&mut self) {
        self.time.have_time = 0;
        (self.time.h, self.time.i, self.time.s, self.time.us) = (0, 0, 0, 0);
    }

    fn have_date(&mut self) -> Step {
        if self.time.have_date {
            self.error("Double date specification");
            return Err(Stop);
        }
        self.time.have_date = true;
        Ok(())
    }

    fn unhave_date(&mut self) {
        self.time.have_date = false;
        (self.time.d, self.time.m, self.time.y) = (0, 0, 0);
    }

    fn have_zone(&mut self) -> Step {
        if self.time.have_zone != 0 {
            if self.time.have_zone > 1 {
                self.error("Double timezone specification");
            } else {
                self.messages.warning(self.position, self.character, "Double timezone specification");
            }
            self.time.have_zone += 1;
            return Err(Stop);
        }
        self.time.have_zone += 1;
        Ok(())
    }

    fn zone(&mut self, cursor: &mut Cursor) {
        let (offset, found) = parse_zone(cursor, &mut self.time);
        self.time.z = offset;
        if !found {
            self.error("The timezone could not be found in the database");
        }
    }

    fn signed_number(&mut self, cursor: &mut Cursor, max: usize) -> i64 {
        cursor.signed_number(max).unwrap_or_else(|text| {
            self.error(text);
            0
        })
    }

    /// `amount` times the unit that follows; `keep_time` leaves the time of
    /// day alone when the unit is a weekday.
    fn set_relative(&mut self, cursor: &mut Cursor, amount: i64, behavior: i64, keep_time: bool) {
        let Some(unit) = cursor.unit() else {
            return;
        };
        let relative = &mut self.time.relative;
        let (field, multiplier) = match unit {
            Unit::Microsecond(n) => (&mut relative.us, n),
            Unit::Second => (&mut relative.s, 1),
            Unit::Minute => (&mut relative.i, 1),
            Unit::Hour => (&mut relative.h, 1),
            Unit::Day(n) => (&mut relative.d, n),
            Unit::Month => (&mut relative.m, 1),
            Unit::Year => (&mut relative.y, 1),
            Unit::Weekday(day) => {
                relative.have_weekday_relative = true;
                let weeks = if amount > 0 { amount - 1 } else { amount };
                relative.d = relative.d.wrapping_add(weeks.wrapping_mul(7));
                relative.weekday = day;
                relative.weekday_behavior = behavior;
                self.time.have_relative = true;
                if !keep_time {
                    self.unhave_time();
                }
                return;
            }
            Unit::Weekdays => {
                relative.have_special_relative = true;
                relative.special_type = SPECIAL_WEEKDAY;
                relative.special_amount = amount;
                self.time.have_relative = true;
                if !keep_time {
                    self.unhave_time();
                }
                return;
            }
        };
        match amount.checked_mul(multiplier).and_then(|v| field.checked_add(v)) {
            Some(sum) => *field = sum,
            None => self.error("Number out of range"),
        }
    }

    fn apply(&mut self, rule: Rule, token: &[u8]) -> Step {
        let mut cursor = Cursor::new(token);
        let c = &mut cursor;
        match rule {
            Rule::Yesterday => {
                self.time.have_relative = true;
                self.unhave_time();
                self.time.relative.d = -1;
            }
            Rule::Now | Rule::Skip => {}
            Rule::Noon => {
                self.unhave_time();
                self.have_time()?;
                self.time.h = 12;
            }
            Rule::Midnight => self.unhave_time(),
            Rule::Tomorrow => {
                self.time.have_relative = true;
                self.unhave_time();
                self.time.relative.d = 1;
            }
            Rule::Timestamp | Rule::TimestampMicro => {
                self.time.have_relative = true;
                self.unhave_date();
                self.unhave_time();
                self.have_zone()?;
                let negative = c.peek_at(1) == b'-';
                let seconds = self.signed_number(c, 24);
                if matches!(rule, Rule::TimestampMicro) {
                    let before = c.at;
                    let value = self.signed_number(c, 6);
                    let digits = (c.at - before) as i32;
                    let micro = (value as f64 * 10f64.powi(7 - digits)) as i64;
                    self.time.relative.us = if negative { -micro } else { micro };
                }
                (self.time.y, self.time.m, self.time.d) = (1970, 1, 1);
                (self.time.h, self.time.i, self.time.s, self.time.us) = (0, 0, 0, 0);
                self.time.relative.s = self.time.relative.s.wrapping_add(seconds);
                self.time.is_localtime = true;
                self.time.zone_type = ZONETYPE_OFFSET;
                self.time.z = 0;
                self.time.dst = 0;
            }
            Rule::FirstLastDayOf => {
                self.time.have_relative = true;
                self.time.relative.first_last_day_of =
                    if c.peek().to_ascii_lowercase() == b'l' { LAST_DAY_OF_MONTH } else { FIRST_DAY_OF_MONTH };
            }
            Rule::BackFrontOf => {
                self.unhave_time();
                self.have_time()?;
                if c.peek() == b'b' {
                    self.time.h = c.number(2);
                    self.time.i = 15;
                } else {
                    self.time.h = c.number(2) - 1;
                    self.time.i = 45;
                }
                if c.peek() != 0 {
                    c.eat_spaces();
                    self.time.h += c.meridian(self.time.h);
                }
            }
            Rule::WeekdayOf => {
                self.time.have_relative = true;
                self.time.relative.have_special_relative = true;
                let (amount, behavior) = c.relative_text();
                c.eat_spaces();
                if amount > 0 {
                    self.time.relative.special_type = SPECIAL_DAY_OF_WEEK_IN_MONTH;
                    self.set_relative(c, amount, 1, false);
                } else {
                    self.time.relative.special_type = SPECIAL_LAST_DAY_OF_WEEK_IN_MONTH;
                    self.set_relative(c, amount, behavior, false);
                }
            }
            Rule::Time12 => {
                self.have_time()?;
                self.time.h = c.number(2);
                if matches!(c.peek(), b':' | b'.') {
                    self.time.i = c.number(2);
                    if matches!(c.peek(), b':' | b'.') {
                        self.time.s = c.number(2);
                    }
                }
                c.eat_spaces();
                self.time.h += c.meridian(self.time.h);
            }
            Rule::MssqlTime => {
                self.have_time()?;
                self.time.h = c.number(2);
                self.time.i = c.number(2);
                if matches!(c.peek(), b':' | b'.') {
                    self.time.s = c.number(2);
                    if matches!(c.peek(), b':' | b'.') {
                        self.time.us = c.fraction();
                    }
                }
                c.eat_spaces();
                self.time.h += c.meridian(self.time.h);
            }
            Rule::Time24 => {
                self.have_time()?;
                self.time.h = c.number(2);
                if matches!(c.peek(), b':' | b'.') {
                    self.time.i = c.number(2);
                    if matches!(c.peek(), b':' | b'.') {
                        self.time.s = c.number(2);
                        if c.peek() == b'.' {
                            self.time.us = c.fraction();
                        }
                    }
                }
                if c.peek() != 0 {
                    self.zone(c);
                }
            }
            Rule::GnuNoColon => {
                match self.time.have_time {
                    0 => {
                        self.time.h = c.number(2);
                        self.time.i = c.number(2);
                        self.time.s = 0;
                    }
                    // A second one is a year.
                    1 => self.time.y = c.number(4),
                    _ => {
                        self.error("Double time specification");
                        return Err(Stop);
                    }
                }
                self.time.have_time += 1;
            }
            Rule::IsoNoColon => {
                self.have_time()?;
                self.time.h = c.number(2);
                self.time.i = c.number(2);
                self.time.s = c.number(2);
                if c.peek() != 0 {
                    self.zone(c);
                }
            }
            Rule::American => {
                self.have_date()?;
                self.time.m = c.number(2);
                self.time.d = c.number(2);
                if c.peek() == b'/' {
                    self.time.y = year(c.number_with_length(4));
                }
            }
            Rule::IsoDate4 | Rule::IsoDateX => {
                self.have_date()?;
                let digits = if matches!(rule, Rule::IsoDateX) { 19 } else { 4 };
                self.time.y = self.signed_number(c, digits);
                self.time.m = c.number(2);
                self.time.d = c.number(2);
            }
            Rule::IsoDate2 | Rule::GnuDateShort => {
                self.have_date()?;
                let y = c.number_with_length(4);
                self.time.m = c.number(2);
                self.time.d = c.number(2);
                self.time.y = year(y);
            }
            Rule::GnuDateShorter => {
                self.have_date()?;
                let y = c.number_with_length(4);
                self.time.m = c.number(2);
                self.time.d = 1;
                self.time.y = year(y);
            }
            Rule::DateFull => {
                self.have_date()?;
                self.time.d = c.number(2);
                c.skip_day_suffix();
                self.time.m = c.month();
                self.time.y = year(c.number_with_length(4));
            }
            Rule::PointedDate4 => {
                self.have_date()?;
                self.time.d = c.number(2);
                self.time.m = c.number(2);
                self.time.y = c.number(4);
            }
            Rule::PointedDate2 => {
                self.have_date()?;
                self.time.d = c.number(2);
                self.time.m = c.number(2);
                self.time.y = year(c.number_with_length(2));
            }
            Rule::DateNoDay => {
                self.have_date()?;
                self.time.m = c.month();
                self.time.y = year(c.number_with_length(4));
                self.time.d = 1;
            }
            Rule::DateNoDayReverse => {
                self.have_date()?;
                let y = c.number_with_length(4);
                self.time.m = c.month();
                self.time.d = 1;
                self.time.y = year(y);
            }
            Rule::DateText | Rule::PgTextShort => {
                self.have_date()?;
                self.time.m = c.month();
                self.time.d = c.number(2);
                self.time.y = year(c.number_with_length(4));
            }
            Rule::DateNoYearReverse => {
                self.have_date()?;
                self.time.d = c.number(2);
                c.skip_day_suffix();
                self.time.m = c.month();
            }
            Rule::DateNoColon => {
                self.have_date()?;
                self.time.y = c.number(4);
                self.time.m = c.number(2);
                self.time.d = c.number(2);
            }
            Rule::XmlRpc => {
                self.have_time()?;
                self.have_date()?;
                self.time.y = c.number(4);
                self.time.m = c.number(2);
                self.time.d = c.number(2);
                self.time.h = c.number(2);
                self.time.i = c.number(2);
                self.time.s = c.number(2);
                if c.peek() == b'.' {
                    self.time.us = c.fraction();
                    if c.peek() != 0 {
                        self.zone(c);
                    }
                }
            }
            Rule::PgYearDay => {
                self.have_date()?;
                let y = c.number_with_length(4);
                self.time.d = c.number(3);
                self.time.m = 1;
                self.time.y = year(y);
            }
            Rule::IsoWeekDay | Rule::IsoWeek => {
                self.have_date()?;
                self.time.have_relative = true;
                self.time.y = c.number(4);
                let week = c.number(2);
                let day = if matches!(rule, Rule::IsoWeekDay) { c.number(1) } else { 1 };
                (self.time.m, self.time.d) = (1, 1);
                self.time.relative.d = daynr_from_weeknr(self.time.y, week, day);
            }
            Rule::PgTextReverse => {
                self.have_date()?;
                let y = c.number_with_length(4);
                self.time.m = c.month();
                self.time.d = c.number(2);
                self.time.y = year(y);
            }
            Rule::CommonLog => {
                self.have_time()?;
                self.have_date()?;
                self.time.d = c.number(2);
                self.time.m = c.month();
                self.time.y = c.number(4);
                self.time.h = c.number(2);
                self.time.i = c.number(2);
                self.time.s = c.number(2);
                c.eat_spaces();
                self.zone(c);
            }
            Rule::Year4 => self.time.y = c.number(4),
            Rule::Ago => {
                let r = &mut self.time.relative;
                for field in [&mut r.y, &mut r.m, &mut r.d, &mut r.h, &mut r.i, &mut r.s, &mut r.weekday] {
                    *field = field.wrapping_neg();
                }
                if r.weekday == 0 {
                    r.weekday = -7;
                }
                if r.have_special_relative && r.special_type == SPECIAL_WEEKDAY {
                    r.special_amount = r.special_amount.wrapping_neg();
                }
            }
            Rule::DayText => {
                self.time.have_relative = true;
                self.time.relative.have_weekday_relative = true;
                self.unhave_time();
                self.time.relative.weekday = match c.unit() {
                    Some(Unit::Weekday(day)) => day,
                    // "weekday" alone is the kind of special it names.
                    _ => i64::from(SPECIAL_WEEKDAY),
                };
                if self.time.relative.weekday_behavior != 2 {
                    self.time.relative.weekday_behavior = 1;
                }
            }
            Rule::RelativeTextWeek => {
                self.time.have_relative = true;
                while c.peek() != 0 {
                    let (amount, behavior) = c.relative_text();
                    c.eat_spaces();
                    self.set_relative(c, amount, behavior, false);
                    self.time.relative.weekday_behavior = 2;
                    if !self.time.relative.have_weekday_relative {
                        self.time.relative.have_weekday_relative = true;
                        self.time.relative.weekday = 1;
                    }
                }
            }
            Rule::RelativeText => {
                self.time.have_relative = true;
                while c.peek() != 0 {
                    let (amount, behavior) = c.relative_text();
                    c.eat_spaces();
                    self.set_relative(c, amount, behavior, false);
                }
            }
            Rule::MonthText => {
                self.have_date()?;
                self.time.m = c.month_word();
            }
            Rule::Zone => {
                self.have_zone()?;
                c.eat_spaces();
                self.zone(c);
            }
            Rule::DateTime12 | Rule::DateTime24 => {
                self.have_date()?;
                self.time.m = c.month();
                self.time.d = c.number(2);
                self.have_time()?;
                self.time.h = c.number(2);
                self.time.i = c.number(2);
                let twelve = matches!(rule, Rule::DateTime12);
                if c.peek() == b':' || (twelve && c.peek() == b'.') {
                    self.time.s = c.number(2);
                    if c.peek() == b'.' {
                        self.time.us = c.fraction();
                    }
                }
                if twelve {
                    self.time.h += c.meridian(self.time.h);
                } else if c.peek() != 0 {
                    self.zone(c);
                }
            }
            Rule::Relative => {
                self.time.have_relative = true;
                while c.peek() != 0 {
                    let amount = self.signed_number(c, 24);
                    c.eat_spaces();
                    self.set_relative(c, amount, 1, true);
                }
            }
            Rule::Unexpected => self.error("Unexpected character"),
        }
        Ok(())
    }
}

/// Two-digit years are within 1970 to 2069.
fn year((year, digits): (i64, usize)) -> i64 {
    match year {
        UNSET => year,
        0..70 if digits < 4 => year + 2000,
        70..100 if digits < 4 => year + 1900,
        _ => year,
    }
}

/// A time with no field given yet.
pub fn unset_time() -> Time {
    let mut time = Time {
        y: UNSET,
        m: UNSET,
        d: UNSET,
        h: UNSET,
        i: UNSET,
        s: UNSET,
        us: UNSET,
        z: UNSET,
        dst: UNSET,
        ..Time::default()
    };
    time.relative.days = UNSET;
    time
}

fn is_space(c: &u8) -> bool {
    matches!(c, b' ' | 9..=13)
}

/// What the text says: the fields it gives, and the errors and warnings.
pub fn strtotime(grammar: &Grammar, text: &[u8]) -> (Time, Messages) {
    let start = text.iter().position(|c| !is_space(c)).unwrap_or(text.len());
    let end = text.iter().rposition(|c| !is_space(c)).map_or(start, |i| i + 1);
    let mut scanner = Scanner { time: unset_time(), messages: Messages::default(), position: 0, character: 0 };
    if start >= end {
        scanner.messages.error(0, 0, "Empty string");
        scanner.time.is_localtime = false;
        return (scanner.time, scanner.messages);
    }
    let length = end - start;
    // NULs after the text, as some rules end with one.
    let mut input = text[start..end].to_vec();
    input.resize(length + 4, 0);
    let mut cache = grammar.cache();
    let mut position = 0;
    while position < length {
        let Some((rule, size)) = grammar.longest(&mut cache, &input[position..]) else {
            break;
        };
        scanner.position = position;
        scanner.character = input[position];
        // A rule that gives up has recorded why.
        let _ = scanner.apply(RULES[rule].0, &input[position..position + size]);
        position += size.max(1);
    }
    let time = &scanner.time;
    let bad_time = time.have_time != 0 && !valid_time(time.h, time.i, time.s);
    let bad_date = time.have_date && !valid_date(time.y, time.m, time.d);
    if bad_time {
        scanner.messages.warning(length + 1, 0, "The parsed time was invalid");
    }
    if bad_date {
        scanner.messages.warning(length + 1, 0, "The parsed date was invalid");
    }
    (scanner.time, scanner.messages)
}

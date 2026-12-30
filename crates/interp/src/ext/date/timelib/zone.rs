//! Named time zones, read from the system's database through `jiff`, else
//! from the copy `jiff` carries.

use jiff::Timestamp;
use jiff::tz::{TimeZone, TimeZoneDatabase};
use std::rc::Rc;

#[derive(Debug)]
pub struct TzInfo {
    pub name: String,
    pub tz: TimeZone,
}

/// What a zone does at one moment.
pub struct OffsetInfo {
    /// Seconds east of UTC.
    pub offset: i64,
    pub is_dst: bool,
    pub abbr: String,
    /// When this began; `i64::MIN` before the first change.
    pub transition: i64,
}

/// 400 years, after which dates, weekdays and so the rules of a zone repeat.
const CYCLE: i64 = 146_097 * 86_400;
/// About the year 8300, within what `jiff` reaches.
const FAR: i64 = 200_000_000_000;

/// A moment past `FAR` moved back by whole cycles, and by how much.
fn nearer(ts: i64) -> (i64, i64) {
    if ts <= FAR {
        return (ts, 0);
    }
    let back = ((ts - FAR) / CYCLE + 1) * CYCLE;
    (ts - back, back)
}

fn instant(ts: i64) -> Timestamp {
    let limit = Timestamp::from_second(ts);
    limit.unwrap_or(if ts < 0 { Timestamp::MIN } else { Timestamp::MAX })
}

impl TzInfo {
    /// The zone of that name, in any case of the letters; it keeps the
    /// spelling it was asked for with.
    pub fn find(name: &str) -> Option<Rc<TzInfo>> {
        if name.eq_ignore_ascii_case("utc") {
            return Some(TzInfo::utc());
        }
        // Names of files only: no paths out of the database.
        let valid = name.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b));
        // `Etc/Unknown` is `jiff`'s name for no zone; timelib's database has
        // no such entry.
        if name.is_empty() || !valid || name.eq_ignore_ascii_case("Etc/Unknown") {
            return None;
        }
        let tz = TimeZone::get(name).or_else(|_| TimeZoneDatabase::bundled().get(name)).ok()?;
        let name = name.to_string();
        Some(Rc::new(TzInfo { name, tz }))
    }

    pub fn utc() -> Rc<TzInfo> {
        Rc::new(TzInfo { name: "UTC".to_string(), tz: TimeZone::UTC })
    }

    pub fn offset_info(&self, ts: i64) -> OffsetInfo {
        let (ts, back) = nearer(ts);
        let moment = instant(ts);
        let info = self.tz.to_offset_info(moment);
        // The change at this very second counts.
        let after = Timestamp::new(moment.as_second(), 1).unwrap_or(moment);
        let transition = self.tz.preceding(after).next().map_or(i64::MIN, |t| t.timestamp().as_second().saturating_add(back));
        OffsetInfo {
            offset: i64::from(info.offset().seconds()),
            is_dst: info.dst().is_dst(),
            abbr: info.abbreviation().to_string(),
            transition,
        }
    }

    /// The offset now in force at `ts` only, without looking up the change.
    pub fn offset(&self, ts: i64) -> i64 {
        i64::from(self.tz.to_offset(instant(nearer(ts).0)).seconds())
    }

    /// The changes after `ts`, in order. Past `FAR` the last 400 years
    /// repeat, up to the last second there is.
    pub fn transitions_after(&self, ts: i64) -> impl Iterator<Item = i64> + '_ {
        let (start, mut back) = nearer(ts);
        let following = move |from: i64| {
            let changes = self.tz.following(instant(from)).map(|t| t.timestamp().as_second());
            changes.take_while(|&at| at <= FAR).peekable()
        };
        let mut rest = following(start);
        std::iter::from_fn(move || {
            if rest.peek().is_none() {
                rest = following(FAR - CYCLE);
                // A zone whose clocks no longer change has nothing to repeat.
                rest.peek()?;
                back = back.checked_add(CYCLE)?;
            }
            rest.next()?.checked_add(back)
        })
    }
}

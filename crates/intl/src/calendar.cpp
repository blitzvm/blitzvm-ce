// A C face for icu::TimeZone and icu::Calendar. A calendar pointer is also the
// UCalendar of the C functions. Text goes into a buffer of the caller's: each
// function answers the length, and writes nothing that does not fit.

#include <cstring>
#include <memory>

#include <unicode/calendar.h>
#include <unicode/gregocal.h>
#include <unicode/strenum.h>
#include <unicode/timezone.h>

using icu::Calendar;
using icu::GregorianCalendar;
using icu::Locale;
using icu::StringEnumeration;
using icu::TimeZone;
using icu::UnicodeString;

namespace {

UnicodeString text(const char16_t *chars, int32_t length) { return UnicodeString(chars, length); }

int32_t out(const UnicodeString &string, char16_t *buffer, int32_t capacity) {
    if (string.length() <= capacity) {
        string.extract(0, string.length(), buffer);
    }
    return string.length();
}

}  // namespace

extern "C" {

TimeZone *blitz_zone_create(const char16_t *id, int32_t length) { return TimeZone::createTimeZone(text(id, length)); }
TimeZone *blitz_zone_default() { return TimeZone::createDefault(); }
TimeZone *blitz_zone_gmt() { return TimeZone::getGMT()->clone(); }
TimeZone *blitz_zone_unknown() { return TimeZone::getUnknown().clone(); }
TimeZone *blitz_zone_clone(const TimeZone *zone) { return zone->clone(); }
void blitz_zone_delete(TimeZone *zone) { delete zone; }
bool blitz_zone_equals(const TimeZone *a, const TimeZone *b) { return *a == *b; }
bool blitz_zone_same_rules(const TimeZone *a, const TimeZone *b) { return a->hasSameRules(*b); }

int32_t blitz_zone_id(const TimeZone *zone, char16_t *buffer, int32_t capacity) {
    UnicodeString id;
    return out(zone->getID(id), buffer, capacity);
}

void blitz_zone_offset(const TimeZone *zone, double date, bool local, int32_t *raw, int32_t *dst, UErrorCode *status) {
    zone->getOffset(date, local, *raw, *dst, *status);
}

int32_t blitz_zone_raw_offset(const TimeZone *zone) { return zone->getRawOffset(); }
int32_t blitz_zone_dst_savings(const TimeZone *zone) { return zone->getDSTSavings(); }
bool blitz_zone_uses_daylight(const TimeZone *zone) { return zone->useDaylightTime(); }

int32_t blitz_zone_display_name(const TimeZone *zone, bool daylight, int32_t style, const char *locale,
                                char16_t *buffer, int32_t capacity) {
    UnicodeString name;
    zone->getDisplayName(daylight, static_cast<TimeZone::EDisplayType>(style), Locale::createFromName(locale), name);
    return out(name, buffer, capacity);
}

int32_t blitz_zone_count_equivalent(const char16_t *id, int32_t length) {
    return TimeZone::countEquivalentIDs(text(id, length));
}

int32_t blitz_zone_equivalent(const char16_t *id, int32_t length, int32_t index, char16_t *buffer, int32_t capacity) {
    return out(TimeZone::getEquivalentID(text(id, length), index), buffer, capacity);
}

int32_t blitz_zone_canonical(const char16_t *id, int32_t length, char16_t *buffer, int32_t capacity, bool *system,
                             UErrorCode *status) {
    UnicodeString result;
    UBool is_system = false;
    TimeZone::getCanonicalID(text(id, length), result, is_system, *status);
    *system = is_system;
    return out(result, buffer, capacity);
}

int32_t blitz_zone_region(const char16_t *id, int32_t length, char *buffer, int32_t capacity, UErrorCode *status) {
    return TimeZone::getRegion(text(id, length), buffer, capacity, *status);
}

const char *blitz_zone_data_version(UErrorCode *status) { return TimeZone::getTZDataVersion(*status); }

int32_t blitz_zone_windows_id(const char16_t *id, int32_t length, char16_t *buffer, int32_t capacity,
                              UErrorCode *status) {
    UnicodeString result;
    TimeZone::getWindowsID(text(id, length), result, *status);
    return out(result, buffer, capacity);
}

int32_t blitz_zone_for_windows_id(const char16_t *id, int32_t length, const char *region, char16_t *buffer,
                                  int32_t capacity, UErrorCode *status) {
    UnicodeString result;
    TimeZone::getIDForWindowsID(text(id, length), region, result, *status);
    return out(result, buffer, capacity);
}

int32_t blitz_zone_iana_id(const char16_t *id, int32_t length, char16_t *buffer, int32_t capacity,
                           UErrorCode *status) {
    UnicodeString result;
    TimeZone::getIanaID(text(id, length), result, *status);
    return out(result, buffer, capacity);
}

StringEnumeration *blitz_zones_all() { return TimeZone::createEnumeration(); }
StringEnumeration *blitz_zones_of_region(const char *region) { return TimeZone::createEnumeration(region); }
StringEnumeration *blitz_zones_of_offset(int32_t offset) { return TimeZone::createEnumeration(offset); }

StringEnumeration *blitz_zones_of_type(int32_t type, const char *region, const int32_t *offset, UErrorCode *status) {
    return TimeZone::createTimeZoneIDEnumeration(static_cast<USystemTimeZoneType>(type), region, offset, *status);
}

const char *blitz_words_next(StringEnumeration *words, int32_t *length, UErrorCode *status) {
    return words->next(length, *status);
}

void blitz_words_reset(StringEnumeration *words, UErrorCode *status) { words->reset(*status); }
void blitz_words_delete(StringEnumeration *words) { delete words; }

Calendar *blitz_cal_create(const TimeZone *zone, const char *locale, UErrorCode *status) {
    return Calendar::createInstance(*zone, Locale::createFromName(locale), *status);
}

Calendar *blitz_cal_gregorian(const TimeZone *zone, const char *locale, UErrorCode *status) {
    return new GregorianCalendar(*zone, Locale::createFromName(locale), *status);
}

// The fields are year, month, day and then none, hour and minute, or second
// too.
Calendar *blitz_cal_of_fields(const int32_t *fields, int32_t count, UErrorCode *status) {
    const int32_t *f = fields;
    if (count == 3) {
        return new GregorianCalendar(f[0], f[1], f[2], *status);
    }
    if (count == 5) {
        return new GregorianCalendar(f[0], f[1], f[2], f[3], f[4], *status);
    }
    return new GregorianCalendar(f[0], f[1], f[2], f[3], f[4], f[5], *status);
}

Calendar *blitz_cal_clone(const Calendar *calendar) { return calendar->clone(); }
bool blitz_cal_is_gregorian(const Calendar *calendar) {
    return calendar->getDynamicClassID() == GregorianCalendar::getStaticClassID();
}

void blitz_cal_set(Calendar *c, int32_t field, int32_t value) { c->set(static_cast<UCalendarDateFields>(field), value); }

void blitz_cal_set_fields(Calendar *c, const int32_t *f, int32_t count) {
    if (count == 3) {
        c->set(f[0], f[1], f[2]);
    } else if (count == 5) {
        c->set(f[0], f[1], f[2], f[3], f[4]);
    } else {
        c->set(f[0], f[1], f[2], f[3], f[4], f[5]);
    }
}

void blitz_cal_add(Calendar *c, int32_t field, int32_t amount, UErrorCode *status) {
    c->add(static_cast<UCalendarDateFields>(field), amount, *status);
}

void blitz_cal_roll(Calendar *c, int32_t field, int32_t amount, UErrorCode *status) {
    c->roll(static_cast<UCalendarDateFields>(field), amount, *status);
}

void blitz_cal_clear(Calendar *c) { c->clear(); }
void blitz_cal_clear_field(Calendar *c, int32_t field) { c->clear(static_cast<UCalendarDateFields>(field)); }
bool blitz_cal_is_set(const Calendar *c, int32_t field) { return c->isSet(static_cast<UCalendarDateFields>(field)); }
double blitz_cal_time(const Calendar *c, UErrorCode *status) { return c->getTime(*status); }
void blitz_cal_set_time(Calendar *c, double time, UErrorCode *status) { c->setTime(time, *status); }
double blitz_cal_now() { return Calendar::getNow(); }
bool blitz_cal_equals(const Calendar *a, const Calendar *b, UErrorCode *status) { return a->equals(*b, *status); }
bool blitz_cal_before(const Calendar *a, const Calendar *b, UErrorCode *status) { return a->before(*b, *status); }
bool blitz_cal_after(const Calendar *a, const Calendar *b, UErrorCode *status) { return a->after(*b, *status); }
bool blitz_cal_equivalent(const Calendar *a, const Calendar *b) { return a->isEquivalentTo(*b); }

int32_t blitz_cal_difference(Calendar *c, double when, int32_t field, UErrorCode *status) {
    return c->fieldDifference(when, static_cast<UCalendarDateFields>(field), *status);
}

// The limits of a field, as `which` numbers them.
int32_t blitz_cal_limit(const Calendar *c, int32_t which, int32_t field, UErrorCode *status) {
    UCalendarDateFields f = static_cast<UCalendarDateFields>(field);
    switch (which) {
        case 0: return c->getActualMaximum(f, *status);
        case 1: return c->getActualMinimum(f, *status);
        case 2: return c->getMaximum(f);
        case 3: return c->getMinimum(f);
        case 4: return c->getGreatestMinimum(f);
        default: return c->getLeastMaximum(f);
    }
}

int32_t blitz_cal_day_type(const Calendar *c, int32_t day, UErrorCode *status) {
    return c->getDayOfWeekType(static_cast<UCalendarDaysOfWeek>(day), *status);
}

int32_t blitz_cal_weekend_transition(const Calendar *c, int32_t day, UErrorCode *status) {
    return c->getWeekendTransition(static_cast<UCalendarDaysOfWeek>(day), *status);
}

bool blitz_cal_is_weekend(const Calendar *c) { return c->isWeekend(); }
bool blitz_cal_is_weekend_at(const Calendar *c, double date, UErrorCode *status) { return c->isWeekend(date, *status); }

int32_t blitz_cal_first_day(const Calendar *c, UErrorCode *status) { return c->getFirstDayOfWeek(*status); }
void blitz_cal_set_first_day(Calendar *c, int32_t day) { c->setFirstDayOfWeek(static_cast<UCalendarDaysOfWeek>(day)); }
int32_t blitz_cal_minimal_days(const Calendar *c) { return c->getMinimalDaysInFirstWeek(); }
void blitz_cal_set_minimal_days(Calendar *c, int32_t days) { c->setMinimalDaysInFirstWeek(static_cast<uint8_t>(days)); }
bool blitz_cal_is_lenient(const Calendar *c) { return c->isLenient(); }
void blitz_cal_set_lenient(Calendar *c, bool lenient) { c->setLenient(lenient); }
int32_t blitz_cal_repeated_option(const Calendar *c) { return c->getRepeatedWallTimeOption(); }
int32_t blitz_cal_skipped_option(const Calendar *c) { return c->getSkippedWallTimeOption(); }

void blitz_cal_set_repeated_option(Calendar *c, int32_t option) {
    c->setRepeatedWallTimeOption(static_cast<UCalendarWallTimeOption>(option));
}

void blitz_cal_set_skipped_option(Calendar *c, int32_t option) {
    c->setSkippedWallTimeOption(static_cast<UCalendarWallTimeOption>(option));
}

const char *blitz_cal_type(const Calendar *c) { return c->getType(); }

int32_t blitz_cal_locale(const Calendar *c, int32_t type, char *buffer, int32_t capacity, UErrorCode *status) {
    Locale locale = c->getLocale(static_cast<ULocDataLocaleType>(type), *status);
    int32_t length = static_cast<int32_t>(strlen(locale.getName()));
    if (length <= capacity) {
        memcpy(buffer, locale.getName(), length);
    }
    return length;
}

TimeZone *blitz_cal_zone(const Calendar *c) { return c->getTimeZone().clone(); }
void blitz_cal_set_zone(Calendar *c, const TimeZone *zone) { c->setTimeZone(*zone); }

StringEnumeration *blitz_cal_keyword_values(const char *key, const char *locale, bool common, UErrorCode *status) {
    return Calendar::getKeywordValuesForLocale(key, Locale::createFromName(locale), common, *status);
}

const char *blitz_cal_available(int32_t index, int32_t *count) {
    const Locale *locales = Calendar::getAvailableLocales(*count);
    return index < *count ? locales[index].getName() : nullptr;
}

void blitz_cal_set_change(Calendar *c, double date, UErrorCode *status) {
    static_cast<GregorianCalendar *>(c)->setGregorianChange(date, *status);
}

double blitz_cal_change(const Calendar *c) { return static_cast<const GregorianCalendar *>(c)->getGregorianChange(); }

bool blitz_cal_is_leap_year(const Calendar *c, int32_t year) {
    return static_cast<const GregorianCalendar *>(c)->isLeapYear(year);
}

}  // extern "C"

// The C face of icu::MessageFormat, for src/message.rs.
//
// The walk over the pattern that tells the types of the arguments is ported
// from php-src `ext/intl/msgformat/msgformat_helpers.cpp` (PHP 8.6).
// Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

#include <unicode/datefmt.h>
#include <unicode/fmtable.h>
#include <unicode/messagepattern.h>
#include <unicode/msgfmt.h>
#include <unicode/timezone.h>

#include <vector>

U_NAMESPACE_BEGIN
// ICU declares this class a friend of MessageFormat, as the way to the types
// of its arguments and to its parsed pattern.
class MessageFormatAdapter {
public:
    static const Formattable::Type *types(const MessageFormat &format, int32_t &count) {
        return format.getArgTypeList(count);
    }
    static const MessagePattern &pattern(const MessageFormat &format) {
        return format.msgPattern;
    }
    static bool conflicts(const MessageFormat &format) {
        return format.hasArgTypeConflicts;
    }
};
U_NAMESPACE_END

using icu::DateFormat;
using icu::Format;
using icu::Formattable;
using icu::Locale;
using icu::MessageFormat;
using icu::MessageFormatAdapter;
using icu::MessagePattern;
using icu::TimeZone;
using icu::UnicodeString;

extern "C" {

// A value of an argument; `kind` is a Formattable::Type.
struct BlitzValue {
    int32_t kind;
    double number;
    int64_t integer;
    const char16_t *text;
    int32_t length;
};

// What is wrong with a pattern's arguments, in the order of blitz-intl's texts.
enum { FINE, NEGATIVE_PART, INVALID_PART, NO_TYPE_PART };

typedef void (*BlitzArgument)(void *context, const char16_t *name, int32_t length, int32_t number, int32_t type);

MessageFormat *blitz_msg_open(const char16_t *pattern, int32_t length, const char *locale, UParseError *error,
                              UErrorCode *status) {
    MessageFormat *format = new MessageFormat(UnicodeString(), Locale::createFromName(locale), *status);
    if (format == nullptr) {
        *status = U_MEMORY_ALLOCATION_ERROR;
    } else if (U_SUCCESS(*status)) {
        format->applyPattern(UnicodeString(pattern, length), *error, *status);
    }
    // As umsg_open does.
    if (format != nullptr && U_SUCCESS(*status) && MessageFormatAdapter::conflicts(*format)) {
        *status = U_ARGUMENT_TYPE_MISMATCH;
    }
    return format;
}

void blitz_msg_close(MessageFormat *format) {
    delete format;
}

MessageFormat *blitz_msg_clone(const MessageFormat *format) {
    return format->clone();
}

void blitz_msg_apply(MessageFormat *format, const char16_t *pattern, int32_t length, UParseError *error,
                     UErrorCode *status) {
    format->applyPattern(UnicodeString(pattern, length), *error, *status);
}

const char *blitz_msg_locale(const MessageFormat *format) {
    return format->getLocale().getName();
}

// Calls `found` for each argument the pattern names: with a name, or with a
// number and no name.
int32_t blitz_msg_arguments(const MessageFormat *format, BlitzArgument found, void *context) {
    if (!format->usesNamedArguments()) {
        int32_t count = 0;
        const Formattable::Type *types = MessageFormatAdapter::types(*format, count);
        for (int32_t i = 0; i < count; i++) {
            found(context, nullptr, 0, i, types[i]);
        }
        return FINE;
    }
    const MessagePattern &pattern = MessageFormatAdapter::pattern(*format);
    // The last two parts can at most close the argument and the message.
    for (int32_t i = 0; i < pattern.countParts() - 2; i++) {
        MessagePattern::Part part = pattern.getPart(i);
        if (part.getType() != UMSGPAT_PART_TYPE_ARG_START) {
            continue;
        }
        MessagePattern::Part name = pattern.getPart(++i);
        UnicodeString text;
        int32_t number = 0;
        if (name.getType() == UMSGPAT_PART_TYPE_ARG_NAME) {
            text = pattern.getSubstring(name);
        } else if (name.getType() == UMSGPAT_PART_TYPE_ARG_NUMBER) {
            number = name.getValue();
            if (number < 0) {
                return NEGATIVE_PART;
            }
        } else {
            return INVALID_PART;
        }
        Formattable::Type type = Formattable::kString;
        switch (part.getArgType()) {
        case UMSGPAT_ARG_TYPE_SIMPLE: {
            MessagePattern::Part kind = pattern.getPart(++i);
            if (kind.getType() != UMSGPAT_PART_TYPE_ARG_TYPE) {
                return NO_TYPE_PART;
            }
            UnicodeString word = pattern.getSubstring(kind);
            type = Formattable::kObject;
            if (word == UNICODE_STRING_SIMPLE("number")) {
                MessagePattern::Part style = pattern.getPart(i + 1);
                bool integer = style.getType() == UMSGPAT_PART_TYPE_ARG_STYLE &&
                               pattern.getSubstring(style) == UNICODE_STRING_SIMPLE("integer");
                type = integer ? Formattable::kInt64 : Formattable::kDouble;
            } else if (word == UNICODE_STRING_SIMPLE("date") || word == UNICODE_STRING_SIMPLE("time")) {
                type = Formattable::kDate;
            } else if (word == UNICODE_STRING_SIMPLE("spellout") || word == UNICODE_STRING_SIMPLE("ordinal") ||
                       word == UNICODE_STRING_SIMPLE("duration")) {
                type = Formattable::kDouble;
            }
            break;
        }
        case UMSGPAT_ARG_TYPE_PLURAL:
        case UMSGPAT_ARG_TYPE_CHOICE:
        case UMSGPAT_ARG_TYPE_SELECTORDINAL:
            type = Formattable::kDouble;
            break;
        default:
            break;
        }
        const char16_t *buffer = name.getType() == UMSGPAT_PART_TYPE_ARG_NAME ? text.getBuffer() : nullptr;
        found(context, buffer, text.length(), number, type);
    }
    return FINE;
}

// Puts the zone on the formats of dates, those ICU shows.
void blitz_msg_set_zone(MessageFormat *format, const char16_t *zone, int32_t length) {
    int32_t count = 0;
    const Format **formats = format->getFormats(count);
    for (int32_t i = 0; formats != nullptr && i < count; i++) {
        DateFormat *dates = dynamic_cast<DateFormat *>(const_cast<Format *>(formats[i]));
        if (dates != nullptr) {
            dates->adoptTimeZone(TimeZone::createTimeZone(UnicodeString(zone, length)));
        }
    }
}

int32_t blitz_msg_format(const MessageFormat *format, const BlitzValue *names, const BlitzValue *values,
                         int32_t count, char16_t *out, int32_t capacity, UErrorCode *status) {
    std::vector<UnicodeString> keys(count);
    std::vector<Formattable> arguments(count);
    for (int32_t i = 0; i < count; i++) {
        keys[i].setTo(names[i].text, names[i].length);
        const BlitzValue &value = values[i];
        switch (value.kind) {
        case Formattable::kDate:
            arguments[i].setDate(value.number);
            break;
        case Formattable::kDouble:
            arguments[i].setDouble(value.number);
            break;
        case Formattable::kLong:
            arguments[i].setLong(static_cast<int32_t>(value.integer));
            break;
        case Formattable::kInt64:
            arguments[i].setInt64(value.integer);
            break;
        default:
            arguments[i].setString(UnicodeString(value.text, value.length));
            break;
        }
    }
    UnicodeString result;
    format->format(count == 0 ? nullptr : keys.data(), count == 0 ? nullptr : arguments.data(), count, result,
                   *status);
    if (U_FAILURE(*status)) {
        return 0;
    }
    return result.extract(out, capacity, *status);
}

Formattable *blitz_msg_parse(const MessageFormat *format, const char16_t *text, int32_t length, int32_t *count,
                             UErrorCode *status) {
    return format->parse(UnicodeString(text, length), *count, *status);
}

// The text of a value lives as long as the values.
void blitz_msg_value(const Formattable *values, int32_t index, BlitzValue *out) {
    const Formattable &value = values[index];
    out->kind = value.getType();
    switch (value.getType()) {
    case Formattable::kDate:
        out->number = value.getDate();
        break;
    case Formattable::kDouble:
        out->number = value.getDouble();
        break;
    case Formattable::kLong:
        out->integer = value.getLong();
        break;
    case Formattable::kInt64:
        out->integer = value.getInt64();
        break;
    case Formattable::kString: {
        const UnicodeString &text = value.getString();
        out->text = text.getBuffer();
        out->length = text.length();
        break;
    }
    default:
        break;
    }
}

void blitz_msg_values_close(Formattable *values) {
    delete[] values;
}

}

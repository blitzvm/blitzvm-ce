// A C face for icu::BreakIterator, and PHP's iterator over code points.
//
// CodePointBreakIterator is ported from php-src
// `ext/intl/breakiterator/codepointiterator_internal.cpp` (PHP 8.6), by Gustavo
// Lopes. Licence: Modified BSD License (BSD-3-Clause), The PHP Group and
// Contributors; see THIRD_PARTY_NOTICES.md. The namespace and the name are kept:
// scripts see them in var_dump().

#include <cstring>
#include <typeinfo>

#include <unicode/brkiter.h>
#include <unicode/chariter.h>
#include <unicode/rbbi.h>
#include <unicode/uchriter.h>
#include <unicode/ustring.h>
#include <unicode/utext.h>

using icu::BreakIterator;
using icu::CharacterIterator;
using icu::Locale;
using icu::RuleBasedBreakIterator;
using icu::UnicodeString;

namespace PHP {

class CodePointBreakIterator : public BreakIterator {
public:
    static UClassID U_EXPORT2 getStaticClassID();
    UClassID getDynamicClassID() const override;

    CodePointBreakIterator() {
        UErrorCode status = U_ZERO_ERROR;
        fText = utext_openUChars(nullptr, nullptr, 0, &status);
    }

    CodePointBreakIterator(const CodePointBreakIterator &other) : BreakIterator(other), lastCodePoint(other.lastCodePoint) {
        UErrorCode status = U_ZERO_ERROR;
        fText = utext_clone(nullptr, other.fText, false, true, &status);
    }

    ~CodePointBreakIterator() override {
        if (fText) {
            utext_close(fText);
        }
        delete fCharIter;
    }

    bool operator==(const BreakIterator &that) const override {
        return typeid(*this) == typeid(that) && utext_equals(fText, static_cast<const CodePointBreakIterator &>(that).fText);
    }

    CodePointBreakIterator *clone() const override { return new CodePointBreakIterator(*this); }

    CharacterIterator &getText() const override {
        static const UChar none = 0;
        if (fCharIter == nullptr) {
            fCharIter = new icu::UCharCharacterIterator(&none, 0);
        }
        return *fCharIter;
    }

    UText *getUText(UText *fillIn, UErrorCode &status) const override {
        return utext_clone(fillIn, fText, false, true, &status);
    }

    void setText(const UnicodeString &text) override {
        UErrorCode status = U_ZERO_ERROR;
        fText = utext_openConstUnicodeString(fText, &text, &status);
    }

    void setText(UText *text, UErrorCode &status) override {
        if (U_SUCCESS(status)) {
            fText = utext_clone(fText, text, false, true, &status);
        }
    }

    void adoptText(CharacterIterator *it) override {
        UErrorCode status = U_ZERO_ERROR;
        delete fCharIter;
        fCharIter = it;
        fText = utext_openCharacterIterator(fText, it, &status);
    }

    int32_t first() override {
        UTEXT_SETNATIVEINDEX(fText, 0);
        lastCodePoint = U_SENTINEL;
        return 0;
    }

    int32_t last() override {
        int32_t position = static_cast<int32_t>(utext_nativeLength(fText));
        UTEXT_SETNATIVEINDEX(fText, position);
        lastCodePoint = U_SENTINEL;
        return position;
    }

    int32_t previous() override {
        lastCodePoint = UTEXT_PREVIOUS32(fText);
        return here();
    }

    int32_t next() override {
        lastCodePoint = UTEXT_NEXT32(fText);
        return here();
    }

    int32_t current() const override { return static_cast<int32_t>(UTEXT_GETNATIVEINDEX(fText)); }

    int32_t following(int32_t offset) override {
        lastCodePoint = utext_next32From(fText, offset);
        return here();
    }

    int32_t preceding(int32_t offset) override {
        lastCodePoint = utext_previous32From(fText, offset);
        return here();
    }

    UBool isBoundary(int32_t offset) override {
        // Moving there is meant.
        utext_setNativeIndex(fText, offset);
        return offset == utext_getNativeIndex(fText);
    }

    int32_t next(int32_t n) override {
        if (!utext_moveIndex32(fText, n)) {
            lastCodePoint = U_SENTINEL;
            return BreakIterator::DONE;
        }
        lastCodePoint = utext_current32(fText);
        return current();
    }

    CodePointBreakIterator *createBufferClone(void *, int32_t &, UErrorCode &) override { return clone(); }

    CodePointBreakIterator &refreshInputText(UText *input, UErrorCode &status) override {
        setText(input, status);
        return *this;
    }

    UChar32 getLastCodePoint() const { return lastCodePoint; }

private:
    UText *fText = nullptr;
    UChar32 lastCodePoint = U_SENTINEL;
    mutable CharacterIterator *fCharIter = nullptr;

    int32_t here() const { return lastCodePoint == U_SENTINEL ? static_cast<int32_t>(BreakIterator::DONE) : current(); }
};

UOBJECT_DEFINE_RTTI_IMPLEMENTATION(CodePointBreakIterator)

}  // namespace PHP

using PHP::CodePointBreakIterator;

namespace {

RuleBasedBreakIterator *rules_of(BreakIterator *b) { return static_cast<RuleBasedBreakIterator *>(b); }

int32_t out(const UnicodeString &string, char16_t *buffer, int32_t capacity) {
    if (string.length() <= capacity) {
        string.extract(0, string.length(), buffer);
    }
    return string.length();
}

}  // namespace

extern "C" {

BreakIterator *blitz_brk_create(int32_t kind, const char *locale, UErrorCode *status) {
    Locale name = Locale::createFromName(locale);
    switch (kind) {
        case 0: return BreakIterator::createWordInstance(name, *status);
        case 1: return BreakIterator::createLineInstance(name, *status);
        case 2: return BreakIterator::createCharacterInstance(name, *status);
        case 3: return BreakIterator::createSentenceInstance(name, *status);
        default: return BreakIterator::createTitleInstance(name, *status);
    }
}

BreakIterator *blitz_brk_code_points() { return new CodePointBreakIterator(); }

BreakIterator *blitz_brk_of_rules(const char16_t *rules, int32_t length, UParseError *error, UErrorCode *status) {
    return new RuleBasedBreakIterator(UnicodeString(rules, length), *error, *status);
}

// The rules have to stay where they are as long as the iterator.
BreakIterator *blitz_brk_of_binary(const uint8_t *rules, uint32_t length, UErrorCode *status) {
    return new RuleBasedBreakIterator(rules, length, *status);
}

BreakIterator *blitz_brk_clone(const BreakIterator *b) { return b->clone(); }
void blitz_brk_delete(BreakIterator *b) { delete b; }
bool blitz_brk_equals(const BreakIterator *a, const BreakIterator *b) { return *a == *b; }

// The text has to stay where it is as long as the iterator. Answers whether
// the text could be opened.
bool blitz_brk_set_text(BreakIterator *b, const char *text, int64_t length, UErrorCode *status) {
    UText *utext = utext_openUTF8(nullptr, text, length, status);
    if (U_FAILURE(*status)) {
        return false;
    }
    b->setText(utext, *status);
    utext_close(utext);
    return true;
}

int32_t blitz_brk_move(BreakIterator *b, int32_t way, int32_t offset) {
    switch (way) {
        case 0: return b->first();
        case 1: return b->last();
        case 2: return b->next();
        case 3: return b->previous();
        case 4: return b->next(offset);
        case 5: return b->following(offset);
        case 6: return b->preceding(offset);
        default: return b->current();
    }
}

bool blitz_brk_is_boundary(BreakIterator *b, int32_t offset) { return b->isBoundary(offset); }

int32_t blitz_brk_locale(const BreakIterator *b, int32_t type, char *buffer, int32_t capacity, UErrorCode *status) {
    Locale locale = b->getLocale(static_cast<ULocDataLocaleType>(type), *status);
    int32_t length = static_cast<int32_t>(strlen(locale.getName()));
    if (length <= capacity) {
        memcpy(buffer, locale.getName(), length);
    }
    return length;
}

int32_t blitz_brk_class(const BreakIterator *b) {
    UClassID id = b->getDynamicClassID();
    if (id == RuleBasedBreakIterator::getStaticClassID()) {
        return 1;
    }
    return id == CodePointBreakIterator::getStaticClassID() ? 2 : 0;
}

const char *blitz_brk_type_name(const BreakIterator *b) { return typeid(*b).name(); }

int32_t blitz_brk_rules(BreakIterator *b, char16_t *buffer, int32_t capacity) {
    return out(rules_of(b)->getRules(), buffer, capacity);
}

int32_t blitz_brk_rule_status(BreakIterator *b) { return rules_of(b)->getRuleStatus(); }

int32_t blitz_brk_rule_statuses(BreakIterator *b, int32_t *values, int32_t capacity, UErrorCode *status) {
    return rules_of(b)->getRuleStatusVec(values, capacity, *status);
}

const uint8_t *blitz_brk_binary_rules(BreakIterator *b, uint32_t *length) { return rules_of(b)->getBinaryRules(*length); }

int32_t blitz_brk_last_code_point(const BreakIterator *b) {
    return static_cast<const CodePointBreakIterator *>(b)->getLastCodePoint();
}

}  // extern "C"

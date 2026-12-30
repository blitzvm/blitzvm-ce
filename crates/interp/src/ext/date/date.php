<?php
// The classes of the date extension. The methods with empty bodies are built
// in (see the module beside this file).

class DateError extends Error {}
class DateObjectError extends DateError {}
class DateRangeError extends DateError {}
class DateException extends Exception {}
class DateInvalidTimeZoneException extends DateException {}
class DateInvalidOperationException extends DateException {}
class DateMalformedStringException extends DateException {}
class DateMalformedIntervalStringException extends DateException {}
class DateMalformedPeriodStringException extends DateException {}

interface DateTimeInterface {
    public const string ATOM = DATE_ATOM;
    public const string COOKIE = DATE_COOKIE;
    public const string ISO8601 = DATE_ISO8601;
    public const string ISO8601_EXPANDED = DATE_ISO8601_EXPANDED;
    public const string RFC822 = DATE_RFC822;
    public const string RFC850 = DATE_RFC850;
    public const string RFC1036 = DATE_RFC1036;
    public const string RFC1123 = DATE_RFC1123;
    #[\Deprecated(since: '8.5', message: "as this format ignores the associated timezone and always uses GMT")]
    public const string RFC7231 = 'D, d M Y H:i:s \G\M\T';
    public const string RFC2822 = DATE_RFC2822;
    public const string RFC3339 = DATE_RFC3339;
    public const string RFC3339_EXTENDED = DATE_RFC3339_EXTENDED;
    public const string RSS = DATE_RSS;
    public const string W3C = DATE_W3C;

    public function format(string $format): string;
    public function getTimezone(): DateTimeZone|false;
    public function getOffset(): int;
    public function getTimestamp(): int;
    public function getMicrosecond(): int;
    public function diff(DateTimeInterface $targetObject, bool $absolute = false): DateInterval;
    #[\Deprecated(since: '8.5', message: 'this method is obsolete, as serialization hooks are provided by __unserialize() and __serialize()')]
    public function __wakeup(): void;
    public function __serialize(): array;
    public function __unserialize(array $data): void;
}

class DateTime implements DateTimeInterface {
    public function __construct(string $datetime = "now", ?DateTimeZone $timezone = null) {}
    public function __serialize(): array {}
    public function __unserialize(array $data): void {}
    #[\Deprecated(since: '8.5', message: 'this method is obsolete, as serialization hooks are provided by __unserialize() and __serialize()')]
    public function __wakeup(): void {}
    public static function __set_state(array $array): DateTime {}
    public static function createFromImmutable(DateTimeImmutable $object): static {}
    public static function createFromInterface(DateTimeInterface $object): static {}
    public static function createFromFormat(string $format, string $datetime, ?DateTimeZone $timezone = null): DateTime|false {}
    public static function createFromTimestamp(int|float $timestamp): static {}
    public static function getLastErrors(): array|false {}
    public function format(string $format): string {}
    public function modify(string $modifier): DateTime {}
    public function add(DateInterval $interval): DateTime {}
    public function sub(DateInterval $interval): DateTime {}
    public function getTimezone(): DateTimeZone|false {}
    public function setTimezone(DateTimeZone $timezone): DateTime {}
    public function getOffset(): int {}
    public function getMicrosecond(): int {}
    public function setTime(int $hour, int $minute, int $second = 0, int $microsecond = 0): DateTime {}
    public function setDate(int $year, int $month, int $day): DateTime {}
    public function setISODate(int $year, int $week, int $dayOfWeek = 1): DateTime {}
    public function setTimestamp(int $timestamp): DateTime {}
    public function setMicrosecond(int $microsecond): static {}
    public function getTimestamp(): int {}
    public function diff(DateTimeInterface $targetObject, bool $absolute = false): DateInterval {}
}

class DateTimeImmutable implements DateTimeInterface {
    public function __construct(string $datetime = "now", ?DateTimeZone $timezone = null) {}
    public function __serialize(): array {}
    public function __unserialize(array $data): void {}
    #[\Deprecated(since: '8.5', message: 'this method is obsolete, as serialization hooks are provided by __unserialize() and __serialize()')]
    public function __wakeup(): void {}
    public static function __set_state(array $array): static {}
    public static function createFromMutable(DateTime $object): static {}
    public static function createFromInterface(DateTimeInterface $object): static {}
    public static function createFromFormat(string $format, string $datetime, ?DateTimeZone $timezone = null): DateTimeImmutable|false {}
    public static function createFromTimestamp(int|float $timestamp): static {}
    public static function getLastErrors(): array|false {}
    public function format(string $format): string {}
    #[\NoDiscard(message: "as DateTimeImmutable::modify() does not modify the object itself")]
    public function modify(string $modifier): static {}
    #[\NoDiscard(message: "as DateTimeImmutable::add() does not modify the object itself")]
    public function add(DateInterval $interval): static {}
    #[\NoDiscard(message: "as DateTimeImmutable::sub() does not modify the object itself")]
    public function sub(DateInterval $interval): static {}
    public function getTimezone(): DateTimeZone|false {}
    #[\NoDiscard(message: "as DateTimeImmutable::setTimezone() does not modify the object itself")]
    public function setTimezone(DateTimeZone $timezone): static {}
    public function getOffset(): int {}
    public function getMicrosecond(): int {}
    #[\NoDiscard(message: "as DateTimeImmutable::setTime() does not modify the object itself")]
    public function setTime(int $hour, int $minute, int $second = 0, int $microsecond = 0): static {}
    #[\NoDiscard(message: "as DateTimeImmutable::setDate() does not modify the object itself")]
    public function setDate(int $year, int $month, int $day): static {}
    #[\NoDiscard(message: "as DateTimeImmutable::setISODate() does not modify the object itself")]
    public function setISODate(int $year, int $week, int $dayOfWeek = 1): static {}
    #[\NoDiscard(message: "as DateTimeImmutable::setTimestamp() does not modify the object itself")]
    public function setTimestamp(int $timestamp): static {}
    #[\NoDiscard(message: "as DateTimeImmutable::setMicrosecond() does not modify the object itself")]
    public function setMicrosecond(int $microsecond): static {}
    public function getTimestamp(): int {}
    public function diff(DateTimeInterface $targetObject, bool $absolute = false): DateInterval {}
}

class DateTimeZone {
    public const int AFRICA = 1;
    public const int AMERICA = 2;
    public const int ANTARCTICA = 4;
    public const int ARCTIC = 8;
    public const int ASIA = 16;
    public const int ATLANTIC = 32;
    public const int AUSTRALIA = 64;
    public const int EUROPE = 128;
    public const int INDIAN = 256;
    public const int PACIFIC = 512;
    public const int UTC = 1024;
    public const int ALL = 2047;
    public const int ALL_WITH_BC = 4095;
    public const int PER_COUNTRY = 4096;

    public function __construct(string $timezone) {}
    public function getName(): string {}
    public function getOffset(DateTimeInterface $datetime): int {}
    public function getTransitions(int $timestampBegin = PHP_INT_MIN, int $timestampEnd = 2147483647): array|false {}
    public function getLocation(): array|false {}
    public static function listAbbreviations(): array {}
    public static function listIdentifiers(int $timezoneGroup = DateTimeZone::ALL, ?string $countryCode = null): array {}
    public function __serialize(): array {}
    public function __unserialize(array $data): void {}
    #[\Deprecated(since: '8.5', message: 'this method is obsolete, as serialization hooks are provided by __unserialize() and __serialize()')]
    public function __wakeup(): void {}
    public static function __set_state(array $array): static {}
}

class DateInterval {
    public function __construct(string $duration) {}
    public static function createFromDateString(string $datetime): DateInterval {}
    public function format(string $format): string {}
    public function __serialize(): array {}
    public function __unserialize(array $data): void {}
    #[\Deprecated(since: '8.5', message: 'this method is obsolete, as serialization hooks are provided by __unserialize() and __serialize()')]
    public function __wakeup(): void {}
    public static function __set_state(array $array): static {}
}

class DatePeriod implements IteratorAggregate {
    public const int EXCLUDE_START_DATE = 1;
    public const int INCLUDE_END_DATE = 2;

    public(set) readonly ?DateTimeInterface $start;
    public(set) readonly ?DateTimeInterface $current;
    public(set) readonly ?DateTimeInterface $end;
    public(set) readonly ?DateInterval $interval;
    public(set) readonly int $recurrences;
    public(set) readonly bool $include_start_date;
    public(set) readonly bool $include_end_date;

    public static function createFromISO8601String(string $specification, int $options = 0): static {}
    public function __construct($start, $interval = null, $end = null, $options = null) {}
    public function getStartDate(): DateTimeInterface {}
    public function getEndDate(): ?DateTimeInterface {}
    public function getDateInterval(): DateInterval {}
    public function getRecurrences(): ?int {}
    public function getIterator(): Iterator {
        return new InternalIterator(fn (int $step) => $this->__step($step));
    }
    private function __step(int $step): ?DateTimeInterface {}
    public function __serialize(): array {}
    public function __unserialize(array $data): void {}
    #[\Deprecated(since: '8.5', message: 'this method is obsolete, as serialization hooks are provided by __unserialize() and __serialize()')]
    public function __wakeup(): void {}
    public static function __set_state(array $array): static {}
}

<?php
// Time\Duration. The methods with empty bodies are built in (see
// `duration.rs`).

namespace Time;

class TimeException extends \Exception {}

final class Duration {
    public(set) readonly int $seconds;
    public(set) readonly int $nanoseconds;
    public(set) readonly bool $negative;

    private function __construct() {
        throw new \Error('Cannot directly construct Time\\Duration, use Time\\Duration::from*() methods instead');
    }

    public function __unserialize(array $data): void {}
    public static function fromSeconds(int $seconds, int $nanoseconds = 0): Duration {}
    public static function fromNanoseconds(int $nanoseconds): Duration {}
    public static function fromMicroseconds(int $microseconds): Duration {}
    public static function fromMilliseconds(int $milliseconds): Duration {}
    public static function fromMinutes(int $minutes): Duration {}
    public static function fromHours(int $hours): Duration {}
    public static function fromIso8601DurationString(string $specification): Duration {}
    public function negate(): Duration {}
    public function absolute(): Duration {}
    public function add(Duration $duration): Duration {}
    public function sub(Duration $duration): Duration {}
    public function multiplyBy(int $factor): Duration {}
    public function divideBy(int $divisor): Duration {}
    public static function compare(Duration $a, Duration $b): int {}
}

<?php
// The class of ext/bcmath. Its methods are written in Rust; a number
// argument is declared mixed and checked there.

namespace BcMath {
    final readonly class Number implements \Stringable
    {
        public string $value;
        public int $scale;

        public function __construct(mixed $num) {}
        public function add(mixed $num, ?int $scale = null): Number {}
        public function sub(mixed $num, ?int $scale = null): Number {}
        public function mul(mixed $num, ?int $scale = null): Number {}
        public function div(mixed $num, ?int $scale = null): Number {}
        public function mod(mixed $num, ?int $scale = null): Number {}
        public function divmod(mixed $num, ?int $scale = null): array {}
        public function powmod(mixed $exponent, mixed $modulus, ?int $scale = null): Number {}
        public function pow(mixed $exponent, ?int $scale = null): Number {}
        public function sqrt(?int $scale = null): Number {}
        public function floor(): Number {}
        public function ceil(): Number {}
        public function round(int $precision = 0, \RoundingMode $mode = \RoundingMode::HalfAwayFromZero): Number {}
        public function compare(mixed $num, ?int $scale = null): int {}
        public function __toString(): string {}
        public function __serialize(): array {}
        public function __unserialize(array $data): void {}
    }
}

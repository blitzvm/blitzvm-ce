<?php
// The class of ext/gmp. Its methods are written in Rust; the number of an
// object is not a property.

final class GMP
{
    public function __construct(mixed $num = 0, int $base = 0) {}
    public function __serialize(): array {}
    public function __unserialize(array $data): void {}
    public function __debugInfo(): array {}
    public function __toString(): string {}
}

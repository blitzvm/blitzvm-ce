<?php
// The class of the fileinfo extension. Methods with an empty body are
// implemented in Rust.

class finfo {
    public function __construct(int $flags = FILEINFO_NONE, ?string $magic_database = null) {}
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class ' . static::class); }
    public function __serialize(): array { throw new Exception("Serialization of '" . get_debug_type($this) . "' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of '" . get_debug_type($this) . "' is not allowed"); }

    public function file(string $filename, int $flags = FILEINFO_NONE, $context = null): string|false {}
    public function buffer(string $string, int $flags = FILEINFO_NONE, $context = null): string|false {}
    public function set_flags(int $flags): true {}
}

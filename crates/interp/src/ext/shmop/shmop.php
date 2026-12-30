<?php
// The object of the shmop extension. Its contents live in Rust.

final class Shmop {
    public function __construct() { throw new Error('Cannot directly construct Shmop, use shmop_open() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class Shmop'); }
    public function __serialize(): array { throw new Exception("Serialization of 'Shmop' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'Shmop' is not allowed"); }
}

<?php
// The object of the sysvsem extension. Its contents live in Rust.

final class SysvSemaphore {
    public function __construct() { throw new Error('Cannot directly construct SysvSemaphore, use sem_get() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class SysvSemaphore'); }
    public function __serialize(): array { throw new Exception("Serialization of 'SysvSemaphore' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'SysvSemaphore' is not allowed"); }
}

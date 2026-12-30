<?php
// The object of the sysvshm extension. Its contents live in Rust.

final class SysvSharedMemory {
    public function __construct() { throw new Error('Cannot directly construct SysvSharedMemory, use shm_attach() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class SysvSharedMemory'); }
    public function __serialize(): array { throw new Exception("Serialization of 'SysvSharedMemory' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'SysvSharedMemory' is not allowed"); }
}

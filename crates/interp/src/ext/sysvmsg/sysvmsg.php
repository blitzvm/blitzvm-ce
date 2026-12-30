<?php
// The object of the sysvmsg extension. Its contents live in Rust.

final class SysvMessageQueue {
    public function __construct() { throw new Error('Cannot directly construct SysvMessageQueue, use msg_get_queue() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class SysvMessageQueue'); }
    public function __serialize(): array { throw new Exception("Serialization of 'SysvMessageQueue' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'SysvMessageQueue' is not allowed"); }
}

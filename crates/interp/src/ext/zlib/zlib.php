<?php
// The objects of the zlib extension. Their contents live in Rust.

final class InflateContext {
    public function __construct() { throw new Error('Cannot directly construct InflateContext, use inflate_init() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class InflateContext'); }
    public function __serialize(): array { throw new Exception("Serialization of 'InflateContext' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'InflateContext' is not allowed"); }
}

final class DeflateContext {
    public function __construct() { throw new Error('Cannot directly construct DeflateContext, use deflate_init() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class DeflateContext'); }
    public function __serialize(): array { throw new Exception("Serialization of 'DeflateContext' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'DeflateContext' is not allowed"); }
}

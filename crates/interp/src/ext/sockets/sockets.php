<?php
// The classes of the sockets extension. What the objects hold lives in Rust.

final class Socket {
    public function __construct() { throw new Error('Cannot directly construct Socket, use socket_create() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class Socket'); }
    public function __serialize(): array { throw new Exception("Serialization of 'Socket' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'Socket' is not allowed"); }
}

final class AddressInfo {
    public function __construct() { throw new Error('Cannot directly construct AddressInfo, use socket_addrinfo_lookup() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class AddressInfo'); }
    public function __serialize(): array { throw new Exception("Serialization of 'AddressInfo' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'AddressInfo' is not allowed"); }
}

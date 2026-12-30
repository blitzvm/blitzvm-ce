<?php
// The objects of the ldap extension. What they stand for lives in Rust.

namespace LDAP;

final class Connection {
    public function __construct() { throw new \Error('Cannot directly construct LDAP\Connection, use ldap_connect() instead'); }
    public function __serialize(): array { throw new \Exception("Serialization of 'LDAP\Connection' is not allowed"); }
    public function __unserialize(array $data): void { throw new \Exception("Unserialization of 'LDAP\Connection' is not allowed"); }
}

final class Result {
    public function __construct() { throw new \Error('Cannot directly construct LDAP\Result, use the dedicated functions instead'); }
    public function __serialize(): array { throw new \Exception("Serialization of 'LDAP\Result' is not allowed"); }
    public function __unserialize(array $data): void { throw new \Exception("Unserialization of 'LDAP\Result' is not allowed"); }
}

final class ResultEntry {
    public function __construct() { throw new \Error('Cannot directly construct LDAP\ResultEntry, use the dedicated functions instead'); }
    public function __serialize(): array { throw new \Exception("Serialization of 'LDAP\ResultEntry' is not allowed"); }
    public function __unserialize(array $data): void { throw new \Exception("Unserialization of 'LDAP\ResultEntry' is not allowed"); }
}

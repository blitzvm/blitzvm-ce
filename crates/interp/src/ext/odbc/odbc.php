<?php
// The objects of the odbc extension. What they stand for lives in Rust.

namespace Odbc;

final class Connection {
    public function __construct() { throw new \Error('Cannot directly construct Odbc\Connection, use odbc_connect() or odbc_pconnect() instead'); }
    public function __serialize(): array { throw new \Exception("Serialization of 'Odbc\Connection' is not allowed"); }
    public function __unserialize(array $data): void { throw new \Exception("Unserialization of 'Odbc\Connection' is not allowed"); }
}

final class Result {
    public function __construct() { throw new \Error('Cannot directly construct Odbc\Result, use an appropriate odbc_* function instead'); }
    public function __serialize(): array { throw new \Exception("Serialization of 'Odbc\Result' is not allowed"); }
    public function __unserialize(array $data): void { throw new \Exception("Unserialization of 'Odbc\Result' is not allowed"); }
}

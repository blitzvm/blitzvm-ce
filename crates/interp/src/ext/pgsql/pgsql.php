<?php
// The objects of the pgsql extension. What they stand for lives in Rust.

namespace PgSql;

final class Connection {
    public function __construct() { throw new \Error('Cannot directly construct PgSql\Connection, use pg_connect() or pg_pconnect() instead'); }
    public function __serialize(): array { throw new \Exception("Serialization of 'PgSql\Connection' is not allowed"); }
    public function __unserialize(array $data): void { throw new \Exception("Unserialization of 'PgSql\Connection' is not allowed"); }
}

final class Result {
    public function __construct() { throw new \Error('Cannot directly construct PgSql\Result, use a dedicated function instead'); }
    public function __serialize(): array { throw new \Exception("Serialization of 'PgSql\Result' is not allowed"); }
    public function __unserialize(array $data): void { throw new \Exception("Unserialization of 'PgSql\Result' is not allowed"); }
}

final class Lob {
    public function __construct() { throw new \Error('Cannot directly construct PgSql\Lob, use pg_lo_open() instead'); }
    public function __serialize(): array { throw new \Exception("Serialization of 'PgSql\Lob' is not allowed"); }
    public function __unserialize(array $data): void { throw new \Exception("Unserialization of 'PgSql\Lob' is not allowed"); }
}

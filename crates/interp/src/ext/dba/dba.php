<?php
// The object of the dba extension. What it stands for lives in Rust.

namespace Dba;

final class Connection {
    public function __construct() { throw new \Error('Cannot directly construct Dba\Connection, use dba_open() or dba_popen() instead'); }
    public function __serialize(): array { throw new \Exception("Serialization of 'Dba\Connection' is not allowed"); }
    public function __unserialize(array $data): void { throw new \Exception("Unserialization of 'Dba\Connection' is not allowed"); }
}

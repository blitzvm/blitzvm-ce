<?php
// The object of the ftp extension. The connection lives in Rust.

namespace FTP;

final class Connection {
    public function __construct() { throw new \Error('Cannot directly construct FTP\Connection, use ftp_connect() or ftp_ssl_connect() instead'); }
    public function __clone() { throw new \Error('Trying to clone an uncloneable object of class FTP\Connection'); }
    public function __serialize(): array { throw new \Exception("Serialization of 'FTP\Connection' is not allowed"); }
    public function __unserialize(array $data): void { throw new \Exception("Unserialization of 'FTP\Connection' is not allowed"); }
}

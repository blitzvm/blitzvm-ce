<?php
// The class of the Firebird driver. The method is implemented in Rust.

namespace Pdo;

class Firebird extends \PDO
{
    public const int ATTR_DATE_FORMAT = 1000;
    public const int ATTR_TIME_FORMAT = 1001;
    public const int ATTR_TIMESTAMP_FORMAT = 1002;
    public const int TRANSACTION_ISOLATION_LEVEL = 1003;
    public const int READ_COMMITTED = 1004;
    public const int REPEATABLE_READ = 1005;
    public const int SERIALIZABLE = 1006;
    public const int WRITABLE_TRANSACTION = 1007;

    public static function getApiVersion(): int {}
}

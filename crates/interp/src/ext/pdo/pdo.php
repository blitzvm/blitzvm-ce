<?php
// The PDO classes. Methods with an empty body are implemented in Rust.

class PDOException extends RuntimeException {
    public ?array $errorInfo = null;
}

class PDO {
    public const int PARAM_NULL = 0;
    public const int PARAM_BOOL = 5;
    public const int PARAM_INT = 1;
    public const int PARAM_STR = 2;
    public const int PARAM_LOB = 3;
    public const int PARAM_STMT = 4;
    public const int PARAM_INPUT_OUTPUT = 2147483648;
    public const int PARAM_STR_NATL = 1073741824;
    public const int PARAM_STR_CHAR = 536870912;
    public const int PARAM_EVT_ALLOC = 0;
    public const int PARAM_EVT_FREE = 1;
    public const int PARAM_EVT_EXEC_PRE = 2;
    public const int PARAM_EVT_EXEC_POST = 3;
    public const int PARAM_EVT_FETCH_PRE = 4;
    public const int PARAM_EVT_FETCH_POST = 5;
    public const int PARAM_EVT_NORMALIZE = 6;
    public const int FETCH_DEFAULT = 0;
    public const int FETCH_LAZY = 1;
    public const int FETCH_ASSOC = 2;
    public const int FETCH_NUM = 3;
    public const int FETCH_BOTH = 4;
    public const int FETCH_OBJ = 5;
    public const int FETCH_BOUND = 6;
    public const int FETCH_COLUMN = 7;
    public const int FETCH_CLASS = 8;
    public const int FETCH_INTO = 9;
    public const int FETCH_FUNC = 10;
    public const int FETCH_GROUP = 32;
    public const int FETCH_UNIQUE = 64;
    public const int FETCH_KEY_PAIR = 12;
    public const int FETCH_CLASSTYPE = 128;
    public const int FETCH_SERIALIZE = 512;
    public const int FETCH_PROPS_LATE = 256;
    public const int FETCH_NAMED = 11;
    public const int ATTR_AUTOCOMMIT = 0;
    public const int ATTR_PREFETCH = 1;
    public const int ATTR_TIMEOUT = 2;
    public const int ATTR_ERRMODE = 3;
    public const int ATTR_SERVER_VERSION = 4;
    public const int ATTR_CLIENT_VERSION = 5;
    public const int ATTR_SERVER_INFO = 6;
    public const int ATTR_CONNECTION_STATUS = 7;
    public const int ATTR_CASE = 8;
    public const int ATTR_CURSOR_NAME = 9;
    public const int ATTR_CURSOR = 10;
    public const int ATTR_ORACLE_NULLS = 11;
    public const int ATTR_PERSISTENT = 12;
    public const int ATTR_STATEMENT_CLASS = 13;
    public const int ATTR_FETCH_TABLE_NAMES = 14;
    public const int ATTR_FETCH_CATALOG_NAMES = 15;
    public const int ATTR_DRIVER_NAME = 16;
    public const int ATTR_STRINGIFY_FETCHES = 17;
    public const int ATTR_MAX_COLUMN_LEN = 18;
    public const int ATTR_EMULATE_PREPARES = 20;
    public const int ATTR_DEFAULT_FETCH_MODE = 19;
    public const int ATTR_DEFAULT_STR_PARAM = 21;
    public const int ERRMODE_SILENT = 0;
    public const int ERRMODE_WARNING = 1;
    public const int ERRMODE_EXCEPTION = 2;
    public const int CASE_NATURAL = 0;
    public const int CASE_LOWER = 2;
    public const int CASE_UPPER = 1;
    public const int NULL_NATURAL = 0;
    public const int NULL_EMPTY_STRING = 1;
    public const int NULL_TO_STRING = 2;
    public const string ERR_NONE = '00000';
    public const int FETCH_ORI_NEXT = 0;
    public const int FETCH_ORI_PRIOR = 1;
    public const int FETCH_ORI_FIRST = 2;
    public const int FETCH_ORI_LAST = 3;
    public const int FETCH_ORI_ABS = 4;
    public const int FETCH_ORI_REL = 5;
    public const int CURSOR_FWDONLY = 0;
    public const int CURSOR_SCROLL = 1;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Sqlite::DETERMINISTIC instead')]
    public const int SQLITE_DETERMINISTIC = 2048;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Sqlite::ATTR_OPEN_FLAGS instead')]
    public const int SQLITE_ATTR_OPEN_FLAGS = 1000;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Sqlite::OPEN_READONLY instead')]
    public const int SQLITE_OPEN_READONLY = 1;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Sqlite::OPEN_READWRITE instead')]
    public const int SQLITE_OPEN_READWRITE = 2;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Sqlite::OPEN_CREATE instead')]
    public const int SQLITE_OPEN_CREATE = 4;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Sqlite::ATTR_READONLY_STATEMENT instead')]
    public const int SQLITE_ATTR_READONLY_STATEMENT = 1001;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Sqlite::ATTR_EXTENDED_RESULT_CODES instead')]
    public const int SQLITE_ATTR_EXTENDED_RESULT_CODES = 1002;

    #[\Deprecated(since: '8.5', message: 'use Pdo\Odbc::ATTR_USE_CURSOR_LIBRARY instead')]
    public const int ODBC_ATTR_USE_CURSOR_LIBRARY = 1000;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Odbc::ATTR_ASSUME_UTF8 instead')]
    public const int ODBC_ATTR_ASSUME_UTF8 = 1001;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Odbc::SQL_USE_IF_NEEDED instead')]
    public const int ODBC_SQL_USE_IF_NEEDED = 0;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Odbc::SQL_USE_DRIVER instead')]
    public const int ODBC_SQL_USE_DRIVER = 2;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Odbc::SQL_USE_ODBC instead')]
    public const int ODBC_SQL_USE_ODBC = 1;

    #[\Deprecated(since: '8.5', message: 'use Pdo\Pgsql::ATTR_DISABLE_PREPARES instead')]
    public const int PGSQL_ATTR_DISABLE_PREPARES = 1000;
    #[\Deprecated(since: '8.5')]
    public const int PGSQL_TRANSACTION_IDLE = 0;
    #[\Deprecated(since: '8.5')]
    public const int PGSQL_TRANSACTION_ACTIVE = 1;
    #[\Deprecated(since: '8.5')]
    public const int PGSQL_TRANSACTION_INTRANS = 2;
    #[\Deprecated(since: '8.5')]
    public const int PGSQL_TRANSACTION_INERROR = 3;
    #[\Deprecated(since: '8.5')]
    public const int PGSQL_TRANSACTION_UNKNOWN = 4;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Firebird::ATTR_DATE_FORMAT instead')]
    public const int FB_ATTR_DATE_FORMAT = 1000;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Firebird::ATTR_TIME_FORMAT instead')]
    public const int FB_ATTR_TIME_FORMAT = 1001;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Firebird::ATTR_TIMESTAMP_FORMAT instead')]
    public const int FB_ATTR_TIMESTAMP_FORMAT = 1002;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_USE_BUFFERED_QUERY instead')]
    public const int MYSQL_ATTR_USE_BUFFERED_QUERY = 1000;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_LOCAL_INFILE instead')]
    public const int MYSQL_ATTR_LOCAL_INFILE = 1001;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_INIT_COMMAND instead')]
    public const int MYSQL_ATTR_INIT_COMMAND = 1002;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_COMPRESS instead')]
    public const int MYSQL_ATTR_COMPRESS = 1003;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_DIRECT_QUERY instead')]
    public const int MYSQL_ATTR_DIRECT_QUERY = 20;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_FOUND_ROWS instead')]
    public const int MYSQL_ATTR_FOUND_ROWS = 1004;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_IGNORE_SPACE instead')]
    public const int MYSQL_ATTR_IGNORE_SPACE = 1005;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_SSL_KEY instead')]
    public const int MYSQL_ATTR_SSL_KEY = 1006;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_SSL_CERT instead')]
    public const int MYSQL_ATTR_SSL_CERT = 1007;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_SSL_CA instead')]
    public const int MYSQL_ATTR_SSL_CA = 1008;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_SSL_CAPATH instead')]
    public const int MYSQL_ATTR_SSL_CAPATH = 1009;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_SSL_CIPHER instead')]
    public const int MYSQL_ATTR_SSL_CIPHER = 1010;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_SERVER_PUBLIC_KEY instead')]
    public const int MYSQL_ATTR_SERVER_PUBLIC_KEY = 1011;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_MULTI_STATEMENTS instead')]
    public const int MYSQL_ATTR_MULTI_STATEMENTS = 1012;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_SSL_VERIFY_SERVER_CERT instead')]
    public const int MYSQL_ATTR_SSL_VERIFY_SERVER_CERT = 1013;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Mysql::ATTR_LOCAL_INFILE_DIRECTORY instead')]
    public const int MYSQL_ATTR_LOCAL_INFILE_DIRECTORY = 1014;

    #[\Deprecated(since: '8.5', message: 'use Pdo\Dblib::ATTR_CONNECTION_TIMEOUT instead')]
    public const int DBLIB_ATTR_CONNECTION_TIMEOUT = 1000;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Dblib::ATTR_QUERY_TIMEOUT instead')]
    public const int DBLIB_ATTR_QUERY_TIMEOUT = 1001;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Dblib::ATTR_STRINGIFY_UNIQUEIDENTIFIER instead')]
    public const int DBLIB_ATTR_STRINGIFY_UNIQUEIDENTIFIER = 1002;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Dblib::ATTR_VERSION instead')]
    public const int DBLIB_ATTR_VERSION = 1003;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Dblib::ATTR_TDS_VERSION instead')]
    public const int DBLIB_ATTR_TDS_VERSION = 1004;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Dblib::ATTR_SKIP_EMPTY_ROWSETS instead')]
    public const int DBLIB_ATTR_SKIP_EMPTY_ROWSETS = 1005;
    #[\Deprecated(since: '8.5', message: 'use Pdo\Dblib::ATTR_DATETIME_CONVERT instead')]
    public const int DBLIB_ATTR_DATETIME_CONVERT = 1006;

    public function __construct(string $dsn, ?string $username = null, #[\SensitiveParameter] ?string $password = null, ?array $options = null) {}
    public static function connect(string $dsn, ?string $username = null, #[\SensitiveParameter] ?string $password = null, ?array $options = null): static {}
    public function beginTransaction(): bool {}
    public function commit(): bool {}
    public function errorCode(): ?string {}
    public function errorInfo(): array {}
    public function exec(string $statement): int|false {}
    public function getAttribute(int $attribute): mixed {}
    public static function getAvailableDrivers(): array {}
    public function inTransaction(): bool {}
    public function lastInsertId(?string $name = null): string|false {}
    public function prepare(string $query, array $options = []): PDOStatement|false {}
    public function query(string $query, ?int $fetchMode = null, mixed ...$fetchModeArgs): PDOStatement|false {}
    public function quote(string $string, int $type = PDO::PARAM_STR): string|false {}
    public function rollBack(): bool {}
    public function setAttribute(int $attribute, mixed $value): bool {}
}

class PDOStatement implements IteratorAggregate {
    public string $queryString {
        set {
            if (isset($this->queryString)) {
                throw new Error('Property queryString is read only');
            }
            $this->queryString = $value;
        }
    }

    public function bindColumn(string|int $column, mixed &$var, int $type = PDO::PARAM_STR, int $maxLength = 0, mixed $driverOptions = null): bool {}
    public function bindParam(string|int $param, mixed &$var, int $type = PDO::PARAM_STR, int $maxLength = 0, mixed $driverOptions = null): bool {}
    public function bindValue(string|int $param, mixed $value, int $type = PDO::PARAM_STR): bool {}
    public function closeCursor(): bool {}
    public function columnCount(): int {}
    public function debugDumpParams(): ?bool {}
    public function errorCode(): ?string {}
    public function errorInfo(): array {}
    public function execute(?array $params = null): bool {}
    public function fetch(int $mode = PDO::FETCH_DEFAULT, int $cursorOrientation = PDO::FETCH_ORI_NEXT, int $cursorOffset = 0): mixed {}
    public function fetchAll(int $mode = PDO::FETCH_DEFAULT, mixed ...$args): array {}
    public function fetchColumn(int $column = 0): mixed {}
    public function fetchObject(?string $class = "stdClass", array $constructorArgs = []): object|false {}
    public function getAttribute(int $name): mixed {}
    public function getColumnMeta(int $column): array|false {}
    public function nextRowset(): bool {}
    public function rowCount(): int {}
    public function setAttribute(int $attribute, mixed $value): bool {}
    public function setFetchMode(int $mode, mixed ...$args): true {}

    public function getIterator(): Iterator {
        for ($key = 0; ($row = $this->__row()) !== null; $key++) {
            yield $key => $row[0];
        }
    }

    private function __row(): ?array {}
}

// A row read column by column as it is asked for (PDO::FETCH_LAZY). Offsets
// work as for ArrayAccess without the class being one.
final class PDORow {
    public function __get($name) {}
    public function __isset($name) {}
    public function __set($name, $value) { throw new Error('Cannot write to PDORow property'); }
    public function __unset($name) { throw new Error('Cannot unset PDORow property'); }
    public function __debugInfo(): array {}
    private function offsetGet(mixed $offset): mixed {}
    private function offsetExists(mixed $offset): bool {}
    private function offsetSet(mixed $offset, mixed $value): void {
        throw new Error($offset === null ? 'Cannot append to PDORow offset' : 'Cannot write to PDORow offset');
    }
    private function offsetUnset(mixed $offset): void { throw new Error('Cannot unset PDORow offset'); }
}

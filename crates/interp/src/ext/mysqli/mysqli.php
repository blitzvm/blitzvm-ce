<?php
// The classes of ext/mysqli. Methods with an empty body are written in Rust.

final class mysqli_sql_exception extends RuntimeException {
    protected string $sqlstate = "00000";
    public function getSqlState(): string { return $this->sqlstate; }
}

final class mysqli_driver {
    public string $client_info;
    public int $client_version;
    public int $driver_version;
    public int $report_mode {
        get => mysqli_driver::__report(null);
        set { mysqli_driver::__report($value); }
    }
    public function __construct() {
        $this->client_info = mysqli_get_client_info();
        $this->client_version = mysqli_get_client_version();
        $this->driver_version = 101009;
    }
    private static function __report(?int $mode): int {}
}

class mysqli {
    public int|string $affected_rows;
    public string $client_info;
    public int $client_version;
    public int $connect_errno;
    public ?string $connect_error;
    public int $errno;
    public string $error;
    public array $error_list;
    public int $field_count;
    public string $host_info;
    public ?string $info;
    public int|string $insert_id;
    public string $server_info;
    public int $server_version;
    public string $sqlstate;
    public int $protocol_version;
    public int $thread_id;
    public int $warning_count;

    public function __construct(?string $hostname = null, ?string $username = null, #[\SensitiveParameter] ?string $password = null, ?string $database = null, ?int $port = null, ?string $socket = null) {}
    public function autocommit(bool $enable): bool {}
    public function begin_transaction(int $flags = 0, ?string $name = null): bool {}
    public function change_user(string $username, #[\SensitiveParameter] string $password, ?string $database): bool {}
    public function character_set_name(): string {}
    public function close(): true {}
    public function commit(int $flags = 0, ?string $name = null): bool {}
    public function connect(?string $hostname = null, ?string $username = null, #[\SensitiveParameter] ?string $password = null, ?string $database = null, ?int $port = null, ?string $socket = null): bool {}
    #[\Deprecated(since: '8.6', message: 'did you mean mysqli_character_set_name()?')]
    public function get_charset(): ?object {}
    public function execute_query(string $query, ?array $params = null): mysqli_result|bool {}
    #[\Deprecated(since: '8.1', message: 'use mysqli_get_client_info() instead')]
    public function get_client_info(): string {}
    public function get_server_info(): string {}
    public function get_warnings(): mysqli_warning|false {}
    #[\Deprecated(since: '8.1', message: 'replace calls to parent::init() with parent::__construct()')]
    public function init() {}
    #[\Deprecated(since: '8.4', message: 'use KILL CONNECTION/QUERY SQL statement instead')]
    public function kill(int $process_id): bool {}
    public function multi_query(string $query): bool {}
    public function more_results(): bool {}
    public function next_result(): bool {}
    #[\Deprecated(since: '8.4', message: 'because the reconnect feature has been removed in PHP 8.2 and this method is now redundant')]
    public function ping(): bool {}
    public function debug(string $options): true {}
    public function dump_debug_info(): bool {}
    public function get_connection_stats(): array {}
    public static function poll(?array &$read, ?array &$error, array &$reject, int $seconds, int $microseconds = 0): int|false {}
    public function reap_async_query(): mysqli_result|bool {}
    #[\Deprecated(since: '8.4', message: 'use FLUSH SQL statement instead')]
    public function refresh(int $flags): bool {}
    public function prepare(string $query): mysqli_stmt|false {}
    public function query(string $query, int $result_mode = MYSQLI_STORE_RESULT): mysqli_result|bool {}
    public function real_connect(?string $hostname = null, ?string $username = null, #[\SensitiveParameter] ?string $password = null, ?string $database = null, ?int $port = null, ?string $socket = null, int $flags = 0): bool {}
    public function real_escape_string(string $string): string {}
    public function quote_string(string $string): string {}
    public function escape_string(string $string): string {}
    public function real_query(string $query): bool {}
    public function release_savepoint(string $name): bool {}
    public function rollback(int $flags = 0, ?string $name = null): bool {}
    public function savepoint(string $name): bool {}
    public function select_db(string $database): bool {}
    public function set_charset(string $charset): bool {}
    public function options(int $option, $value): bool {}
    public function set_opt(int $option, $value): bool {}
    public function ssl_set(?string $key, ?string $certificate, ?string $ca_certificate, ?string $ca_path, ?string $cipher_algos): true {}
    public function stat(): string|false {}
    #[\Deprecated(since: '8.6', message: 'use mysqli::prepare() instead')]
    public function stmt_init(): mysqli_stmt|false {}
    public function store_result(int $mode = 0): mysqli_result|false {}
    public function thread_safe(): bool {}
    public function use_result(): mysqli_result|false {}
}

class mysqli_result implements IteratorAggregate {
    public int $current_field;
    public int $field_count;
    public ?array $lengths;
    public int|string $num_rows;
    public int $type;

    public function __construct(mysqli $mysql, int $result_mode = MYSQLI_STORE_RESULT) {}
    public function close(): void {}
    public function free(): void {}
    public function data_seek(int $offset): bool {}
    public function fetch_field(): object|false {}
    public function fetch_fields(): array {}
    public function fetch_field_direct(int $index): object|false {}
    public function fetch_all(int $mode = MYSQLI_NUM): array {}
    public function fetch_array(int $mode = MYSQLI_BOTH): array|null|false {}
    public function fetch_assoc(): array|null|false {}
    public function fetch_object(string $class = "stdClass", array $constructor_args = []): object|null|false {}
    public function fetch_row(): array|null|false {}
    public function fetch_column(int $column = 0): null|int|float|string|false {}
    public function field_seek(int $index): true {}
    public function free_result(): void {}
    private function __rewind(): bool {}
    public function getIterator(): Iterator {
        if (!$this->__rewind()) {
            return;
        }
        while (($row = $this->fetch_assoc()) !== null && $row !== false) {
            yield $row;
        }
    }
}

class mysqli_stmt {
    public int|string $affected_rows;
    public int|string $insert_id;
    public int|string $num_rows;
    public int $param_count;
    public int $field_count;
    public int $errno;
    public string $error;
    public array $error_list;
    public string $sqlstate;
    public int $id;

    public function __construct(mysqli $mysql, ?string $query = null) {}
    public function attr_get(int $attribute): int {}
    public function attr_set(int $attribute, int $value): bool {}
    public function bind_param(string $types, mixed &...$vars): bool {}
    public function bind_result(mixed &...$vars): bool {}
    public function close(): true {}
    public function data_seek(int $offset): void {}
    public function execute(?array $params = null): bool {}
    public function fetch(): ?bool {}
    public function get_warnings(): mysqli_warning|false {}
    public function result_metadata(): mysqli_result|false {}
    public function more_results(): bool {}
    public function next_result(): bool {}
    public function num_rows(): int|string {}
    public function send_long_data(int $param_num, string $data): bool {}
    public function free_result(): void {}
    public function reset(): bool {}
    public function prepare(string $query): bool {}
    public function store_result(): bool {}
    public function get_result(): mysqli_result|false {}
}

final class mysqli_warning {
    public string $message;
    public string $sqlstate;
    public int $errno;
    private array $following = [];
    private function __construct() {}
    public function next(): bool {
        $next = array_shift($this->following);
        if ($next === null) {
            return false;
        }
        [$this->errno, $this->message] = $next;
        return true;
    }
}

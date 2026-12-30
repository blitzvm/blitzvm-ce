--TEST--
A persistent PDO MySQL connection is rolled back when released and keeps its session, as in PHP
--SKIPIF--
<?php
if (!str_contains(basename(PHP_BINARY), 'blitz')) die('skip the server modes of blitz-core');
if (!getenv('PDO_MYSQL_TEST_DSN')) die('skip no server: PDO_MYSQL_TEST_DSN is not set');
?>
--EXTENSIONS--
pdo_mysql
--FILE--
<?php
$script = sys_get_temp_dir() . '/release_mysql_' . getmypid() . '.php';
file_put_contents($script, <<<'PHP'
<?php
$handler = function () {
    static $first;
    $table = getenv('PROBE_TABLE');
    $db = new PDO(getenv('PDO_MYSQL_TEST_DSN'), getenv('PDO_MYSQL_TEST_USER') ?: null,
        getenv('PDO_MYSQL_TEST_PASS') ?: null, [PDO::ATTR_PERSISTENT => true]);
    $one = fn($sql) => $db->query($sql)->fetchColumn();
    $id = $one('SELECT CONNECTION_ID()');
    $first ??= $id;
    echo 'same session: ', var_export($id === $first, true), "\n";
    echo 'in a transaction: ', var_export($db->inTransaction(), true), "\n";
    echo 'variable: ', var_export($one('SELECT @probe'), true), "\n";
    $db->exec('CREATE TEMPORARY TABLE IF NOT EXISTS probe (x int) ENGINE=InnoDB');
    echo 'rows: ', $one('SELECT count(*) FROM probe'), "\n";
    $db->exec('SET @probe = 1');
    $db->exec('START TRANSACTION');
    $db->exec('INSERT INTO probe VALUES (1)');
    $db->query("SELECT x FROM $table FOR UPDATE")->fetchAll();
};
while (frankenphp_handle_request($handler)) {}
PHP);

function serve(array $args): array {
    $log = tempnam(sys_get_temp_dir(), 'log');
    $server = proc_open([PHP_BINARY, ...$args], [1 => ['file', $log, 'a'], 2 => ['file', $log, 'a']], $pipes);
    for ($i = 0; $i < 500; $i++) {
        if (preg_match('~\(http://127\.0\.0\.1:(\d+)\) started~', file_get_contents($log), $m)) {
            return [$server, "http://127.0.0.1:$m[1]", $log];
        }
        usleep(10000);
    }
    die('the server did not start: ' . file_get_contents($log));
}
function stop(array $server): void {
    proc_terminate($server[0]);
    proc_close($server[0]);
    unlink($server[2]);
}

$db = new PDO(getenv('PDO_MYSQL_TEST_DSN'), getenv('PDO_MYSQL_TEST_USER') ?: null, getenv('PDO_MYSQL_TEST_PASS') ?: null);
$table = 'release_probe_' . getmypid();
$db->exec("CREATE TABLE $table (x int PRIMARY KEY) ENGINE=InnoDB");
$db->exec("INSERT INTO $table VALUES (1)");
$db->exec('SET innodb_lock_wait_timeout = 1');
putenv("PROBE_TABLE=$table");

$server = serve(['serve', '--port', '0', '--worker', $script]);
echo file_get_contents("$server[1]/");
// Without another request: the lock went when the request let go.
try {
    echo 'updated: ', $db->exec("UPDATE $table SET x = 2"), "\n";
} catch (PDOException $e) {
    echo $e->getMessage(), "\n";
}
echo "-- next request\n", file_get_contents("$server[1]/");
stop($server);
unlink($script);
$db->exec("DROP TABLE $table");
?>
--EXPECT--
same session: true
in a transaction: false
variable: NULL
rows: 0
updated: 1
-- next request
same session: true
in a transaction: false
variable: 1
rows: 0

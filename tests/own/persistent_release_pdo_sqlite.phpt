--TEST--
A persistent SQLite connection keeps no transaction and no PHP function of an earlier request
--SKIPIF--
<?php
if (!str_contains(basename(PHP_BINARY), 'blitz')) die('skip the server modes of blitz-core');
?>
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
$script = sys_get_temp_dir() . '/release_sqlite_' . getmypid() . '.php';
file_put_contents($script, <<<'PHP'
<?php
$handler = function () {
    $db = new Pdo\Sqlite('sqlite::memory:', null, null, [PDO::ATTR_PERSISTENT => true]);
    $db->exec('CREATE TABLE IF NOT EXISTS t (x)');
    echo 'rows ', $db->query('SELECT count(*) FROM t')->fetchColumn(), "\n";
    echo 'in a transaction: ', var_export($db->inTransaction(), true), "\n";
    foreach (['f()', 'a(1)', "'a' < 'b' COLLATE c"] as $use) {
        try {
            $db->query("SELECT $use");
            echo "$use is there\n";
        } catch (PDOException $e) {
            echo $e->getMessage(), "\n";
        }
    }
    $db->createFunction('f', fn() => 1);
    $db->createAggregate('a', fn($c) => $c, fn($c) => 1, 1);
    $db->createCollation('c', 'strcmp');
    $db->setAuthorizer(fn($action) => Pdo\Sqlite::OK);
    $db->beginTransaction();
    $db->exec('INSERT INTO t VALUES (1)');
    // One object of two going leaves the transaction to the other.
    $second = new Pdo\Sqlite('sqlite::memory:', null, null, [PDO::ATTR_PERSISTENT => true]);
    unset($db);
    echo 'second object: ', var_export($second->inTransaction(), true), "\n";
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

$server = serve(['serve', '--port', '0', '--worker', $script]);
echo file_get_contents("$server[1]/");
echo "-- next request\n", file_get_contents("$server[1]/");
stop($server);
unlink($script);
?>
--EXPECT--
rows 0
in a transaction: false
SQLSTATE[HY000]: General error: 1 no such function: f
SQLSTATE[HY000]: General error: 1 no such function: a
SQLSTATE[HY000]: General error: 1 no such collation sequence: c
second object: true
-- next request
rows 0
in a transaction: false
SQLSTATE[HY000]: General error: 1 no such function: f
SQLSTATE[HY000]: General error: 1 no such function: a
SQLSTATE[HY000]: General error: 1 no such collation sequence: c
second object: true

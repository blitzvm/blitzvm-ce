--TEST--
A persistent PDO PostgreSQL connection is cleaned when its last object goes
--SKIPIF--
<?php
if (!str_contains(basename(PHP_BINARY), 'blitz')) die('skip the server modes of blitz-core');
if (!getenv('PDO_PGSQL_TEST_DSN')) die('skip no server: PDO_PGSQL_TEST_DSN is not set');
?>
--EXTENSIONS--
pdo_pgsql
--FILE--
<?php
$script = sys_get_temp_dir() . '/release_pgsql_' . getmypid() . '.php';
file_put_contents($script, <<<'PHP'
<?php
$handler = function () {
    static $first;
    $db = new PDO(getenv('PDO_PGSQL_TEST_DSN'), null, null, [PDO::ATTR_PERSISTENT => true]);
    $one = fn($sql) => $db->query($sql)->fetchColumn();
    $pid = $one('SELECT pg_backend_pid()');
    $first ??= $pid;
    echo 'same session: ', var_export($pid === $first, true), "\n";
    echo 'in a transaction: ', var_export($db->inTransaction(), true), "\n";
    echo 'application_name: ', $one('SHOW application_name') === 'probe' ? 'probe' : 'as connected', "\n";
    echo 'role: ', $one('SHOW role'), "\n";
    echo 'temporary table: ', var_export($one("SELECT to_regclass('pg_temp.probe') IS NOT NULL"), true), "\n";
    echo 'channels: ', $one('SELECT count(*) FROM pg_listening_channels()'), "\n";
    echo 'advisory locks: ', $one("SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND pid = $pid"), "\n";
    echo 'prepared statements: ', $one("SELECT count(*) FROM pg_prepared_statements WHERE statement NOT LIKE '%pg_prepared%'"), "\n";
    $db->exec("SET application_name = 'probe'");
    $db->exec('SET ROLE ' . $db->quote($one('SELECT current_user')));
    $db->exec('CREATE TEMPORARY TABLE probe (x int)');
    $db->exec('LISTEN probe');
    $db->query('SELECT pg_advisory_lock(726354)');
    // A statement that cannot be taken off the server in a failed
    // transaction is taken off when the connection is released.
    $statement = $db->prepare('SELECT 1');
    $statement->execute();
    $db->beginTransaction();
    try {
        $db->exec('SELECT no_such_column');
    } catch (PDOException) {
        echo "the transaction failed\n";
    }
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
same session: true
in a transaction: false
application_name: as connected
role: none
temporary table: false
channels: 0
advisory locks: 0
prepared statements: 0
the transaction failed
-- next request
same session: true
in a transaction: false
application_name: as connected
role: none
temporary table: false
channels: 0
advisory locks: 0
prepared statements: 0
the transaction failed

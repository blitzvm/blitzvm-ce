--TEST--
What a request leaves on a pg_pconnect() connection under the built-in server and a worker script
--SKIPIF--
<?php
if (!str_contains(basename(PHP_BINARY), 'blitz')) die('skip the server modes of blitz-core');
if (!getenv('PGSQL_TEST_CONNSTR')) die('skip no server: PGSQL_TEST_CONNSTR is not set');
?>
--EXTENSIONS--
pgsql
--INI--
pgsql.auto_reset_persistent=1
--FILE--
<?php
$root = sys_get_temp_dir() . '/release_pg_' . getmypid();
mkdir($root);
file_put_contents("$root/request.php", <<<'PHP'
<?php
$db = pg_pconnect(getenv('PGSQL_TEST_CONNSTR'));
$one = fn($sql) => pg_fetch_result(pg_query($db, $sql), 0, 0);
echo 'session ', pg_get_pid($db), "\n";
echo 'application_name: ', $one('SHOW application_name') === 'probe' ? 'probe' : 'as connected', "\n";
echo 'role: ', $one('SHOW role'), "\n";
echo 'temporary table: ', $one("SELECT to_regclass('pg_temp.probe') IS NOT NULL"), "\n";
echo 'transaction: ', pg_transaction_status($db) === PGSQL_TRANSACTION_IDLE ? 'none' : 'open', "\n";
echo 'last notice: ', var_export(pg_last_notice($db), true), "\n";
pg_query($db, "SET application_name = 'probe'");
pg_query($db, 'SET ROLE ' . pg_escape_literal($db, $one('SELECT current_user')));
pg_query($db, 'CREATE TEMPORARY TABLE probe (x int)');
pg_query($db, "DO \$\$ BEGIN RAISE NOTICE 'probe'; END \$\$");
pg_query($db, 'BEGIN');
PHP);
// The same in a worker, where `RESET ALL` on reuse is all PHP does between
// requests: the script itself has not ended.
file_put_contents("$root/worker.php", <<<'PHP'
<?php
$handler = function () {
    $db = pg_pconnect(getenv('PGSQL_TEST_CONNSTR'));
    $one = fn($sql) => pg_fetch_result(pg_query($db, $sql), 0, 0);
    echo 'application_name: ', $one('SHOW application_name') === 'probe' ? 'probe' : 'as connected', "\n";
    echo 'last notice: ', var_export(pg_last_notice($db), true), "\n";
    pg_query($db, "SET application_name = 'probe'");
    pg_query($db, "DO \$\$ BEGIN RAISE NOTICE 'probe'; END \$\$");
    // The default link would keep this one past the request.
    pg_close($db);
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

$server = serve(['serve', '--port', '0', $root]);
$first = file_get_contents("$server[1]/request.php");
$second = file_get_contents("$server[1]/request.php");
stop($server);
[$a, $first] = explode("\n", $first, 2);
[$b, $second] = explode("\n", $second, 2);
echo 'another session: ', var_export($a !== $b, true), "\n", $second;

$server = serve(['serve', '--port', '0', '--worker', "$root/worker.php"]);
echo "-- worker\n", file_get_contents("$server[1]/");
echo "-- next request\n", file_get_contents("$server[1]/");
stop($server);
unlink("$root/request.php");
unlink("$root/worker.php");
rmdir($root);

// With pgsql.auto_reset_persistent, a session the server has ended is opened
// again when it is next asked for.
$string = getenv('PGSQL_TEST_CONNSTR');
$kept = pg_pconnect($string);
$other = pg_connect($string, PGSQL_CONNECT_FORCE_NEW);
pg_query($other, 'SELECT pg_terminate_backend(' . ($ended = pg_get_pid($kept)) . ', 5000)');
$again = pg_pconnect($string);
echo 'reconnected: ', var_export(pg_get_pid($again) !== $ended, true), "\n";
echo pg_fetch_result(pg_query($again, 'SELECT 1'), 0, 0), "\n";
?>
--EXPECT--
another session: true
application_name: as connected
role: none
temporary table: f
transaction: none
last notice: ''
-- worker
application_name: as connected
last notice: ''
-- next request
application_name: as connected
last notice: ''
reconnected: true
1

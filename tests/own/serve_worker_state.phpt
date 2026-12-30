--TEST--
A worker script starts each request with the settings it had when it was loaded
--SKIPIF--
<?php if (!str_contains(basename(PHP_BINARY), 'blitz')) die('skip the worker mode of blitz-core'); ?>
--FILE--
<?php
$script = sys_get_temp_dir() . '/serve_worker_' . getmypid() . '.php';
file_put_contents($script, <<<'PHP'
<?php
ini_set('precision', '10');
date_default_timezone_set('Europe/Paris');
putenv('PROBE=boot');
chdir(__DIR__);
set_error_handler(fn($n, $m) => print("boot handler: $m\n"));
$count = 0;
$handler = function () use (&$count) {
    echo 'request ', ++$count, "\n";
    echo implode(' ', [sprintf('%o', umask()), setlocale(LC_CTYPE, 0), date_default_timezone_get(), getenv('PROBE'),
        ini_get('precision'), var_export(getcwd() === __DIR__, true), var_export(error_get_last(), true),
        mt_rand() === 1387371576 ? 'seeded' : 'unseeded', json_last_error()]), "\n";
    trigger_error('probe');
    umask(0);
    setlocale(LC_ALL, 'C');
    date_default_timezone_set('Asia/Tokyo');
    putenv('PROBE=dirty');
    chdir('/');
    ini_set('precision', '3');
    strtok('a b', ' ');
    set_error_handler(fn() => print("request handler\n"));
    mt_srand(42);
    json_decode('{');
    echo var_export(strtok(' '), true), "\n";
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

umask(022);
[$server, $url, $log] = serve(['serve', '--port', '0', '--worker', $script]);
echo file_get_contents("$url/");
echo file_get_contents("$url/");
proc_terminate($server);
proc_close($server);
unlink($log);
unlink($script);
?>
--EXPECT--
request 1
22 C.UTF-8 Europe/Paris boot 10 true NULL unseeded 0
boot handler: probe
'b'
request 2
22 C.UTF-8 Europe/Paris boot 10 true NULL unseeded 0
boot handler: probe
'b'

--TEST--
What a request changes does not reach the next one of the same server process
--FILE--
<?php
$root = sys_get_temp_dir() . '/serve_state_' . getmypid();
mkdir($root);
file_put_contents("$root/index.php", <<<'PHP'
<?php
function state() {
    $s = [];
    $s['umask'] = sprintf('%o', umask());
    $s['locale'] = setlocale(LC_ALL, 0);
    $s['ctype'] = setlocale(LC_CTYPE, 0);
    $s['upper'] = bin2hex(strtoupper("\xe9"));
    $s['tz'] = date_default_timezone_get();
    $s['env'] = var_export(getenv('PROBE'), true);
    $s['cwd'] = basename(getcwd());
    $s['precision'] = ini_get('precision');
    $s['include_path'] = ini_get('include_path');
    $s['memory_limit'] = ini_get('memory_limit');
    $s['error_reporting'] = error_reporting();
    $s['last_error'] = var_export(error_get_last(), true);
    $s['json_error'] = json_last_error_msg();
    $s['preg_error'] = preg_last_error_msg();
    $s['mb'] = mb_internal_encoding();
    $s['strtok'] = var_export(@strtok(' '), true);
    $s['handler'] = var_export(set_error_handler(null), true);
    restore_error_handler();
    $s['exhandler'] = var_export(set_exception_handler(null), true);
    $s['constant'] = var_export(defined('PROBE_C'), true);
    $s['func'] = var_export(function_exists('probe_f'), true);
    $s['autoload'] = count(spl_autoload_functions());
    $s['ob'] = ob_get_level();
    $s['code'] = http_response_code();
    $s['rounding'] = number_format(2.5);
    $s['scale'] = function_exists('bcscale') ? bcscale() : '';
    $s['libxml'] = function_exists('libxml_use_internal_errors') ? var_export(libxml_use_internal_errors(), true) : '';
    $s['wrappers'] = var_export(in_array('probe', stream_get_wrappers()), true);
    $s['seed'] = null;
    return $s;
}
if (isset($_GET['dirty'])) {
    umask(0);
    setlocale(LC_ALL, 'C.UTF-8');
    date_default_timezone_set('Asia/Tokyo');
    putenv('PROBE=dirty');
    chdir('/');
    ini_set('precision', '3');
    ini_set('include_path', '/x');
    ini_set('memory_limit', '64M');
    error_reporting(0);
    echo @$undefined;
    json_decode('{');
    @preg_match('(', '');
    mb_internal_encoding('ISO-8859-1');
    strtok('a b c', ' ');
    set_error_handler(function () {});
    set_exception_handler(function () {});
    define('PROBE_C', 1);
    eval('function probe_f() {}');
    spl_autoload_register(function () {});
    mt_srand(42);
    if (function_exists('bcscale')) bcscale(5);
    if (function_exists('libxml_use_internal_errors')) libxml_use_internal_errors(true);
    class W { public $context; }
    stream_wrapper_register('probe', 'W');
    ob_start();
    http_response_code(201);
    echo "dirtied\n";
    exit;
}
$s = state();
$s['seed'] = var_export(mt_rand() === 1387371576, true);
foreach ($s as $k => $v) echo "$k: $v\n";
PHP);
file_put_contents("$root/exit.php", <<<'PHP'
<?php
var_dump(function_exists('opcache_reset') && opcache_reset());
try {
    exit("exited\n");
} catch (Throwable $e) {
    echo "caught\n";
} finally {
    echo "finally\n";
}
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

[$server, $url, $log] = serve(['-n', '-S', '127.0.0.1:0', '-t', $root]);
echo file_get_contents("$url/exit.php");
$first = file_get_contents("$url/index.php");
file_get_contents("$url/index.php?dirty");
$again = file_get_contents("$url/index.php");
var_dump($first === $again);
if ($first !== $again) {
    print_r(array_diff(explode("\n", $again), explode("\n", $first)));
}
proc_terminate($server);
proc_close($server);
unlink($log);
unlink("$root/index.php");
unlink("$root/exit.php");
rmdir($root);
?>
--EXPECT--
bool(true)
exited
bool(true)

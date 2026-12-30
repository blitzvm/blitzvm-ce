--TEST--
-S: what php.ini says reaches the workers without being on their command lines
--SKIPIF--
<?php if (!is_readable('/proc/self/cmdline')) die('skip needs /proc'); ?>
--FILE--
<?php
$ini = __DIR__ . '/server_ini_private.ini';
$router = __DIR__ . '/server_ini_router.php';
file_put_contents($ini, "user_agent=s3cret-from-file\nfrom=file\n");
file_put_contents($router, '<?php echo ini_get("user_agent"), " ", ini_get("from"), " ", ini_get("precision");');

$command = [PHP_BINARY, '-c', $ini, '-d', 'from=line', '-d', 'precision=7', '-S', '127.0.0.1:0', $router];
$server = proc_open($command, [1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes);
while (($line = fgets($pipes[2])) !== false && !preg_match('~\(http://127\.0\.0\.1:(\d+)\)~', $line, $match));

echo file_get_contents("http://127.0.0.1:{$match[1]}/"), "\n";

$pid = proc_get_status($server)['pid'];
$children = '';
foreach (glob("/proc/$pid/task/*/children") as $list) {
    $children .= file_get_contents($list);
}
$workers = preg_split('/ /', $children, -1, PREG_SPLIT_NO_EMPTY);
var_dump(count($workers) > 0);
foreach ([$pid, ...$workers] as $process) {
    var_dump(str_contains(file_get_contents("/proc/$process/cmdline"), 's3cret'));
}
proc_terminate($server);
?>
--CLEAN--
<?php
@unlink(__DIR__ . '/server_ini_private.ini');
@unlink(__DIR__ . '/server_ini_router.php');
?>
--EXPECT--
s3cret-from-file line 7
bool(true)
bool(false)
bool(false)

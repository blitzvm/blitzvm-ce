--TEST--
open_basedir: the built-in server runs no router and no script outside, and serves files as PHP does
--SKIPIF--
<?php if (!function_exists('proc_open')) die('skip proc_open needed'); ?>
--FILE--
<?php
$top = __DIR__ . '/open_basedir_built_in_server.dir';
@mkdir("$top");
@mkdir("$top/web");
@mkdir("$top/out");
file_put_contents("$top/out/router.php", '<?php echo "router ran"; return true;');
file_put_contents("$top/out/out.php", '<?php echo "outside ran";');
file_put_contents("$top/out/plain.txt", 'plain');
file_put_contents("$top/web/index.php", '<?php echo "inside ran";');
@symlink("$top/out/out.php", "$top/web/link.php");
@symlink("$top/out", "$top/web/dir");
@symlink("$top/out/plain.txt", "$top/web/link.txt");
function ask($command, $paths) {
    $probe = stream_socket_server('tcp://127.0.0.1:0');
    $address = stream_socket_get_name($probe, false);
    [, $port] = explode(':', $address);
    fclose($probe);
    $server = proc_open($command($address, $port), [1 => ['file', '/dev/null', 'w'], 2 => ['file', '/dev/null', 'w']], $pipes);
    for ($i = 0; $i < 200 && !($up = @fsockopen($address)); $i++) usleep(20000);
    fclose($up);
    foreach ($paths as $path) {
        $answer = file_get_contents("http://$address$path", false, stream_context_create(['http' => ['ignore_errors' => true]]));
        preg_match('/ran|plain/', $answer) ? $ran = (preg_match('/(inside|outside|router) ran|^plain/', $answer, $m) ? $m[0] : 'refused') : $ran = 'refused';
        echo $path, ': ', str_contains($answer, 'open_basedir restriction') ? 'refused' : $ran, "\n";
    }
    proc_terminate($server);
    proc_close($server);
}
$paths = ['/index.php', '/link.php', '/dir/out.php', '/link.txt', '/dir/plain.txt'];
$options = [PHP_BINARY, '-n', '-d', "open_basedir=$top/web", '-d', 'display_errors=1'];
ask(fn($a) => [...$options, '-S', $a, '-t', "$top/web"], $paths);
echo "with a router outside\n";
ask(fn($a) => [...$options, '-S', $a, '-t', "$top/web", "$top/out/router.php"], ['/index.php', '/link.txt']);
?>
--CLEAN--
<?php
$top = __DIR__ . '/open_basedir_built_in_server.dir';
foreach (['web/link.php', 'web/dir', 'web/link.txt', 'web/index.php', 'out/router.php', 'out/out.php', 'out/plain.txt'] as $file) @unlink("$top/$file");
@rmdir("$top/web");
@rmdir("$top/out");
@rmdir($top);
?>
--EXPECT--
/index.php: inside ran
/link.php: refused
/dir/out.php: refused
/link.txt: plain
/dir/plain.txt: plain
with a router outside
/index.php: refused
/link.txt: refused

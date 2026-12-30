--TEST--
open_basedir: the CGI program has no input file for a script outside
--SKIPIF--
<?php if (!str_contains((string) shell_exec(escapeshellarg(PHP_BINARY) . ' --cgi -h 2>&1'), 'Usage: php-cgi')) die('skip built without CGI'); ?>
--FILE--
<?php
$top = __DIR__ . '/open_basedir_cgi.dir';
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
foreach (['web/index.php', 'web/link.php', 'web/dir/out.php', 'out/out.php'] as $script) {
    $env = ['REDIRECT_STATUS' => '200', 'REQUEST_METHOD' => 'GET', 'SCRIPT_FILENAME' => "$top/$script"];
    $process = proc_open([PHP_BINARY, '--cgi', '-n', '-d', "open_basedir=$top/web"], [1 => ['pipe', 'w']], $pipes, null, $env);
    $answer = stream_get_contents($pipes[1]);
    proc_close($process);
    [$head, $body] = explode("\r\n\r\n", $answer, 2);
    echo $script, ': ', str_contains($head, 'Status: 404') ? '404 ' : '', rtrim($body), "\n";
}
?>
--CLEAN--
<?php
$top = __DIR__ . '/open_basedir_cgi.dir';
foreach (['web/link.php', 'web/dir', 'web/link.txt', 'web/index.php', 'out/router.php', 'out/out.php', 'out/plain.txt'] as $file) @unlink("$top/$file");
@rmdir("$top/web");
@rmdir("$top/out");
@rmdir($top);
?>
--EXPECT--
web/index.php: inside ran
web/link.php: 404 No input file specified.
web/dir/out.php: 404 No input file specified.
out/out.php: 404 No input file specified.

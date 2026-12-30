--TEST--
open_basedir holds for auto_prepend_file and auto_append_file
--SKIPIF--
<?php if (!function_exists('proc_open')) die('skip proc_open needed'); ?>
--FILE--
<?php
$top = __DIR__ . '/open_basedir_prepend.dir';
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
foreach (['auto_prepend_file', 'auto_append_file'] as $setting) {
    $command = [PHP_BINARY, '-n', '-d', "open_basedir=$top/web", '-d', "$setting=$top/out/out.php", '-d', 'display_errors=1', "$top/web/index.php"];
    $process = proc_open($command, [1 => ['pipe', 'w']], $pipes);
    echo str_replace($top, 'DIR', stream_get_contents($pipes[1])), "\n";
    proc_close($process);
}
?>
--CLEAN--
<?php
$top = __DIR__ . '/open_basedir_prepend.dir';
foreach (['web/link.php', 'web/dir', 'web/link.txt', 'web/index.php', 'out/router.php', 'out/out.php', 'out/plain.txt'] as $file) @unlink("$top/$file");
@rmdir("$top/web");
@rmdir("$top/out");
@rmdir($top);
?>
--EXPECTF--

Warning: Unknown: open_basedir restriction in effect. File(DIR/out/out.php) is not within the allowed path(s): (DIR/web) in Unknown on line 0

Warning: Unknown: Failed to open stream: Operation not permitted in Unknown on line 0

Fatal error: Failed opening required 'DIR/out/out.php' (include_path='%s') in Unknown on line 0%A
inside ran
Warning: Unknown: open_basedir restriction in effect. File(DIR/out/out.php) is not within the allowed path(s): (DIR/web) in Unknown on line 0

Warning: Unknown: Failed to open stream: Operation not permitted in Unknown on line 0

Fatal error: Failed opening required 'DIR/out/out.php' (include_path='%s') in Unknown on line 0%A

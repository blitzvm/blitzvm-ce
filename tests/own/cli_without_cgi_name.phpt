--TEST--
A name ending in -cgi runs nothing
--FILE--
<?php
$link = __DIR__ . '/cli_without_cgi_name.php-cgi';
@unlink($link);
symlink(getenv('TEST_PHP_EXECUTABLE'), $link);
foreach (['-n -r "echo 1;"', '-v', '--no-such-option', 'serve'] as $arguments) {
    $process = proc_open(escapeshellarg($link) . " $arguments", [1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes);
    $out = stream_get_contents($pipes[1]);
    $error = stream_get_contents($pipes[2]);
    var_dump($out, $error, proc_close($process));
}
?>
--CLEAN--
<?php @unlink(__DIR__ . '/cli_without_cgi_name.php-cgi'); ?>
--EXPECT--
string(0) ""
string(59) "blitz-core: not run: this build cannot answer CGI requests
"
int(1)
string(0) ""
string(59) "blitz-core: not run: this build cannot answer CGI requests
"
int(1)
string(0) ""
string(59) "blitz-core: not run: this build cannot answer CGI requests
"
int(1)
string(0) ""
string(59) "blitz-core: not run: this build cannot answer CGI requests
"
int(1)

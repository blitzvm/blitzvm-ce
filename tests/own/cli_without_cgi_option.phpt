--TEST--
Without the CGI mode, --cgi runs nothing
--SKIPIF--
<?php if (getenv('TEST_PHP_CGI_EXECUTABLE')) die('skip built with the cgi feature'); ?>
--FILE--
<?php
foreach (['--cgi', '--cgi -n -r "echo 1;"', '--cgi serve'] as $arguments) {
    $command = getenv('TEST_PHP_EXECUTABLE_ESCAPED') . " $arguments";
    $process = proc_open($command, [1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes);
    $out = stream_get_contents($pipes[1]);
    $error = stream_get_contents($pipes[2]);
    var_dump($out, $error, proc_close($process));
}
?>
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

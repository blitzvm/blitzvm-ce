--TEST--
proc_open with pipes, redirect, stream_select, and address functions
--FILE--
<?php
$p = proc_open('cat; echo err >&2; exit 3', [0 => ['pipe', 'r'], 1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes);
fwrite($pipes[0], "hello\n");
fclose($pipes[0]);
echo stream_get_contents($pipes[1]), stream_get_contents($pipes[2]);
var_dump(feof($pipes[1]), proc_close($p));

$p = proc_open(['printf', '%s-%s', 'a b', 'c'], [1 => ['pipe', 'w'], 2 => ['redirect', 1]], $pipes);
echo stream_get_contents($pipes[1]), "\n";
proc_close($p);

$p = proc_open('sleep 0.2; echo late', [1 => ['pipe', 'w']], $pipes);
stream_set_blocking($pipes[1], false);
var_dump(fread($pipes[1], 100), feof($pipes[1]));
$read = [$pipes[1]];
$write = $except = null;
var_dump(stream_select($read, $write, $except, 5), fread($pipes[1], 100));
proc_close($p);
var_dump(bin2hex(inet_pton('::1')), inet_ntop(inet_pton('10.1.2.3')));
?>
--EXPECT--
hello
err
bool(true)
int(3)
a b-c
string(0) ""
bool(false)
int(1)
string(5) "late
"
string(32) "00000000000000000000000000000001"
string(8) "10.1.2.3"

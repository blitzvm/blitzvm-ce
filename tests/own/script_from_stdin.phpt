--TEST--
A child started without a file runs the script on its standard input
--FILE--
<?php
$pipes = [];
$child = proc_open([PHP_BINARY, '--', 'a'], [0 => ['pipe', 'r'], 1 => ['pipe', 'w']], $pipes);
fwrite($pipes[0], '<?php echo __FILE__, " ", $argv[1], "\n";');
fclose($pipes[0]);
echo stream_get_contents($pipes[1]);
var_dump(proc_close($child));
--EXPECT--
Standard input code a
int(0)

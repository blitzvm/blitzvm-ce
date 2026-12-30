--TEST--
getopt() reads the options at the start of the command line
--ARGS--
-a -b val -cfoo x
--FILE--
<?php
$r = getopt('ab:c::v1', ['long', 'need:', 'opt::'], $i); echo json_encode($r), " $i\n";
--EXPECT--
{"a":false,"b":"val","c":"foo"} 5

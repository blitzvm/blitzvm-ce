--TEST--
ftell() of php://output counts what was written to it
--FILE--
<?php
$o = fopen('php://output', 'w');
echo ftell($o), "\n";
fwrite($o, 'abc');
echo "\n", ftell($o), "\n";
fputcsv($o, ['d', 'e'], escape: '');
echo ftell($o), "\n";
ob_start();
fprintf($o, '%05d', 7);
$held = ob_get_clean();
echo $held, ' ', ftell($o), "\n";
var_dump(fseek($o, 0), ftell($o));
?>
--EXPECTF--
0
abc
3
d,e
7
00007 12

Warning: fseek(): Stream does not support seeking in %s on line %d
int(-1)
int(12)
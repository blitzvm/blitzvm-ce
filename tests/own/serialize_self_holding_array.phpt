--TEST--
An array that holds itself is serialized with null or a back reference, as PHP does
--FILE--
<?php
$r = unserialize('a:1:{s:1:"a";R:1;}');
echo serialize($r), "\n";
$r['a']['in'] = 5;
echo serialize($r), "\n";
$a = null;
try { array_walk($a, 'no_such'); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
try { number_format(new stdClass); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
var_dump(file_put_contents('php://output', new stdClass));
?>
--EXPECT--
a:1:{s:1:"a";N;}
a:1:{s:1:"a";a:2:{s:1:"a";R:2;s:2:"in";i:5;}}
array_walk(): Argument #1 ($array) must be of type array, null given
number_format(): Argument #1 ($num) must be of type int|float, stdClass given
bool(false)

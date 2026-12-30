--TEST--
__call keeps the references in the array it is given
--FILE--
<?php
function inc(&$x) { $x++; }
class Proxy {
    public function __call($name, $args) { call_user_func_array('inc', $args); }
    public static function __callStatic($name, $args) { call_user_func_array('inc', $args); }
}
$n = 1;
$args = [&$n];
call_user_func_array([new Proxy, 'a'], $args);
call_user_func_array('Proxy::b', [&$n]);
$m = 1;
@(new Proxy)->c($m);
var_dump($n, $m);
?>
--EXPECT--
int(3)
int(1)

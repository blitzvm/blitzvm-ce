--TEST--
unset() in an included or evaluated piece of code unsets the variable of the function
--FILE--
<?php
$g = 'global';
function f() {
    global $g;
    $x = 1; $y = 2;
    eval('unset($x, $g);');
    var_dump(isset($x), isset($g), isset($GLOBALS['g']), array_keys(get_defined_vars()));
    $x = 3; var_dump($x, $y);
}
f();
?>
--EXPECT--
bool(false)
bool(false)
bool(true)
array(1) {
  [0]=>
  string(1) "y"
}
int(3)
int(2)

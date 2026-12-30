--TEST--
ArrayObject reports a null offset once for ??, empty and isset
--FILE--
<?php
set_error_handler(function ($level, $message) { echo "deprecated\n"; return true; });
foreach ([new ArrayObject(['' => 1]), new ArrayIterator(['' => null])] as $a) {
    echo "??\n";
    var_dump($a[null] ?? 'n');
    echo "empty\n";
    var_dump(empty($a[null]));
    echo "isset\n";
    var_dump(isset($a[null]));
}
?>
--EXPECT--
??
deprecated
int(1)
empty
deprecated
bool(false)
isset
deprecated
bool(true)
??
deprecated
string(1) "n"
empty
deprecated
bool(true)
isset
deprecated
bool(false)

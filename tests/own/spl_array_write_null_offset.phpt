--TEST--
Writing below a null offset of an ArrayObject keeps the change
--FILE--
<?php
$a = new ArrayObject;
@$a[null]['z'] = 1;
var_dump($a->getArrayCopy());
?>
--EXPECT--
array(1) {
  [""]=>
  array(1) {
    ["z"]=>
    int(1)
  }
}

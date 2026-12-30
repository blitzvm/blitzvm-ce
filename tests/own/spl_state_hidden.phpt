--TEST--
The state of the SPL classes is no property; heaps serialize as PHP does
--FILE--
<?php
$a = SplFixedArray::fromArray([1, 2]);
var_export($a); echo "\n";
var_dump((array) $a === [1, 2], get_mangled_object_vars($a), (array) new ArrayObject([1]));

$h = new SplMinHeap;
$h->insert(2);
$h->insert(1);
echo $s = serialize($h), "\n";
echo unserialize($s)->extract(), "\n";
?>
--EXPECT--
\SplFixedArray::__set_state(array(
   0 => 1,
   1 => 2,
))
bool(true)
array(0) {
}
array(1) {
  [0]=>
  int(1)
}
O:10:"SplMinHeap":2:{i:0;a:0:{}i:1;a:2:{s:5:"flags";i:0;s:13:"heap_elements";a:2:{i:0;i:1;i:1;i:2;}}}
1

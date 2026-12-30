--TEST--
ArrayObject and ArrayIterator do not copy their array at each step
--FILE--
<?php
$values = range(1, 100000);
$start = hrtime(true);
$iterator = new ArrayIterator($values);
$sum = 0;
foreach ($iterator as $value) {
    $sum += $value;
}
var_dump($sum, count($iterator));
$object = new ArrayObject($values);
for ($i = 0; $i < 10000; $i++) {
    $object[$i] = count($object);
}
var_dump($object[9999], $values[9999], count($object->getArrayCopy()));
?>
--EXPECT--
int(5000050000)
int(100000)
int(100000)
int(10000)
int(100000)

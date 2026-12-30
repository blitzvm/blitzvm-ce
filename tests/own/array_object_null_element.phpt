--TEST--
ArrayObject::offsetExists() is true for a null element, isset() is not
--FILE--
<?php
foreach ([new ArrayObject(['a' => null]), new ArrayIterator(['a' => null])] as $object) {
    var_dump($object->offsetExists('a'), isset($object['a']), $object['a'] ?? 'b');
}
--EXPECT--
bool(true)
bool(false)
string(1) "b"
bool(true)
bool(false)
string(1) "b"

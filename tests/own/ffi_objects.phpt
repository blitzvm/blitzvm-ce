--TEST--
ffi: cloning freed data, calling, comparing and serializing
--EXTENSIONS--
ffi
--INI--
ffi.enable=1
--FILE--
<?php
$ffi = FFI::cdef();
$freed = $ffi->new("int[2]", false);
FFI::free($freed);
$data = $ffi->new("int[2]");
var_dump(is_callable($data), is_callable($ffi));
foreach ([
    fn() => clone $freed,
    fn() => $ffi == 1,
    fn() => serialize($data),
    fn() => serialize($ffi->type("int")),
    fn() => serialize($ffi),
] as $run) {
    try {
        $run();
    } catch (Throwable $e) {
        echo $e->getMessage(), "\n";
    }
}
$one = $ffi->new("struct { int n; }");
$one->n = $data;
?>
--EXPECTF--
bool(false)
bool(false)
Use after free()
Cannot compare FFI objects
Serialization of 'FFI\CData' is not allowed
Serialization of 'FFI\CType' is not allowed
Serialization of 'FFI' is not allowed

Warning: Object of class FFI\CData could not be converted to int in %s on line %d

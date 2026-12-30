--TEST--
ffi: what PHP does in a handler has no frame in a trace
--EXTENSIONS--
ffi
--INI--
ffi.enable=1
--FILE--
<?php
$data = FFI::cdef()->new("int[2]");
function append($data) { $data[] = 1; }
function past($data) { $data[2] = 1; }
function declare_twice($data) { FFI::cdef("typedef int a; typedef char a;"); }
foreach (["append", "past", "declare_twice"] as $run) {
    try {
        $run($data);
    } catch (Throwable $e) {
        echo $e->getMessage(), ": ", implode(" ", array_column($e->getTrace(), 'function')), "\n";
    }
}
?>
--EXPECT--
Cannot add next element to object of type FFI\CData: append
C array index out of bounds: past
Redeclaration of "a" at line 1: cdef declare_twice

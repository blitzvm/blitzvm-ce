--TEST--
ffi: _Alignas, incomplete types, flexible members, prototypes
--EXTENSIONS--
ffi
--INI--
ffi.enable=1
--FILE--
<?php
$ffi = FFI::cdef("typedef char _Alignas(int) wide;");
var_dump(FFI::sizeof($ffi->new("struct {char a; wide b}")));
foreach ([
    "struct S; static struct S s;",
    "struct S; static struct S *q;",
    "struct x { struct { int a; int b[]; }; int c; };",
    "static void f(int[*][*]);",
] as $code) {
    try {
        FFI::cdef($code);
        echo "ok\n";
    } catch (FFI\ParserException $e) {
        echo $e->getMessage(), "\n";
    }
}
?>
--EXPECT--
int(8)
Incomplete struct "S" at line 1
ok
Flexible array member not at end of struct at line 1
ok

--TEST--
A deprecated built-in says so before it looks at its arguments
--EXTENSIONS--
fileinfo
--FILE--
<?php
foreach ([
    fn() => finfo_close(1),
    fn() => mhash(1, []),
    fn() => utf8_encode(),
    fn() => doubleval(),
    fn() => is_integer(),
] as $run) {
    try {
        $run();
    } catch (TypeError $e) {
        echo get_class($e), "\n";
    }
}
var_dump(call_user_func('doubleval', '2'));
var_dump((new ReflectionFunction('mhash'))->isDeprecated(), (new ReflectionFunction('floatval'))->isDeprecated());
?>
--EXPECTF--
Deprecated: Function finfo_close() is deprecated since 8.5, as finfo objects are freed automatically in %s on line %d
TypeError

Deprecated: Function mhash() is deprecated since 8.1 in %s on line %d
TypeError

Deprecated: Function utf8_encode() is deprecated since 8.2, visit the php.net documentation for various alternatives in %s on line %d
ArgumentCountError

Deprecated: Function doubleval() is deprecated since 8.6, use floatval() instead in %s on line %d
ArgumentCountError

Deprecated: Function is_integer() is deprecated since 8.6, use is_int() instead in %s on line %d
ArgumentCountError

Deprecated: Function doubleval() is deprecated since 8.6, use floatval() instead in %s on line %d
float(2)
bool(true)
bool(false)

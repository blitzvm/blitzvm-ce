--TEST--
Errors found in linking a class are compile errors
--FILE--
<?php
register_shutdown_function(function () {
    var_dump(error_get_last()['type'] === E_COMPILE_ERROR);
});
eval('interface Foo {} class Bar extends Foo {}');
--EXPECTF--
Fatal error: Class Bar cannot extend interface Foo in %s on line %d
%Abool(true)

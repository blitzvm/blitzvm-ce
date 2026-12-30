--TEST--
error_get_last() has the calls that led to a fatal error
--INI--
display_errors=0
fatal_error_backtraces=On
--FILE--
<?php
function fail() { trigger_error('Foo', E_USER_ERROR); }
register_shutdown_function(function () {
    echo implode(' ', array_column(error_get_last()['trace'], 'function')), "\n";
});
fail();
--EXPECT--
trigger_error fail

--TEST--
A call_user_func() PHP compiles into the call leaves no frame in a trace
--FILE--
<?php
namespace N {
    function show() {
        echo count(debug_backtrace()), "\n";
    }
    \call_user_func('N\show');
    call_user_func('N\show');
    \call_user_func_array('N\show', []);
}
--EXPECT--
1
2
1

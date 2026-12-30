--TEST--
An E_COMPILE_ERROR shown as HTML has its stack trace, before error_append_string
--INI--
fatal_error_backtraces=1
html_errors=1
error_append_string=(end)
--FILE--
<?php
function g() { eval('class A { abstract function x(); }'); }
function f() { g(); }
f();
?>
--EXPECTF--
<br />
<b>Fatal error</b>:  Class A declares abstract method x() and must therefore be declared abstract in <b>%sfatal_html_compile_error.php(2) : eval()'d code</b> on line <b>1</b><br />
Stack trace:
#0 %sfatal_html_compile_error.php(3): g()
#1 %sfatal_html_compile_error.php(4): f()
#2 {main}
(end)

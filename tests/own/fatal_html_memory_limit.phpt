--TEST--
A memory limit error shown as HTML has no stack trace
--INI--
fatal_error_backtraces=1
html_errors=1
memory_limit=4M
error_append_string=(end)
--FILE--
<?php
function g() { return str_repeat('x', 8000000); }
function f() { g(); }
register_shutdown_function(function () { echo "\n", error_get_last()['type'], "\n"; });
f();
?>
--EXPECTF--
<br />
<b>Fatal error</b>:  Allowed memory size of 4194304 bytes exhausted (tried to allocate %d bytes) in <b>%sfatal_html_memory_limit.php</b> on line <b>2</b><br />
(end)
1

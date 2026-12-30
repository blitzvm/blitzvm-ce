--TEST--
A function declared twice by an included file has no include in the trace, as PHP finds it compiling
--INI--
fatal_error_backtraces=1
--FILE--
<?php
function twice() {}
function load($file) { include $file; }
file_put_contents($file = __DIR__ . '/fatal_redeclare_in_include.inc', '<?php function twice() {}');
register_shutdown_function(unlink(...), $file);
load($file);
?>
--EXPECTF--
Fatal error: Cannot redeclare function twice() (previously declared in %sfatal_redeclare_in_include.php:2) in %sfatal_redeclare_in_include.inc on line 1
Stack trace:
#0 %sfatal_redeclare_in_include.php(6): load('%s')
#1 {main}

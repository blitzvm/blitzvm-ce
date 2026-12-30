--TEST--
memory_get_usage counts an included file at about the size of its compiled script
--FILE--
<?php
$code = "<?php\n";
for ($i = 0; $i < 3000; $i++) {
    $code .= "function f$i(array \$a, int \$b = 1) { \$r = []; foreach (\$a as \$k => \$v) { if (\$v > \$b) { \$r[\$k] = \$v * 2 + strlen('x'); } } return \$r; }\n";
}
$file = __DIR__ . '/memory_usage_of_code.inc';
file_put_contents($file, $code);
unset($code);
$before = memory_get_usage();
require $file;
var_dump($before < 4_000_000, memory_get_usage() - $before < 24_000_000);
$before = memory_get_usage();
$string = str_repeat('x', 10_000_000);
var_dump(abs(memory_get_usage() - $before - 10_000_000) < 500_000);
?>
--CLEAN--
<?php @unlink(__DIR__ . '/memory_usage_of_code.inc'); ?>
--EXPECT--
bool(true)
bool(true)
bool(true)

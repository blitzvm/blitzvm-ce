--TEST--
__DIR__ includes a neighbouring file
--FILE--
<?php
require __DIR__ . '/greeting.inc';
echo greet('runner'), PHP_EOL;
--EXPECT--
hello, runner

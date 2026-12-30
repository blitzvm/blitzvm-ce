--TEST--
tidy: the nodes of a very deep document end at memory_limit, not the program
--SKIPIF--
<?php if (!extension_loaded('tidy')) die('skip tidy extension not available'); ?>
--INI--
memory_limit=64M
--FILE--
<?php
$tidy = tidy_parse_string(str_repeat('<div>', 100000) . 'x' . str_repeat('</div>', 100000));
$tidy->root();
echo "not reached\n";
?>
--EXPECTF--
Fatal error: Allowed memory size of 67108864 bytes exhausted%s(tried to allocate %d bytes) in %s on line %d

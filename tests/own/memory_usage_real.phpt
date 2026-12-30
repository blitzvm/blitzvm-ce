--TEST--
memory_get_usage(true) and memory_get_peak_usage(true) count whole chunks of 2 MiB
--FILE--
<?php
var_dump(memory_get_usage(true) % (2 * 1024 * 1024), memory_get_peak_usage(true) % (2 * 1024 * 1024));
var_dump(memory_get_usage(true) >= memory_get_usage());
?>
--EXPECT--
int(0)
int(0)
bool(true)

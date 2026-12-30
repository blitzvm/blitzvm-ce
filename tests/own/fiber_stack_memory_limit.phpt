--TEST--
The stacks of started fibers count against memory_limit
--INI--
memory_limit=4M
--FILE--
<?php
$all = [];
for ($i = 0; $i < 1000; $i++) {
    $fiber = new Fiber(function () { Fiber::suspend(); });
    $fiber->start();
    $all[] = $fiber;
}
echo "not reached\n";
?>
--EXPECTF--
Fatal error: Allowed memory size of 4194304 bytes exhausted%s(tried to allocate %d bytes) in %s on line %d

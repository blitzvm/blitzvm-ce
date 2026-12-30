--TEST--
set_time_limit ends a script that runs too long; sleeping does not count
--FILE--
<?php
register_shutdown_function(function () { echo "shutdown ran\n"; });
set_time_limit(1);
usleep(1200000);
echo "slept\n";
try {
    while (true);
} catch (Throwable $e) {
    echo "caught\n";
}
?>
--EXPECTF--
slept

Fatal error: Maximum execution time of 1 second exceeded in %s on line %d
shutdown ran

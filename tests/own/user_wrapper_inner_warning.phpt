--TEST--
A warning raised inside a stream wrapper method is raised there, under its own @
--FILE--
<?php
set_error_handler(function ($n, $m, $f, $l) {
    echo $m, ", line $l, ", (error_reporting() & $n) ? "shown" : "silenced", "\n";
    return true;
});
final class Wrapper {
    public $context;
    public function stream_open(): bool { return true; }
    public function stream_lock(): bool {
        @fopen(__DIR__ . '/no-such-file', 'r');
        fopen(__DIR__ . '/no-such-file', 'r');
        echo "back in the method\n";
        return false;
    }
}
stream_wrapper_register('own', Wrapper::class);
var_dump(flock(fopen('own://x', 'r'), LOCK_EX));
?>
--EXPECTF--
fopen(): Failed to open stream: No such file or directory, line 10, silenced
fopen(): Failed to open stream: No such file or directory, line 11, shown
back in the method
bool(false)
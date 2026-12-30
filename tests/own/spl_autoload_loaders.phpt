--TEST--
Autoloaders: equal callables are one loader, and the list is read while it runs
--FILE--
<?php
class L {
    public static function s($c) {}
    public function i($c) { echo "i:$c\n"; }
}
spl_autoload_register('L::s');
spl_autoload_register([new L, 's']);
var_dump(count(spl_autoload_functions()));
$o = new L;
spl_autoload_register([$o, 'i']);
var_dump(spl_autoload_unregister($o->i(...)));
spl_autoload_register(function ($c) use ($o) { spl_autoload_register([$o, 'i']); });
class_exists('Missing');
try {
    spl_autoload_register('spl_autoload_call');
} catch (ValueError $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
int(1)
bool(true)
i:Missing
spl_autoload_register(): Argument #1 ($callback) must not be the spl_autoload_call() function

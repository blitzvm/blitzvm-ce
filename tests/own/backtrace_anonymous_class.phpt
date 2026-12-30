--TEST--
A trace names an anonymous class in full and prints it up to the NUL byte
--FILE--
<?php
$o = new class {
    function method() { var_dump(debug_backtrace()[0]['class'] === self::class); debug_print_backtrace(); throw new Exception; }
    static function other() { throw new Exception; }
};
try { $o->method(); } catch (Exception $e) {
    var_dump($e->getTrace()[0]['class'] === $o::class);
    echo $e->getTraceAsString(), "\n";
}
try { $o::other(); } catch (Exception $e) {
    var_dump($e->getTrace()[0]['class'] === $o::class);
}
?>
--EXPECTF--
bool(true)
#0 %s(6): class@anonymous->method()
bool(true)
#0 %s(6): class@anonymous->method()
#1 {main}
bool(true)
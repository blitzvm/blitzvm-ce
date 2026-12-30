--TEST--
A handler set while an error handler runs takes what goes wrong inside it
--FILE--
<?php
set_error_handler(function () {
    echo "first\n";
});
set_error_handler(function () {
    echo "second\n";
    var_dump(get_error_handler());
    set_error_handler(function () {
        echo "inner\n";
    });
    echo $missing;
    restore_error_handler();
});
echo $a;
echo $b;
set_error_handler(function () {
    echo "keeps another\n";
    set_error_handler(function () {
        echo "kept\n";
    });
});
echo $c;
echo $d;
restore_error_handler();
echo $e;
?>
--EXPECTF--
second
NULL
inner
second
NULL
inner
keeps another
kept

Warning: Undefined variable $e in %s on line %d

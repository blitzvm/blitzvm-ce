--TEST--
A property of a literal is not passed by reference
--FILE--
<?php
const HELD = [1];
function run($code) {
    try {
        eval('$take = function (&$value) {}; ' . $code);
        echo "ok\n";
    } catch (Error $e) {
        echo $e->getMessage(), "\n";
    }
}
run('$take([0, 1]->p);');
run('$take("abc"->p);');
run('$take([0, 1]->p->q);');
run('$take([new stdClass][0]->p);');
run('$take(HELD->p);');
?>
--EXPECT--
Cannot use temporary expression in write context
Cannot use temporary expression in write context
Cannot use temporary expression in write context
Cannot use temporary expression in write context
Attempt to modify property "p" on array

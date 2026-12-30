--TEST--
+= and ++ on $$name warn of a variable that has no value
--FILE--
<?php
function f() {
    $n = 'a'; $$n += 2;
    $n = 'b'; $$n++;
    $n = 'c'; $$n = 1; $$n .= 'x';
    var_dump($a, $b, $c);
}
f();
?>
--EXPECTF--
Warning: Undefined variable $a in %s on line 3

Warning: Undefined variable $b in %s on line 4
int(2)
int(1)
string(2) "1x"

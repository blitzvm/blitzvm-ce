--TEST--
global and static after the variable was used
--FILE--
<?php
$x = "global x"; $y = "global y";
function f() {
    $x = "local";
    echo $x, "\n";
    global $x;
    echo $x, "\n";
    $x = "changed";
}
f(); echo $x, "\n";
function g() {
    $n = 5;
    echo $n, "\n";
    static $n = 100;
    echo $n, "\n";
    $n++;
}
g(); g();
function h($y) {
    echo $y, "\n";
    global $y;
    echo $y, "\n";
}
h("param");
function i() {
    $r = 1;
    $alias = &$r;
    global $y;
    $r = 2;
    static $alias = 7;
    var_dump($r, $alias, $y);
}
i();
function j() {
    for ($k = 0; $k < 3; $k++) {
        $s = "tmp$k";
        static $s = 0;
        $s++;
        echo $s, " ";
    }
    echo "\n";
}
j(); j();
function l() { $x = 1; $v = compact('x'); global $x; var_dump($v, $x); }
l();
--EXPECTF--
local
global x
changed
5
100
5
101
param
global y
int(2)
int(7)
string(8) "global y"
1 
Deprecated: Increment on non-numeric string is deprecated, use str_increment() instead in %s on line 38
tmp2 
Deprecated: Increment on non-numeric string is deprecated, use str_increment() instead in %s on line 38
tmp3 

Deprecated: Increment on non-numeric string is deprecated, use str_increment() instead in %s on line 38
tmp4 
Deprecated: Increment on non-numeric string is deprecated, use str_increment() instead in %s on line 38
tmp2 
Deprecated: Increment on non-numeric string is deprecated, use str_increment() instead in %s on line 38
tmp3 
array(1) {
  ["x"]=>
  int(1)
}
string(7) "changed"

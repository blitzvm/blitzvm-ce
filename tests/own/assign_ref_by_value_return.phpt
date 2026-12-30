--TEST--
=& of what a function returns by value assigns as = does
--FILE--
<?php
function v() { return 'new'; }
function &r() { static $s = 'byref'; return $s; }
$a = 'old'; $b = &$a; $a = &v(); echo "$a $b\n";
$a = 'old'; $b = &$a; $a = &r(); echo "$a $b\n";
$arr = ['k' => 'old']; $c = &$arr['k']; $arr['k'] = &v(); echo $arr['k'], " $c\n";
$o = new stdClass; $o->p = 'old'; $c = &$o->p; $o->p = &v(); echo $o->p, " $c\n";
class S { static $p = 'old'; static function m() { return 'm'; } function n() { return 'n'; } }
$c = &S::$p; S::$p = &v(); echo S::$p, " $c\n";
$a = 'old'; $b = &$a; $a = &S::m(); echo "$a $b\n";
$a = 'old'; $b = &$a; $a = &(new S)->n(); echo "$a $b\n";
$a = 'old'; $b = &$a; $f = fn() => 'cl'; $a = &$f(); echo "$a $b\n";
function s() { static $x; if (!isset($x)) { echo "init "; $x = &v(); } return $x; }
echo s(), s(), "\n";
?>
--EXPECTF--
Notice: Only variables should be assigned by reference in %s on line 4
new new
byref old

Notice: Only variables should be assigned by reference in %s on line 6
new new

Notice: Only variables should be assigned by reference in %s on line 7
new new

Notice: Only variables should be assigned by reference in %s on line 9
new new

Notice: Only variables should be assigned by reference in %s on line 10
m m

Notice: Only variables should be assigned by reference in %s on line 11
n n

Notice: Only variables should be assigned by reference in %s on line 12
cl cl
init 
Notice: Only variables should be assigned by reference in %s on line 13
newnew
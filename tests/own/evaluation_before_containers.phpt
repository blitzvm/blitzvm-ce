--TEST--
The value and the keys are evaluated before the containers are written
--FILE--
<?php
class O { public $b = null; public $arr = []; public function __construct(public string $n) {} }
class H { public $a; }
function swap(H $h) { $h->a = new O("new"); return "value"; }
$h = new H; $h->a = new O("old"); $old = $h->a;
$h->a->b = swap($h);
var_dump($h->a->n, $h->a->b, $old->b);
$h->a = new O("old"); $old = $h->a;
$h->a->arr[] = swap($h);
var_dump($h->a->arr, $old->arr);
$h->a = new O("old"); $old = $h->a;
$h->a->arr["x"]["y"] = swap($h);
var_dump($h->a->arr, $old->arr);
$h->a = new O("old"); $old = $h->a;
$h->a->arr[swap($h)] = 1;
var_dump($h->a->arr, $old->arr);
$h->a = new O("old"); $old = $h->a;
$h->a->arr[swap($h)][swap($h)] = swap($h);
var_dump($h->a->arr, $old->arr);
$h->a = new O("old"); $old = $h->a;
$h->a->b .= swap($h);
var_dump($h->a->b, $old->b);
$h->a = new O("old"); $old = $h->a;
$h->a->b = &$z; 
function sw2() { global $h; $h->a = new O("newer"); return 5; }
$h->a->b = sw2();
var_dump($h->a->n, $h->a->b);
$x = [];
function rx() { global $x; $x = ["r" => 1]; return "k"; }
$x[rx()] = 2;
var_dump($x);
$y = [1];
function ry() { global $y; $y = null; return 3; }
$y[] = ry();
var_dump($y);
--EXPECT--
string(3) "new"
string(5) "value"
NULL
array(1) {
  [0]=>
  string(5) "value"
}
array(0) {
}
array(1) {
  ["x"]=>
  array(1) {
    ["y"]=>
    string(5) "value"
  }
}
array(0) {
}
array(1) {
  ["value"]=>
  int(1)
}
array(0) {
}
array(1) {
  ["value"]=>
  array(1) {
    ["value"]=>
    string(5) "value"
  }
}
array(0) {
}
string(5) "value"
NULL
string(5) "newer"
int(5)
array(2) {
  ["r"]=>
  int(1)
  ["k"]=>
  int(2)
}
array(1) {
  [0]=>
  int(3)
}

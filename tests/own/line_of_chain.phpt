--TEST--
The line of a call, a property, an element and an operator spread over lines
--FILE--
<?php
set_error_handler(function ($no, $message, $file, $line) { echo "$line $message\n"; return true; });
class A {
    public $q;
    static function s(...$x) { echo (new Exception)->getTrace()[0]['line'], "\n"; return new static; }
    function m(...$x) { echo (new Exception)->getTrace()[0]['line'], "\n"; return $this; }
}
$a = new A;
$a
    ->m(function () {
        return 1;
    })
    ->
    m
    (
        1
    );
A
    ::
    s
    ();
echo $a
    ->q
    ->
    zz;
$x = [];
$x
    [
    'u'
    ]
;
$a
    ->other
    =
    1;
$y = 1
    +
    [1]
;
?>
--EXPECTF--
10
14
20
25 Attempt to read property "zz" on null
29 Undefined array key "u"
33 Creation of dynamic property A::$other is deprecated

Fatal error: Uncaught TypeError: Unsupported operand types: int + array in %s:38
Stack trace:
#0 {main}
  thrown in %s on line 38
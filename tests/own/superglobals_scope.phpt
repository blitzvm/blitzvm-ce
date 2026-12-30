--TEST--
Superglobals in functions, methods and included files
--INI--
variables_order=EGPCS
--FILE--
<?php
namespace A;

class P {
    static function has(string $name): bool { return isset($_SERVER[$name]); }
}
function set(): void { $_GET['a'] = 1; $_ENV['b'] = 2; }
function get(): array { return [$_GET, $_ENV['b']]; }
set();
var_dump(P::has('argv'), get());
$f = fn() => count($_SERVER) > 1;
var_dump($f());
?>
--EXPECT--
bool(true)
array(2) {
  [0]=>
  array(1) {
    ["a"]=>
    int(1)
  }
  [1]=>
  int(2)
}
bool(true)

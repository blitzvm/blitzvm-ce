--TEST--
An interface that narrows a parent's method can be extended and implemented
--FILE--
<?php
interface P { public function d(object $e); }
interface C extends P { public function d(object $e, ?string $n = null): object; }
interface S extends C { public function r(): void; }
class A implements S { function d(object $e, ?string $n = null): object { return $e; } function r(): void {} }
var_dump(class_implements(new A));
echo implode(' ', array_map(fn($m) => $m->class . '::' . $m->name, (new ReflectionClass('S'))->getMethods())), "\n";
eval('interface V extends P, S {}');
--EXPECTF--
array(3) {
  ["S"]=>
  string(1) "S"
  ["P"]=>
  string(1) "P"
  ["C"]=>
  string(1) "C"
}
S::r C::d

Fatal error: Declaration of P::d(object $e) must be compatible with C::d(object $e, ?string $n = null): object in %s on line %d

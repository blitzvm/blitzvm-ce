--TEST--
Reflection of trait aliases
--FILE--
<?php
trait T1 { public function f() {} public function g() {} }
trait T2 { public function f() {} protected function h() {} }
class C { use T1, T2 { T1::f insteadof T2; T2::f as f2; g as protected g2; h as public; T2::h as h2; } public function own() {} }
$r = new ReflectionClass('C');
print_r($r->getTraitAliases());
print_r($r->getTraitNames());
foreach ($r->getMethods() as $m) {
    echo $m->name, " ", $m->class, " ", $m->isPublic() ? "public" : ($m->isProtected() ? "protected" : "private"), " decl=", $m->getDeclaringClass()->name, "\n";
}
$m = new ReflectionMethod('C', 'f2');
echo $m->getName(), " ", $m->class, " ", $m->isPublic() ? "public" : "not", "\n";
$m = new ReflectionMethod('C', 'g2'); var_dump($m->isProtected(), $m->isPrivate());
var_dump($r->hasMethod('f2'), $r->hasMethod('zz'));
echo $r->getMethod('h')->isPublic() ? "pub" : "nonpub", "\n";
var_dump($r->getMethod('f2')->getFileName() === __FILE__);
--EXPECT--
Array
(
    [f2] => T2::f
    [g2] => T1::g
    [h2] => T2::h
)
Array
(
    [0] => T1
    [1] => T2
)
own C public decl=C
f C public decl=C
g2 C protected decl=C
g C public decl=C
f2 C public decl=C
h2 C protected decl=C
h C public decl=C
f2 C public
bool(true)
bool(false)
bool(true)
bool(false)
pub
bool(true)


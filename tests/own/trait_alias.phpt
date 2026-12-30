--TEST--
Aliases of trait methods
--FILE--
<?php
trait T {
    public function a() { return "a"; }
    protected function p() { return "p"; }
    private function q() { return "q"; }
    public static function s() { return static::class; }
    public function who() { return __FUNCTION__ . "|" . __METHOD__ . "|" . __TRAIT__ . "|" . __CLASS__ . "|" . self::class . "|" . static::class; }
}
class C {
    use T { a as b; a as protected c; a as private d; p as public pp; q as public qq; p as protected; s as t; who as w; who as protected w2; }
    function inner() { return $this->c() . $this->d() . $this->w2(); }
}
$o = new C;
echo $o->a(), $o->b(), $o->inner(), "\n";
foreach (['c', 'd', 'p', 'q', 'w2'] as $m) {
    try { echo $o->$m(), "\n"; } catch (Error $e) { echo $e->getMessage(), "\n"; }
}
echo $o->pp(), $o->qq(), "\n";
echo C::t(), " ", C::s(), "\n";
echo $o->who(), "\n", $o->w(), "\n";
echo implode(",", get_class_methods('C')), "\n";
var_dump(method_exists('C', 'b'), method_exists('C', 'c'), method_exists('C', 'nope'));
var_dump(is_callable([$o, 'b']), is_callable([$o, 'c']), is_callable([$o, 'pp']));
echo call_user_func([$o, 'b']), call_user_func('C::t'), "\n";
$f = $o->b(...); echo $f(), "\n";
class D extends C {}
echo (new D)->b(), D::t(), "\n";
echo implode(",", get_class_methods('D')), "\n";
--EXPECT--
aaaawho|T::who|T|C|C|C
Call to protected method C::c() from global scope
Call to private method C::d() from global scope
Call to protected method C::p() from global scope
Call to private method C::q() from global scope
Call to protected method C::w2() from global scope
pq
C C
who|T::who|T|C|C|C
who|T::who|T|C|C|C
inner,b,a,pp,qq,t,s,w,who
bool(true)
bool(true)
bool(false)
bool(true)
bool(false)
bool(true)
aC
a
aD
inner,b,a,pp,qq,t,s,w,who


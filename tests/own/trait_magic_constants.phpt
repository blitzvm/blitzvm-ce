--TEST--
Magic constants in traits
--FILE--
<?php
namespace N;
trait T {
    public static $sp = __CLASS__ . "|" . self::class . "|" . __TRAIT__;
    public $ip = __CLASS__;
    public $ip2 = self::class;
    const K = __CLASS__ . "|" . self::class . "|" . __TRAIT__;
    function m() {
        static $n = 0; $n++;
        return [__CLASS__, self::class, static::class, __TRAIT__, __FUNCTION__, __METHOD__, $n];
    }
    static function sm() { static $c = 0; return ++$c; }
}
class A { use T { m as m2; sm as sm2; } }
class B { use T; }
class A2 extends A {}
echo A::$sp, "\n", B::$sp, "\n", (new A)->ip, " ", (new B)->ip2, " ", A::K, " ", B::K, "\n";
echo json_encode((new A)->m()), json_encode((new A)->m()), json_encode((new A)->m2()), json_encode((new A)->m2()), "\n";
echo json_encode((new B)->m()), json_encode((new A2)->m()), json_encode((new A2)->m2()), "\n";
echo A::sm(), A::sm(), A::sm2(), A::sm2(), B::sm(), B::sm(), A2::sm(), "\n";
A::$sp = "changed"; echo A::$sp, " ", B::$sp, " ", A2::$sp, "\n";
$o = new class { use T { m as anon; } };
echo json_encode(array_slice($o->anon(), 3, 3)), " ", json_encode(array_slice($o->m(), 3, 3)), "\n";
echo (new \ReflectionClass($o))->isAnonymous() ? "anon" : "named", " ", implode(",", get_class_methods($o)), "\n";
--EXPECT--
N\A|N\A|N\T
N\B|N\B|N\T
N\A N\B N\A|N\A|N\T N\B|N\B|N\T
["N\\A","N\\A","N\\A","N\\T","m","N\\T::m",1]["N\\A","N\\A","N\\A","N\\T","m","N\\T::m",2]["N\\A","N\\A","N\\A","N\\T","m","N\\T::m",1]["N\\A","N\\A","N\\A","N\\T","m","N\\T::m",2]
["N\\B","N\\B","N\\B","N\\T","m","N\\T::m",1]["N\\A","N\\A","N\\A2","N\\T","m","N\\T::m",3]["N\\A","N\\A","N\\A2","N\\T","m","N\\T::m",3]
1212123
changed N\B|N\B|N\T changed
["N\\T","m","N\\T::m"] ["N\\T","m","N\\T::m"]
anon anon,m,sm


--TEST--
Constructor visibility
--FILE--
<?php
// zend_std_get_constructor, __clone and __destruct visibility.
function t(callable $f) { try { echo $f(), "\n"; } catch (Error $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
class Priv { public $x; private function __construct($x = 0) { $this->x = $x; } public static function make($x) { return new self($x); } public static function makeS($x) { return new static($x); } public static function named() { return new Priv(9); } }
class PrivC extends Priv { public static function make2() { return new self(1); } public static function up() { return new Priv(2); } }
class PrivPub extends Priv { public function __construct() { $this->x = 'pub'; } }
class PrivOwn extends Priv { private function __construct() { $this->x = 'own'; } }
class Prot { public $x; protected function __construct($x = 0) { $this->x = $x; } public static function make($c) { return new $c(3); } }
class ProtC extends Prot { public static function make2() { return new Prot(4); } public static function up($x) { return new static($x); } }
class ProtD extends Prot { protected function __construct($x = 0) { parent::__construct("D$x"); } }
class Magic { private function __construct() { } public function __call($n, $a) { return 'x'; } public static function __callStatic($n, $a) { return 'y'; } }
t(fn() => (new Priv(1))->x);
t(fn() => Priv::make(2)->x);
t(fn() => Priv::makeS(3)->x);
t(fn() => Priv::named()->x);
t(fn() => (new PrivC)->x);
t(fn() => PrivC::make(5)->x);
t(fn() => PrivC::makeS(5)->x . get_class(PrivC::makeS(5)));
t(fn() => PrivC::make2()->x);
t(fn() => PrivC::up()->x);
t(fn() => (new PrivPub)->x);
t(fn() => PrivOwn::make(1)->x);
t(fn() => PrivOwn::makeS(1)->x);
t(fn() => (new Prot(1))->x);
t(fn() => Prot::make('Prot')->x);
t(fn() => Prot::make('ProtC')->x);
t(fn() => Prot::make('ProtD')->x);
t(fn() => ProtC::make2()->x);
t(fn() => ProtC::up(6)->x);
t(fn() => ProtD::make('Prot')->x);
t(fn() => new Magic);
foreach (['Priv', 'Prot', 'PrivPub'] as $c) { t(fn() => (new $c)->x); t(fn() => (new $c(...[1]))->x); }
echo "-- the arguments are not evaluated\n";
function arg() { echo "arg evaluated\n"; return 1; }
t(fn() => (new Priv(arg()))->x);
echo "-- one site, two scopes\n";
$mk = function () { return (new Priv(7))->x; };
foreach ([Priv::class, Prot::class, Priv::class, null] as $s) { t(Closure::bind($mk, null, $s)); }
$mk = function ($c) { return (new $c(7))->x; };
foreach ([Priv::class, Prot::class, Priv::class, null] as $s) { t(fn() => Closure::bind($mk, null, $s)('Priv')); }
echo "-- exceptions\n";
class PE extends Exception { private function __construct() { parent::__construct('made inside'); } public static function make() { return new self; } }
t(fn() => PE::make()->getMessage());
t(fn() => (new PE)->getMessage());
echo "-- parent::__construct\n";
class PC { private function __construct() { echo "PC ctor\n"; } }
class PCC extends PC { public function __construct() { parent::__construct(); } }
t(fn() => get_class(new PCC));
echo "-- clone\n";
class Cl { public $n = 1; private function __clone() { $this->n++; } public function dup($o) { return clone $o; } }
class ClC extends Cl { public function dup2() { return clone $this; } }
class ClP { public $n = 1; protected function __clone() { $this->n++; } }
class ClPC extends ClP { public function dup($o) { return clone $o; } }
class ClM { private function __clone() { } public function __call($n, $a) { echo "never $n\n"; } }
t(fn() => (clone new Cl)->n);
t(fn() => (new Cl)->dup(new Cl)->n);
t(fn() => (new Cl)->dup(new ClC)->n);
t(fn() => (new ClC)->dup2()->n);
t(fn() => (clone new ClP)->n);
t(fn() => (new ClPC)->dup(new ClP)->n);
t(fn() => get_class(clone new ClM));
t(fn() => (clone(new Cl))->n);
t(fn() => (clone(new Cl, ['n' => 5]))->n);
echo "-- first-class callable and callable forms of the constructor\n";
t(fn() => var_export(is_callable([Priv::make(1), '__construct']), true));
--EXPECTF--
Error: Call to private Priv::__construct() from global scope
2
3
9
Error: Call to private Priv::__construct() from global scope
5
5PrivC
Error: Call to private Priv::__construct() from scope PrivC
Error: Call to private Priv::__construct() from scope PrivC
pub
1
Error: Call to private PrivOwn::__construct() from scope Priv
Error: Call to protected Prot::__construct() from global scope
3
3
D3
4
6
3
Error: Call to private Magic::__construct() from global scope
Error: Call to private Priv::__construct() from global scope
Error: Call to private Priv::__construct() from global scope
Error: Call to protected Prot::__construct() from global scope
Error: Call to protected Prot::__construct() from global scope
pub
pub
-- the arguments are not evaluated
Error: Call to private Priv::__construct() from global scope
-- one site, two scopes
7
Error: Call to private Priv::__construct() from scope Prot
7
Error: Call to private Priv::__construct() from global scope
7
Error: Call to private Priv::__construct() from scope Prot
7
Error: Call to private Priv::__construct() from global scope
-- exceptions
made inside
Error: Call to private PE::__construct() from global scope
-- parent::__construct
Error: Cannot call private PC::__construct()
-- clone
Error: Call to private method Cl::__clone() from global scope
2
2
Error: Call to private method Cl::__clone() from scope ClC
Error: Call to protected method ClP::__clone() from global scope
2
Error: Call to private method ClM::__clone() from global scope
Error: Call to private method Cl::__clone() from global scope
Error: Call to private method Cl::__clone() from global scope
-- first-class callable and callable forms of the constructor
false


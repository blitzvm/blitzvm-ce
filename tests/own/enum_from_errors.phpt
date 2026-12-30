--TEST--
Arguments of from and tryFrom
--FILE--
<?php
enum S: string { case A = "a"; case B = "1"; }
enum I: int { case One = 1; case Z = 0; }
enum P { case X; }
function t($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; } }
t(fn() => S::from("zz"));
t(fn() => S::tryFrom("zz"));
t(fn() => S::from("a"));
t(fn() => S::from(1));
t(fn() => S::from([]));
t(fn() => S::from());
t(fn() => S::from("a", "b"));
t(fn() => I::from(9));
t(fn() => I::from(1));
t(fn() => I::from("1"));
t(fn() => I::from("1e0"));
t(fn() => I::from("abc"));
t(fn() => I::from("1abc"));
t(fn() => I::from(true));
t(fn() => I::from(false));
t(fn() => I::from(NAN));
t(fn() => I::from(1e30));
t(fn() => I::from(1.0));
t(fn() => I::tryFrom(7));
t(fn() => I::tryFrom([]));
t(fn() => I::tryFrom(new stdClass));
t(fn() => I::from(value: 1));
$c = "S";
t(fn() => $c::from("q"));
t(fn() => $c::tryFrom("q"));
t(fn() => call_user_func([S::class, 'from'], "q"));
t(fn() => call_user_func('S::tryFrom', "q"));
t(fn() => call_user_func('I::from', 5));
$f = S::from(...);
t(fn() => $f("q"));
t(fn() => $f("a"));
$f = I::tryFrom(...);
t(fn() => $f(5));
t(fn() => $f(1));
$f = I::cases(...);
t(fn() => count($f()));
var_dump(method_exists(S::class, 'from'), method_exists(P::class, 'from'), method_exists(P::class, 'cases'), method_exists(S::class, 'tryFrom'));
var_dump(is_callable([S::class, 'from']), is_callable('S::tryFrom'), is_callable([P::class, 'from']), is_callable('P::cases'));
t(fn() => P::from(1));
--EXPECT--
ValueError: "zz" is not a valid backing value for enum S
NULL
enum(S::A)
enum(S::B)
TypeError: S::from(): Argument #1 ($value) must be of type string|int, array given
ArgumentCountError: S::from() expects exactly 1 argument, 0 given
ArgumentCountError: S::from() expects exactly 1 argument, 2 given
ValueError: 9 is not a valid backing value for enum I
enum(I::One)
enum(I::One)
enum(I::One)
TypeError: I::from(): Argument #1 ($value) must be of type int, string given
TypeError: I::from(): Argument #1 ($value) must be of type int, string given
enum(I::One)
enum(I::Z)
TypeError: I::from(): Argument #1 ($value) must be of type int, float given
TypeError: I::from(): Argument #1 ($value) must be of type int, float given
enum(I::One)
NULL
TypeError: I::tryFrom(): Argument #1 ($value) must be of type int, array given
TypeError: I::tryFrom(): Argument #1 ($value) must be of type int, stdClass given
enum(I::One)
ValueError: "q" is not a valid backing value for enum S
NULL
ValueError: "q" is not a valid backing value for enum S
NULL
ValueError: 5 is not a valid backing value for enum I
ValueError: "q" is not a valid backing value for enum S
enum(S::A)
NULL
enum(I::One)
int(2)
bool(true)
bool(false)
bool(true)
bool(true)
bool(true)
bool(true)
bool(false)
bool(true)
Error: Call to undefined method P::from()


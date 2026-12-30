--TEST--
pcre and json: callbacks, argument conversion, named arguments, modifiers
--FILE--
<?php
try { preg_replace_callback('/a/', 'nope', 'a'); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
try { preg_replace_callback_array(['/a/' => 'nope'], 'a'); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
try { preg_replace_callback_array([fn() => 1], 'a'); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
var_dump(preg_replace_callback('/a/', fn($m) => [1], 'a'), preg_replace_callback('/a/', fn($m) => null, 'aXa'), preg_replace_callback('/a/', fn($m) => 1.5, 'a'));
var_dump(preg_replace_callback('/a/', function (&$m) { return 'r'; }, 'a'));
try { preg_replace_callback('/./', function ($m) { throw new Exception("in $m[0]"); }, 'ab'); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
var_dump(preg_match(pattern: '/(b)/', subject: 'abc', flags: PREG_OFFSET_CAPTURE));
preg_match('/(b)/', 'abc', offset: 1, matches: $mm); var_dump($mm);
var_dump(preg_replace('/a/', 'b', null), preg_split('//u', 'héllo', -1, PREG_SPLIT_NO_EMPTY));
var_dump(preg_match('/(?<=a)b/', 'ab', $m, 0, 1), preg_match('/^b/', 'ab', $m, 0, -1), preg_match_all('/a/', 'aaa', offset: -2), preg_match_all('//', 'ab', $m), $m);
var_dump(preg_grep('/1/', [1, 21, 'x', null, 1.5, true]));
var_dump(preg_grep('/a/', ['b', ['a']]));
set_error_handler(function ($n, $s) { throw new Exception($s); });
try { preg_match('/(/', 'a'); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
restore_error_handler();
var_dump(preg_match("/a\nb/x", "ab"), preg_match('/ a # c /x', 'a'), preg_match('#a\#b#', 'a#b'), preg_match('[a[b]c]', 'abc'), preg_match('/\\C/', 'a'), preg_match('/a{2}/i', 'AA'), preg_match('/.$/D', "a\n"), preg_match('/.$/', "a\n"), preg_match('/s/iur', "\xc5\xbf"), preg_match('/a/A', 'ba'), preg_match('/\\w/u', 'é'), preg_match('/\\w/', 'é'), preg_match('/a.b/s', "a\nb"), preg_match('/(a+)/U', 'aaa', $u), $u);
class J implements JsonSerializable { function jsonSerialize() { return 1; } }
echo json_encode(new J), "\n";
try { $x = new class implements JsonSerializable { function jsonSerialize(): mixed { throw new RuntimeException('boom'); } }; json_encode([$x]); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
var_dump(json_encode(1.5e300 * 1.1), json_encode(-1.0e-10), json_encode(123456789012345678.0));
ini_set('serialize_precision', '3'); var_dump(json_encode([0.123456, 1e20, 100.0]));
ini_set('serialize_precision', '17'); var_dump(json_encode([0.1, 1e-7]));
var_dump((new ReflectionFunction('json_encode'))->getNumberOfParameters(), function_exists('json_validate'), extension_loaded('json'), extension_loaded('pcre'));
$x = new JsonException("m", 3); var_dump($x instanceof Exception, $x->getCode());
--EXPECTF--
preg_replace_callback(): Argument #2 ($callback) must be a valid callback, function "nope" not found or invalid function name
preg_replace_callback_array(): Argument #1 ($pattern) must contain only valid callbacks
preg_replace_callback_array(): Argument #1 ($pattern) must contain only string patterns as keys

Warning: Array to string conversion in %s on line 5
string(5) "Array"
string(1) "X"
string(3) "1.5"

Warning: {closure:%s:6}(): Argument #1 ($m) must be passed by reference, value given in %s on line 6
string(1) "r"
in a
int(1)
array(2) {
  [0]=>
  string(1) "b"
  [1]=>
  string(1) "b"
}

Deprecated: preg_replace(): Passing null to parameter #3 ($subject) of type array|string is deprecated in %s on line 10
string(0) ""
array(5) {
  [0]=>
  string(1) "h"
  [1]=>
  string(2) "é"
  [2]=>
  string(1) "l"
  [3]=>
  string(1) "l"
  [4]=>
  string(1) "o"
}
int(1)
int(0)
int(2)
int(3)
array(1) {
  [0]=>
  array(3) {
    [0]=>
    string(0) ""
    [1]=>
    string(0) ""
    [2]=>
    string(0) ""
  }
}
array(4) {
  [0]=>
  int(1)
  [1]=>
  int(21)
  [4]=>
  float(1.5)
  [5]=>
  bool(true)
}

Warning: Array to string conversion in %s on line 13
array(1) {
  [1]=>
  array(1) {
    [0]=>
    string(1) "a"
  }
}
preg_match(): Compilation failed: missing closing parenthesis at offset 1
int(1)
int(1)
int(1)
int(1)
int(1)
int(1)
int(0)
int(1)
int(0)
int(0)
int(1)
int(0)
int(1)
int(1)
array(2) {
  [0]=>
  string(1) "a"
  [1]=>
  string(1) "a"
}

Deprecated: Return type of J::jsonSerialize() should either be compatible with JsonSerializable::jsonSerialize(): mixed, or the #[\ReturnTypeWillChange] attribute should be used to temporarily suppress the notice in %s on line 18
1
boom
string(23) "1.6500000000000002e+300"
string(8) "-1.0e-10"
string(22) "1.2345678901234568e+17"
string(19) "[0.123,1.0e+20,100]"
string(43) "[0.10000000000000001,9.9999999999999995e-8]"
int(3)
bool(true)
bool(true)
bool(true)
bool(true)
int(3)

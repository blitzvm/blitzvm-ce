--TEST--
pcre: marks, names, offsets, replacements, errors and limits
--FILE--
<?php
var_dump(preg_match('/a(*MARK:here)b/', 'ab', $m), $m);
var_dump(preg_match_all('/(*MARK:x)a|b(*MARK:y)/', 'abab', $m), $m);
var_dump(preg_match_all('/(?J)(?<n>a)|(?<n>b)/', 'ab', $m, PREG_SET_ORDER | PREG_UNMATCHED_AS_NULL), $m);
var_dump(preg_match('/(a)(b)?(c)?/', 'a', $m, PREG_OFFSET_CAPTURE), $m);
var_dump(preg_split('/(\d*)/u', 'é1ü', -1, PREG_SPLIT_DELIM_CAPTURE | PREG_SPLIT_OFFSET_CAPTURE));
var_dump(preg_replace('/x*/', '-', 'abc'), preg_replace(['/a/', '/b/'], ['b'], 'abab', -1, $n), $n);
var_dump(preg_replace('/(a)/', '\\1 \$1 \10 \\\\1 $', 'a'));
var_dump(preg_filter('/\d/', 'N', ['a1', 'b', 'k' => '2']));
var_dump(preg_replace_callback_array(['/a/' => fn($m) => 'b', '/b/' => fn($m) => 'c'], ['aab'], -1, $n), $n);
$x = 'ref'; $a = [&$x, 'other']; $g = preg_grep('/r/', $a); $x = 'changed'; var_dump($g);
foreach (['', 'a', '/a', '(a', '/a/k', "/a/\0", '/(/', '/\\C/u', '/[/', '{a}x}'] as $p) {
    var_dump(preg_match($p, 'a'), preg_last_error(), preg_last_error_msg());
}
var_dump(preg_match('//u', "\xff"), preg_last_error_msg(), preg_match('/./u', "é", $m, 0, 1), preg_last_error_msg());
ini_set('pcre.jit', '0');
ini_set('pcre.backtrack_limit', '100');
var_dump(preg_match('/(?:a|b)*?c/', str_repeat('ab', 200)), preg_last_error_msg());
ini_set('pcre.backtrack_limit', '1000000');
ini_set('pcre.recursion_limit', '5');
var_dump(preg_split('/(?:a(?R)?b)x/', str_repeat('a', 100) . str_repeat('b', 100)), preg_last_error_msg());
ini_set('pcre.recursion_limit', '100000');
ini_set('pcre.jit', '1');
var_dump(preg_match('/^(\w|\d)*(?:c|d)$/', str_repeat('a', 100000)), preg_last_error_msg());
try { preg_match('/a/', 'a', $m, 5); } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { preg_replace('/a/', [], 'a'); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
try { preg_replace(new stdClass, '', ''); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
var_dump(preg_quote("a.b\0c#/", '/'), PCRE_VERSION_MAJOR, PCRE_JIT_SUPPORT);
--EXPECTF--
int(1)
array(2) {
  [0]=>
  string(2) "ab"
  ["MARK"]=>
  string(4) "here"
}
int(4)
array(2) {
  [0]=>
  array(4) {
    [0]=>
    string(1) "a"
    [1]=>
    string(1) "b"
    [2]=>
    string(1) "a"
    [3]=>
    string(1) "b"
  }
  ["MARK"]=>
  array(4) {
    [0]=>
    string(1) "x"
    [1]=>
    string(1) "y"
    [2]=>
    string(1) "x"
    [3]=>
    string(1) "y"
  }
}
int(2)
array(2) {
  [0]=>
  array(4) {
    [0]=>
    string(1) "a"
    ["n"]=>
    string(1) "a"
    [1]=>
    string(1) "a"
    [2]=>
    NULL
  }
  [1]=>
  array(4) {
    [0]=>
    string(1) "b"
    ["n"]=>
    string(1) "b"
    [1]=>
    NULL
    [2]=>
    string(1) "b"
  }
}
int(1)
array(2) {
  [0]=>
  array(2) {
    [0]=>
    string(1) "a"
    [1]=>
    int(0)
  }
  [1]=>
  array(2) {
    [0]=>
    string(1) "a"
    [1]=>
    int(0)
  }
}
array(9) {
  [0]=>
  array(2) {
    [0]=>
    string(0) ""
    [1]=>
    int(0)
  }
  [1]=>
  array(2) {
    [0]=>
    string(0) ""
    [1]=>
    int(0)
  }
  [2]=>
  array(2) {
    [0]=>
    string(2) "é"
    [1]=>
    int(0)
  }
  [3]=>
  array(2) {
    [0]=>
    string(1) "1"
    [1]=>
    int(2)
  }
  [4]=>
  array(2) {
    [0]=>
    string(0) ""
    [1]=>
    int(3)
  }
  [5]=>
  array(2) {
    [0]=>
    string(0) ""
    [1]=>
    int(3)
  }
  [6]=>
  array(2) {
    [0]=>
    string(2) "ü"
    [1]=>
    int(3)
  }
  [7]=>
  array(2) {
    [0]=>
    string(0) ""
    [1]=>
    int(5)
  }
  [8]=>
  array(2) {
    [0]=>
    string(0) ""
    [1]=>
    int(5)
  }
}
string(7) "-a-b-c-"
string(0) ""
int(6)
string(10) "a $1  \1 $"
array(2) {
  [0]=>
  string(2) "aN"
  ["k"]=>
  string(1) "N"
}
array(1) {
  [0]=>
  string(3) "ccc"
}
int(5)
array(2) {
  [0]=>
  &string(7) "changed"
  [1]=>
  string(5) "other"
}

Warning: preg_match(): Empty regular expression in %s on line 13
bool(false)
int(1)
string(14) "Internal error"

Warning: preg_match(): Delimiter must not be alphanumeric, backslash, or NUL byte in %s on line 13
bool(false)
int(1)
string(14) "Internal error"

Warning: preg_match(): No ending delimiter '/' found in %s on line 13
bool(false)
int(1)
string(14) "Internal error"

Warning: preg_match(): No ending matching delimiter ')' found in %s on line 13
bool(false)
int(1)
string(14) "Internal error"

Warning: preg_match(): Unknown modifier 'k' in %s on line 13
bool(false)
int(1)
string(14) "Internal error"

Warning: preg_match(): NUL byte is not a valid modifier in %s on line 13
bool(false)
int(1)
string(14) "Internal error"

Warning: preg_match(): Compilation failed: missing closing parenthesis at offset 1 in %s on line 13
bool(false)
int(1)
string(14) "Internal error"

Warning: preg_match(): Compilation failed: using \C is incompatible with the 'u' modifier at offset 2 in %s on line 13
bool(false)
int(1)
string(14) "Internal error"

Warning: preg_match(): Compilation failed: missing terminating ] for character class at offset 1 in %s on line 13
bool(false)
int(1)
string(14) "Internal error"

Warning: preg_match(): Unknown modifier '}' in %s on line 13
bool(false)
int(1)
string(14) "Internal error"
bool(false)
string(56) "Malformed UTF-8 characters, possibly incorrectly encoded"
bool(false)
string(74) "The offset did not correspond to the beginning of a valid UTF-8 code point"
int(0)
string(8) "No error"
array(1) {
  [0]=>
  string(200) "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaabbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
}
string(8) "No error"
bool(false)
string(25) "JIT stack limit exhausted"
preg_match(): Argument #4 ($flags) must be a PREG_* constant
preg_replace(): Argument #1 ($pattern) must be of type array when argument #2 ($replacement) is an array, string given
preg_replace(): Argument #1 ($pattern) must be of type array|string, stdClass given
string(13) "a\.b\000c\#\/"
int(10)
bool(true)

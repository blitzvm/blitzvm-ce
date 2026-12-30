--TEST--
pcre: match, replace, split, grep, quote, errors
--FILE--
<?php
var_dump(preg_match('/(?<y>\d{4})-(\d\d)(x)?/', 'on 2024-03-05', $m, PREG_OFFSET_CAPTURE), $m);
preg_match('/(a)(b)?(c)?/', 'a', $m, PREG_UNMATCHED_AS_NULL); var_dump($m);
preg_match_all('/(?P<k>\w)=(\w)?/', 'a=1 b= c=3', $m); print_r($m);
preg_match_all('/\w(\d)/', 'a1 b2', $m, PREG_SET_ORDER, 1); print_r($m);
print_r(preg_split('//u', 'héllo', -1, PREG_SPLIT_NO_EMPTY));
print_r(preg_split('/(\d)/', 'a1b2c', -1, PREG_SPLIT_DELIM_CAPTURE|PREG_SPLIT_OFFSET_CAPTURE));
print_r(preg_split('/,/', 'a,b,c', 2));
print_r(preg_split('/\d*/', 'a1b22c'));
var_dump(preg_replace('/x*/', '-', 'abxxc'), preg_replace('/(\w+) (\w+)/', '$2 \\1 10 \\$ \\\\', 'hello world'));
var_dump(preg_replace(['/a/', '/b/'], ['b'], 'aabb', -1, $count), $count);
var_dump(preg_replace_callback('~\d+~', fn($m) => $m[0] * 2, ['k' => 'a1b2', 'none'], 1, $count), $count);
var_dump(preg_replace_callback_array(['/a/' => fn() => 'b', '/b/' => fn() => 'c'], 'aabb', -1, $count), $count);
var_dump(preg_filter('/\d/', 'n', ['a', '1', 'b2']));
print_r(preg_grep('/^\d+$/', ['1', 'a', '22'], PREG_GREP_INVERT));
var_dump(preg_quote('a.b\\c+d*e?[f]^$(){}=!<>|:-#/', '/'), preg_quote("\0"));
var_dump(preg_match('/a/i', 'A'), preg_match('/a b # c/x', 'ab'), preg_match('/b/A', 'ab'), preg_match('/a$/D', "a\n"), preg_match('/a$/', "a\n"), preg_match('{a{2}}', 'aa'), preg_match("/\xff/", "\xff"), preg_match('/\w/u', 'é'), preg_match('/\w/', 'é'), preg_match('/a.*?b/U', 'axxbxxb', $m), $m[0]);
foreach (['', 'abc', '/abc', '(abc', '/a/k', '/(/', '/a/u'] as $p) {
    var_dump(@preg_match($p, "\xff")); echo preg_last_error(), ' ', preg_last_error_msg(), ' ', error_get_last()['message'] ?? '', "\n";
    error_clear_last();
}
ini_set('pcre.jit', '0'); ini_set('pcre.backtrack_limit', '10');
var_dump(preg_match('/(?:\D+|<\d+>)*[!?]/', 'foobar foobar foobar'), preg_last_error_msg());
--EXPECT--
int(1)
array(4) {
  [0]=>
  array(2) {
    [0]=>
    string(7) "2024-03"
    [1]=>
    int(3)
  }
  ["y"]=>
  array(2) {
    [0]=>
    string(4) "2024"
    [1]=>
    int(3)
  }
  [1]=>
  array(2) {
    [0]=>
    string(4) "2024"
    [1]=>
    int(3)
  }
  [2]=>
  array(2) {
    [0]=>
    string(2) "03"
    [1]=>
    int(8)
  }
}
array(4) {
  [0]=>
  string(1) "a"
  [1]=>
  string(1) "a"
  [2]=>
  NULL
  [3]=>
  NULL
}
Array
(
    [0] => Array
        (
            [0] => a=1
            [1] => b=
            [2] => c=3
        )

    [k] => Array
        (
            [0] => a
            [1] => b
            [2] => c
        )

    [1] => Array
        (
            [0] => a
            [1] => b
            [2] => c
        )

    [2] => Array
        (
            [0] => 1
            [1] => 
            [2] => 3
        )

)
Array
(
    [0] => Array
        (
            [0] => b2
            [1] => 2
        )

)
Array
(
    [0] => h
    [1] => é
    [2] => l
    [3] => l
    [4] => o
)
Array
(
    [0] => Array
        (
            [0] => a
            [1] => 0
        )

    [1] => Array
        (
            [0] => 1
            [1] => 1
        )

    [2] => Array
        (
            [0] => b
            [1] => 2
        )

    [3] => Array
        (
            [0] => 2
            [1] => 3
        )

    [4] => Array
        (
            [0] => c
            [1] => 4
        )

)
Array
(
    [0] => a
    [1] => b,c
)
Array
(
    [0] => 
    [1] => a
    [2] => 
    [3] => b
    [4] => 
    [5] => c
    [6] => 
)
string(8) "-a-b--c-"
string(18) "world hello 10 $ \"
string(0) ""
int(6)
array(2) {
  ["k"]=>
  string(4) "a2b2"
  [0]=>
  string(4) "none"
}
int(1)
string(4) "cccc"
int(6)
array(2) {
  [1]=>
  string(1) "n"
  [2]=>
  string(2) "bn"
}
Array
(
    [1] => a
)
string(50) "a\.b\\c\+d\*e\?\[f\]\^\$\(\)\{\}\=\!\<\>\|\:\-\#\/"
string(4) "\000"
int(1)
int(1)
int(0)
int(0)
int(1)
int(1)
int(1)
int(1)
int(0)
int(1)
string(7) "axxbxxb"
bool(false)
1 Internal error preg_match(): Empty regular expression
bool(false)
1 Internal error preg_match(): Delimiter must not be alphanumeric, backslash, or NUL byte
bool(false)
1 Internal error preg_match(): No ending delimiter '/' found
bool(false)
1 Internal error preg_match(): No ending matching delimiter ')' found
bool(false)
1 Internal error preg_match(): Unknown modifier 'k'
bool(false)
1 Internal error preg_match(): Compilation failed: missing closing parenthesis at offset 1
bool(false)
4 Malformed UTF-8 characters, possibly incorrectly encoded 
bool(false)
string(25) "Backtrack limit exhausted"

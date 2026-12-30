--TEST--
Codings, URLs and query strings
--FILE--
<?php
set_error_handler(function ($level, $message) { echo $message, "\n"; });
$s = "Hello world & caf\u{e9} = 100%?\n";
var_dump(bin2hex($s), hex2bin('4142'), hex2bin('a'), hex2bin('zz'));
var_dump(base64_encode($s), base64_decode('aGk=!', false), base64_decode('aGk=!', true));
var_dump(urlencode($s), rawurlencode($s), urldecode('a+%41%zz'), rawurldecode('a+%41'));
var_dump(quoted_printable_encode($s), quoted_printable_decode("a=\r\nb=3D"), convert_uuencode('Cat'), convert_uudecode("#0V%T\n`\n"), convert_uudecode(''));
var_dump(utf8_encode("\xe9"), utf8_decode("caf\u{e9} \u{20ac}") === "caf\xe9 ?");
var_dump(parse_url('https://user:pw@[::1]:8080/a/b?q=1#top'), parse_url('//host/p'), parse_url('http:///x'), parse_url('a.com:80', PHP_URL_PORT));
try { parse_url('a', 99); } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
parse_str('a[]=1&a[k][x]=2&b+c=3&d.e=4&f[=5&[g]=6&__Host-x=1&..Host-y=2', $r);
var_dump($r);
class P { public $a = 1; private $b = 2; public $n = null; public $f = 1.5; }
enum E: string { case X = 'x y'; }
var_dump(http_build_query(['q' => ['a b', true, false], 5 => E::X, 'o' => new P]), http_build_query([1, 2], 'n_', ';', PHP_QUERY_RFC3986));
var_dump(http_build_query(new P));
--EXPECT--
hex2bin(): Hexadecimal input string must have an even length
hex2bin(): Input string must be hexadecimal string
string(56) "48656c6c6f20776f726c64202620636166c3a9203d20313030253f0a"
string(2) "AB"
bool(false)
bool(false)
string(40) "SGVsbG8gd29ybGQgJiBjYWbDqSA9IDEwMCU/Cg=="
string(2) "hi"
bool(false)
string(42) "Hello+world+%26+caf%C3%A9+%3D+100%25%3F%0A"
string(52) "Hello%20world%20%26%20caf%C3%A9%20%3D%20100%25%3F%0A"
string(6) "a A%zz"
string(3) "a+A"
convert_uudecode(): Argument #1 ($string) is not a valid uuencoded string
string(36) "Hello world & caf=C3=A9 =3D 100%?=0A"
string(3) "ab="
string(8) "#0V%T
`
"
string(3) "Cat"
bool(false)
Function utf8_encode() is deprecated since 8.2, visit the php.net documentation for various alternatives
Function utf8_decode() is deprecated since 8.2, visit the php.net documentation for various alternatives
string(2) "é"
bool(true)
array(8) {
  ["scheme"]=>
  string(5) "https"
  ["host"]=>
  string(5) "[::1]"
  ["port"]=>
  int(8080)
  ["user"]=>
  string(4) "user"
  ["pass"]=>
  string(2) "pw"
  ["path"]=>
  string(4) "/a/b"
  ["query"]=>
  string(3) "q=1"
  ["fragment"]=>
  string(3) "top"
}
array(2) {
  ["host"]=>
  string(4) "host"
  ["path"]=>
  string(2) "/p"
}
bool(false)
int(80)
parse_url(): Argument #2 ($component) must be a valid URL component identifier, 99 given
array(5) {
  ["a"]=>
  array(2) {
    [0]=>
    string(1) "1"
    ["k"]=>
    array(1) {
      ["x"]=>
      string(1) "2"
    }
  }
  ["b_c"]=>
  string(1) "3"
  ["d_e"]=>
  string(1) "4"
  ["f_"]=>
  string(1) "5"
  ["__Host-x"]=>
  string(1) "1"
}
http_build_query(): object values within argument #1 $data to http_build_query() being interpreted as arrays is deprecated, instead the $data argument should be preprocessed with get_object_vars()
string(64) "q%5B0%5D=a+b&q%5B1%5D=1&q%5B2%5D=0&5=x+y&o%5Ba%5D=1&o%5Bf%5D=1.5"
string(11) "n_0=1;n_1=2"
http_build_query(): Passing an object for argument #1 $data to http_build_query() is deprecated, call get_object_vars() first instead
string(9) "a=1&f=1.5"

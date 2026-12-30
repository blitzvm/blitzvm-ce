--TEST--
str_getcsv, similarity, version_compare, pack and sscanf
--FILE--
<?php
var_dump(str_getcsv('a,"b ""c""",, d ', ',', '"', ''));
var_dump(similar_text("World", "Hello", $percent), $percent);
var_dump(levenshtein("kitten", "sitting"), soundex("Tymczak"), @metaphone("Thompson"));
var_dump(version_compare("5.2.0-dev", "5.2.0"), version_compare("1.0a", "1.0b", "<"));
echo bin2hex(pack('nNvVcZ3H3', 1, 2, 3, 4, -1, 'abc', 'fff')), "\n";
var_dump(unpack('n2n/Z*text', pack('n2a*', 1, 2, "hi\0x")));
var_dump(sscanf("age: 25 name: bob 0x1f -3.5e2", "age: %d name: %s %i %f"));
var_dump(sscanf("12 apples", "%d %s", $n, $what), $n, $what);
--EXPECT--
array(4) {
  [0]=>
  string(1) "a"
  [1]=>
  string(5) "b "c""
  [2]=>
  string(0) ""
  [3]=>
  string(3) " d "
}
int(1)
float(20)
int(3)
string(4) "T522"
string(5) "0MPSN"
int(-1)
bool(true)
000100000002030004000000ff616200fff0
array(3) {
  ["n1"]=>
  int(1)
  ["n2"]=>
  int(2)
  ["text"]=>
  string(2) "hi"
}
array(4) {
  [0]=>
  int(25)
  [1]=>
  string(3) "bob"
  [2]=>
  int(31)
  [3]=>
  float(-350)
}
int(2)
int(12)
string(6) "apples"
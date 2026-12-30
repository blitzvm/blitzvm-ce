--TEST--
filter_var: validating, sanitizing, options and failures
--FILE--
<?php
var_dump(filter_var(" 42 ", FILTER_VALIDATE_INT), filter_var("042", FILTER_VALIDATE_INT), filter_var("maybe", FILTER_VALIDATE_BOOLEAN, FILTER_NULL_ON_FAILURE));
var_dump(filter_var("http://a.example.com/x?y=1", FILTER_VALIDATE_URL), filter_var("a b@x.com", FILTER_VALIDATE_EMAIL), filter_var("10.0.0.1", FILTER_VALIDATE_IP, FILTER_FLAG_NO_PRIV_RANGE));
var_dump(filter_var("5", FILTER_VALIDATE_INT, ["options" => ["min_range" => 6, "default" => "low"]]));
var_dump(filter_var("a<b>", FILTER_SANITIZE_FULL_SPECIAL_CHARS), filter_var_array(["a" => "1", "b" => "x"], ["a" => FILTER_VALIDATE_INT, "c" => FILTER_DEFAULT]));
?>
--EXPECT--
int(42)
bool(false)
NULL
string(26) "http://a.example.com/x?y=1"
bool(false)
bool(false)
string(3) "low"
string(10) "a&lt;b&gt;"
array(2) {
  ["a"]=>
  int(1)
  ["c"]=>
  NULL
}

--TEST--
STDIN and ARGS reach the script
--ARGS--
one 'two words'
--STDIN--
first line
second line
--FILE--
<?php
echo stream_get_contents(STDIN);
var_dump(array_slice($argv, 1));
--EXPECT--
first line
second line
array(2) {
  [0]=>
  string(3) "one"
  [1]=>
  string(9) "two words"
}

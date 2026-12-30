--TEST--
json: encode flags, decode, errors
--FILE--
<?php
enum E: string { case A = "a"; }
class P { public $a = 1; protected $b = 2; private $c = 3; public ?int $d; public $e = null; }
class S implements JsonSerializable { function __construct(private $v) {} function jsonSerialize(): mixed { return $this->v; } }
echo json_encode([1, 2.5, 10.0, 1e100, "a/b\n", "é€𝄞", null, true, [], new stdClass, new P, E::A, new S([1])]), "\n";
echo json_encode(["é <>'&\"", "1.5e3", " 12"], JSON_UNESCAPED_UNICODE|JSON_HEX_TAG|JSON_HEX_APOS|JSON_HEX_QUOT|JSON_HEX_AMP|JSON_NUMERIC_CHECK), "\n";
echo json_encode(['x' => [1, [2]], 'y' => new stdClass, 'z' => []], JSON_PRETTY_PRINT), "\n";
var_dump(json_encode("\xff"), json_last_error_msg(), json_encode("a\xffb", JSON_INVALID_UTF8_SUBSTITUTE), json_encode([1.0, NAN, "\x80"], JSON_PARTIAL_OUTPUT_ON_ERROR | JSON_PRESERVE_ZERO_FRACTION), json_last_error());
var_dump(json_decode('{"a":{"b":[1,2.0,"\\u00e9\\ud834\\udd1e",null]},"0":false,"a":3}'), json_decode('{"0":1,"k":{}}', true));
var_dump(json_decode("9223372036854775808"), json_decode("-9223372036854775808"), json_decode("12345678901234567890", false, 512, JSON_BIGINT_AS_STRING));
foreach (['', '[1', '[1}', '{"a" 1}', '"\x01"', '"abc', '01', '"\\ud800"', '{"\\u0000a":1}', "[\n \n  x]", '[[1]]'] as $s) {
    var_dump(json_decode($s, false, 2)); echo json_last_error(), " ", json_last_error_msg(), "\n";
}
var_dump(json_validate('{"a":[]}'), json_validate('{'));
try { json_decode('{', false, 512, JSON_THROW_ON_ERROR); } catch (JsonException $e) { echo $e->getCode(), " ", $e->getMessage(), "\n"; }
try { json_decode('1', false, 0); } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
$a = []; $a[] = &$a; var_dump(json_encode($a), json_last_error_msg());
--EXPECT--
[1,2.5,10,1.0e+100,"a\/b\n","\u00e9\u20ac\ud834\udd1e",null,true,[],{},{"a":1,"e":null},"a",[1]]
["é \u003C\u003E\u0027\u0026\u0022",1500,12]
{
    "x": [
        1,
        [
            2
        ]
    ],
    "y": {},
    "z": []
}
bool(false)
string(56) "Malformed UTF-8 characters, possibly incorrectly encoded"
string(10) ""a\ufffdb""
string(12) "[1.0,0,null]"
int(5)
object(stdClass)#2 (2) {
  ["a"]=>
  int(3)
  ["0"]=>
  bool(false)
}
array(2) {
  [0]=>
  int(1)
  ["k"]=>
  array(0) {
  }
}
float(9.223372036854776E+18)
int(-9223372036854775808)
string(20) "12345678901234567890"
NULL
4 Syntax error
NULL
4 Syntax error near location 1:3
NULL
2 State mismatch (invalid or malformed JSON) near location 1:3
NULL
4 Syntax error near location 1:6
NULL
4 Syntax error near location 1:1
NULL
4 Syntax error near location 1:1
NULL
4 Syntax error near location 1:2
NULL
10 Single unpaired UTF-16 surrogate in unicode escape near location 1:1
NULL
9 The decoded property name is invalid near location 1:12
NULL
4 Syntax error near location 3:3
NULL
1 Maximum stack depth exceeded near location 1:2
bool(true)
bool(false)
4 Syntax error near location 1:2
json_decode(): Argument #3 ($depth) must be greater than 0
bool(false)
string(18) "Recursion detected"

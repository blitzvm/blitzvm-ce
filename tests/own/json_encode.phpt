--TEST--
json: encoding values, flags, errors and recursion
--FILE--
<?php
function e($v,$f=0,$d=512){ $r=json_encode($v,$f,$d); echo var_export($r,true),' ',json_last_error(),' ',json_last_error_msg(),"\n"; }
e(1.0); e(-0.0); e(-0.0,JSON_PRESERVE_ZERO_FRACTION); e(1e22); e(1e22,JSON_PRESERVE_ZERO_FRACTION); e(0.1+0.2); e([1.5e-7, 100.0],JSON_PRESERVE_ZERO_FRACTION); e(INF); e([NAN, 1], JSON_PARTIAL_OUTPUT_ON_ERROR); e([NAN,1]);
foreach (['12', ' 12', '12 ', '1e3', '0x1A', '.5', '5.', '-0', '+1', '1.0', '9223372036854775808', 'abc', '', "1\n", '1e500', ' '] as $s) e($s, JSON_NUMERIC_CHECK|JSON_PRESERVE_ZERO_FRACTION);
e(['12'=>'3'], JSON_NUMERIC_CHECK|JSON_FORCE_OBJECT);
e([[], (object)[], [[]]], JSON_PRETTY_PRINT); e([[], new stdClass], JSON_FORCE_OBJECT|JSON_PRETTY_PRINT);
class P { public $a=1; protected $b=2; private $c=3; public int $u; public ?int $n=null; }
e(new P); $p=new P; $p->dyn=1; $p->{'0'}='z'; e($p);
class H { public string $x { get => "X"; } public $v { set {} } public $w = 1 { get => $this->w + 1; } private $hid = 1; }
e(new H); $h=new H; $h->dy=2; e($h);
e(function(){}); e((function(){yield 1;})()); e(new ArrayObject([1,2])); e(new ArrayObject(['a'=>1], ArrayObject::STD_PROP_LIST)); e(new RecursiveArrayIterator(['k'=>[1]])); e(new ArrayIterator([1])); e(new SplObjectStorage); e(new SplStack); e(new WeakMap); e(new SplFixedArray(2)); e(SplFixedArray::fromArray([1,2])); $x=new ArrayObject([]); $x->pub=5; e($x);
enum B: string { case X='x'; } enum U { case A; } e(B::X); e([B::X, U::A]); e([U::A, 2], JSON_PARTIAL_OUTPUT_ON_ERROR); e([B::X->name => B::X]);
class J implements JsonSerializable { function __construct(public $r=null){} function jsonSerialize(): mixed { return $this->r; } }
e(new J([1])); e(new J(new J(2))); e([new J("\xff")]); e([new J("\xff")], JSON_PARTIAL_OUTPUT_ON_ERROR);
$a=[1]; $a[]=&$a; e($a); e($a, JSON_PARTIAL_OUTPUT_ON_ERROR);
$o=new stdClass; $o->self=$o; e($o); e($o, JSON_PARTIAL_OUTPUT_ON_ERROR);
class S implements JsonSerializable { public $p; function jsonSerialize(): mixed { return [$this]; } } e(new S); e(new S, JSON_PARTIAL_OUTPUT_ON_ERROR);
class N implements JsonSerializable { public $p=1; function jsonSerialize(): mixed { echo json_encode($this), "|", json_last_error_msg(), "\n"; return $this; } } e(new N);
e(STDIN); e([STDIN, 1], JSON_PARTIAL_OUTPUT_ON_ERROR);
e([[1]],0,1); e([[1]],0,2); e([1],0,0); e(1,0,0); e([1],0,-1); e([[1]], JSON_PARTIAL_OUTPUT_ON_ERROR, 1);
e(["\xff"=>1, 'a'=>"\xfe"], JSON_PARTIAL_OUTPUT_ON_ERROR); e("\xff", JSON_THROW_ON_ERROR|JSON_PARTIAL_OUTPUT_ON_ERROR);
e("\x00\x1f\x7f</>'&\"\u{2028}\u{1F600}é"); e("\u{2028}\u{1F600}é/", JSON_UNESCAPED_UNICODE|JSON_UNESCAPED_SLASHES); e("\u{2029}", JSON_UNESCAPED_UNICODE|JSON_UNESCAPED_LINE_TERMINATORS); e("<a>'&\"", JSON_HEX_TAG|JSON_HEX_AMP|JSON_HEX_APOS|JSON_HEX_QUOT);
e("a\xed\xa0\x80\xc3", JSON_INVALID_UTF8_SUBSTITUTE); e("a\xf0\x80\x80\x80b\xe2\x82", JSON_INVALID_UTF8_IGNORE);
try { json_encode("\xff", JSON_THROW_ON_ERROR); } catch (JsonException $x) { echo get_class($x), $x->getCode(), $x->getMessage(), "\n"; }
json_decode('{'); json_decode('1', flags: JSON_THROW_ON_ERROR); echo json_last_error_msg(), "\n";
json_encode(1, JSON_THROW_ON_ERROR); echo json_last_error_msg(), "\n";
var_dump(json_validate(''), json_last_error_msg(), json_decode('{"a":{"b":[]}}', null, 512, JSON_OBJECT_AS_ARRAY), json_decode('{"a":1,"a":2,"0":3}'), json_decode('{"a":1,"0":3}', true));
e(1.0, 0, PHP_INT_MAX);
--EXPECTF--
'1' 0 No error
'-0' 0 No error
'-0.0' 0 No error
'1.0e+22' 0 No error
'1.0e+22' 0 No error
'0.30000000000000004' 0 No error
'[1.5e-7,100.0]' 0 No error
false 7 Inf and NaN cannot be JSON encoded
'[0,1]' 7 Inf and NaN cannot be JSON encoded
false 7 Inf and NaN cannot be JSON encoded
'12' 0 No error
'12' 0 No error
'12' 0 No error
'1000.0' 0 No error
'"0x1A"' 0 No error
'0.5' 0 No error
'5.0' 0 No error
'0' 0 No error
'1' 0 No error
'1.0' 0 No error
'9.223372036854776e+18' 0 No error
'"abc"' 0 No error
'""' 0 No error
'1' 0 No error
'"1e500"' 0 No error
'" "' 0 No error
'{"12":3}' 0 No error
'[
    [],
    {},
    [
        []
    ]
]' 0 No error
'{
    "0": {},
    "1": {}
}' 0 No error
'{"a":1,"n":null}' 0 No error

Deprecated: Creation of dynamic property P::$dyn is deprecated in %s on line 8

Deprecated: Creation of dynamic property P::$0 is deprecated in %s on line 8
'{"a":1,"n":null,"dyn":1,"0":"z"}' 0 No error
'{"x":"X","w":2}' 0 No error

Deprecated: Creation of dynamic property H::$dy is deprecated in %s on line 10
'{"x":"X","w":2,"dy":2}' 0 No error
'{}' 0 No error
'{}' 0 No error
'{"0":1,"1":2}' 0 No error
'{}' 0 No error
'{"k":[1]}' 0 No error
'{"0":1}' 0 No error
'{}' 0 No error
'{}' 0 No error
'{}' 0 No error
'[null,null]' 0 No error
'[1,2]' 0 No error

Deprecated: Creation of dynamic property ArrayObject::$pub is deprecated in %s on line 11
'{}' 0 No error
'"x"' 0 No error
false 11 Non-backed enums have no default serialization
'[0,2]' 11 Non-backed enums have no default serialization
'{"X":"x"}' 0 No error
'[1]' 0 No error
'2' 0 No error
false 5 Malformed UTF-8 characters, possibly incorrectly encoded
'[null]' 5 Malformed UTF-8 characters, possibly incorrectly encoded
false 6 Recursion detected
'[1,null]' 6 Recursion detected
false 6 Recursion detected
'{"self":null}' 6 Recursion detected
false 6 Recursion detected
'[null]' 6 Recursion detected
|Recursion detected
'{"p":1}' 0 No error
false 8 Type is not supported
'[null,1]' 8 Type is not supported
false 1 Maximum stack depth exceeded
'[[1]]' 0 No error
false 1 Maximum stack depth exceeded
'1' 0 No error
false 1 Maximum stack depth exceeded
'[[1]]' 1 Maximum stack depth exceeded
'{"":1,"a":null}' 5 Malformed UTF-8 characters, possibly incorrectly encoded
'null' 5 Malformed UTF-8 characters, possibly incorrectly encoded
'"\\u0000\\u001f<\\/>\'&\\"\\u2028\\ud83d\\ude00\\u00e9"' 0 No error
'"\\u2028😀é/"' 0 No error
'" "' 0 No error
'"\\u003Ca\\u003E\\u0027\\u0026\\u0022"' 0 No error
'"a\\ufffd\\ufffd"' 0 No error
'"ab"' 0 No error
JsonException5Malformed UTF-8 characters, possibly incorrectly encoded
Syntax error near location 1:2
Syntax error near location 1:2
bool(false)
string(12) "Syntax error"
array(1) {
  ["a"]=>
  array(1) {
    ["b"]=>
    array(0) {
    }
  }
}
object(stdClass)#4 (2) {
  ["a"]=>
  int(2)
  ["0"]=>
  int(3)
}
array(2) {
  ["a"]=>
  int(1)
  [0]=>
  int(3)
}

Fatal error: Uncaught ValueError: json_encode(): Argument #3 ($depth) must be between -2147483648 and 2147483647 in %s:2
Stack trace:
#0 %s(2): json_encode(1.0, 0, 9223372036854775807)
#1 %s(28): e(1.0, 0, 9223372036854775807)
#2 {main}
  thrown in %s on line 2

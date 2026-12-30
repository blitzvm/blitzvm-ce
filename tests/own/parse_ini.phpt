--TEST--
parse_ini_string(): sections, offsets, types, operators and variables
--FILE--
<?php
const NAME = 'constant';
putenv('INI_TEST=from environment');
$text = <<<'INI'
[first]
a = NAME
b[] = "quoted ; text" ; comment
b[key] = ${INI_TEST}
c = (1 | 4) & ~2
d = ${missing:-fallback}
[second]
e = yes
f = 1.5
g = 'raw $x'
INI;
echo json_encode(parse_ini_string($text, true, INI_SCANNER_TYPED)), "\n";
echo json_encode(parse_ini_string($text, false, INI_SCANNER_RAW)), "\n";
var_dump(parse_ini_string('a=(1'));
--EXPECTF--
{"first":{"a":"constant","b":{"0":"quoted ; text","key":"from environment"},"c":5,"d":"fallback"},"second":{"e":true,"f":1.5,"g":"raw $x"}}
{"a":"NAME","b":{"0":"quoted ; text","key":"${INI_TEST}"},"c":"(1 | 4) & ~2","d":"${missing:-fallback}","e":"yes","f":"1.5","g":"'raw $x'"}

Warning: syntax error, unexpected END_OF_LINE, expecting '^' or '|' or '&' or ')' in Unknown on line 1
 in %s on line %d
bool(false)

--TEST--
json: decoding errors, locations, depth and the parser stack
--FILE--
<?php
function t($s,$d=512,$f=0){ $r=json_decode($s,false,$d,$f); echo var_export($r,true),' ',json_last_error(),' ',json_last_error_msg(),"\n"; var_dump(json_validate($s,$d, $f & JSON_INVALID_UTF8_IGNORE)); echo json_last_error_msg(),"\n";}
t('1',1); t('[1]',1); t('[[1]]',2); t('[[1]]',3); t('{"a":{}}',1);
t("[1,\n 2 x"); t("[\"é\", x]"); t('[1,]'); t('{"a":1,}'); t('[}'); t('{]'); t('tru'); t('-01'); t('1.5e'); t('"\\x"'); t('"\\ud800"'); t('"\\u00e9\\u20AC"'); t("\"\xff\""); t("[1] \x00"); t('{"\\u0000a":1}');
t('12345678901234567890',512,JSON_BIGINT_AS_STRING); t('-9223372036854775808'); t('1E400'); t('-0.0'); t("\"a\xffb\xc3\"",512,JSON_INVALID_UTF8_IGNORE); t("\"a\xed\xa0\x80b\\n\"",512,JSON_INVALID_UTF8_SUBSTITUTE);
foreach (['[' => ']', '[1,' => ']', '{"a":' => '}', '{"b":1,"a":' => '}'] as $open => $close) {
    foreach ([2499, 2500, 3332, 3333, 4998, 4999, 9000] as $n) {
        json_decode(str_repeat($open, $n) . '1' . str_repeat($close, $n), true, 100000);
        echo json_last_error(), ' ';
    }
    echo json_last_error_msg(), "\n";
}
--EXPECT--
1 0 No error
bool(true)
No error
NULL 1 Maximum stack depth exceeded near location 1:1
bool(false)
Maximum stack depth exceeded near location 1:1
NULL 1 Maximum stack depth exceeded near location 1:2
bool(false)
Maximum stack depth exceeded near location 1:2
array (
  0 => 
  array (
    0 => 1,
  ),
) 0 No error
bool(true)
No error
NULL 1 Maximum stack depth exceeded near location 1:1
bool(false)
Maximum stack depth exceeded near location 1:1
NULL 4 Syntax error near location 2:4
bool(false)
Syntax error near location 2:4
NULL 4 Syntax error near location 1:7
bool(false)
Syntax error near location 1:7
NULL 4 Syntax error near location 1:4
bool(false)
Syntax error near location 1:4
NULL 4 Syntax error near location 1:8
bool(false)
Syntax error near location 1:8
NULL 2 State mismatch (invalid or malformed JSON) near location 1:2
bool(false)
State mismatch (invalid or malformed JSON) near location 1:2
NULL 2 State mismatch (invalid or malformed JSON) near location 1:2
bool(false)
State mismatch (invalid or malformed JSON) near location 1:2
NULL 4 Syntax error near location 1:1
bool(false)
Syntax error near location 1:1
NULL 4 Syntax error near location 1:3
bool(false)
Syntax error near location 1:3
NULL 4 Syntax error near location 1:4
bool(false)
Syntax error near location 1:4
NULL 4 Syntax error near location 1:1
bool(false)
Syntax error near location 1:1
NULL 10 Single unpaired UTF-16 surrogate in unicode escape near location 1:1
bool(false)
Single unpaired UTF-16 surrogate in unicode escape near location 1:1
'é€' 0 No error
bool(true)
No error
NULL 5 Malformed UTF-8 characters, possibly incorrectly encoded near location 1:1
bool(false)
Malformed UTF-8 characters, possibly incorrectly encoded near location 1:1
NULL 3 Control character error, possibly incorrectly encoded near location 1:5
bool(false)
Control character error, possibly incorrectly encoded near location 1:5
NULL 9 The decoded property name is invalid near location 1:12
bool(true)
No error
'12345678901234567890' 0 No error
bool(true)
No error
-9223372036854775807-1 0 No error
bool(true)
No error
INF 0 No error
bool(true)
No error
-0.0 0 No error
bool(true)
No error
'ab' 0 No error
bool(true)
No error
'a���b
' 0 No error
bool(false)
Malformed UTF-8 characters, possibly incorrectly encoded near location 1:1
0 0 0 0 0 4 4 Syntax error near location 1:5000
0 4 4 4 4 4 4 Syntax error near location 1:7499
0 4 4 4 4 4 4 Syntax error near location 1:12497
4 4 4 4 4 4 4 Syntax error near location 1:18328

--TEST--
iconv: conversion, strings and MIME headers
--FILE--
<?php
var_dump(extension_loaded("iconv"), iconv("UTF-8","ASCII//IGNORE","aé b"), iconv("UTF-8","ASCII//TRANSLIT","aé€ b"), iconv("UTF-8","ASCII","aé"), bin2hex(iconv("UTF-8","UTF-16LE//IGNORE","a\xffbcd")), iconv("UTF-8","UTF-8//IGNORE","a\xff"), iconv("UTF-8","UTF-8","a\xc3"), iconv_strlen("a\xc3"), iconv_substr("abc",5), iconv_substr("abc",1,0), iconv_substr("héllo",-3,2), iconv_strrpos("abab","ab"), iconv_get_encoding(), iconv("nope","UTF-8","a"), iconv_strpos("héllo","l"), iconv_strpos("héllo","l",-1), ICONV_IMPL);
foreach(["héllo wörld", "plain", str_repeat("é",60), str_repeat("a ",50)."é"] as $s) foreach(["B","Q"] as $sc) { $e=iconv_mime_encode("Subject",$s,["scheme"=>$sc]); echo $e,"\n"; var_dump(iconv_mime_decode($e), iconv_mime_decode($e,ICONV_MIME_DECODE_STRICT)); }
var_dump(iconv_mime_decode_headers("Subject: =?UTF-8?B?aMOp?=\r\nTo: a@b\r\nTo: c\r\n =?UTF-8?Q?d_e?= f\n"));
foreach(["=?UTF-8?X?a?=","=?nope?B?aa?=","a =? b","=?UTF-8?Q?a?=b","=?UTF-8?Q?a?= =?UTF-8?Q?b?=","x =?UTF-8?Q?abc"] as $s) foreach([0,1,2,3] as $m) var_dump(iconv_mime_decode($s,$m));
var_dump(iconv_set_encoding("internal_encoding","ISO-8859-1"), iconv_get_encoding("internal_encoding"), iconv_strlen("é"));
--EXPECTF--

Notice: iconv(): Detected an illegal character in input string in %s on line 2

Notice: iconv(): Detected an incomplete multibyte character in input string in %s on line 2

Notice: iconv_strlen(): Detected an incomplete multibyte character in input string in %s on line 2

Warning: iconv(): Wrong encoding, conversion from "nope" to "UTF-8" is not allowed in %s on line 2
bool(true)
string(3) "a b"
string(7) "aeEUR b"
bool(false)
string(16) "6100620063006400"
string(1) "a"
bool(false)
bool(false)
string(0) ""
string(0) ""
string(2) "ll"
int(2)
array(3) {
  ["input_encoding"]=>
  string(5) "UTF-8"
  ["output_encoding"]=>
  string(5) "UTF-8"
  ["internal_encoding"]=>
  string(5) "UTF-8"
}
bool(false)
int(2)
bool(false)
string(5) "glibc"
Subject: =?UTF-8?B?aMOpbGxvIHfDtnJsZA==?=
string(22) "Subject: héllo wörld"
string(22) "Subject: héllo wörld"
Subject: =?UTF-8?Q?h=C3=A9llo=20w=C3=B6rld?=
string(22) "Subject: héllo wörld"
string(22) "Subject: héllo wörld"
Subject: =?UTF-8?B?cGxhaW4=?=
string(14) "Subject: plain"
string(14) "Subject: plain"
Subject: =?UTF-8?Q?plain?=
string(14) "Subject: plain"
string(14) "Subject: plain"
Subject: =?UTF-8?B?w6nDqcOpw6nDqcOpw6nDqcOpw6nDqcOpw6nDqcOpw6nDqQ==?=
 =?UTF-8?B?w6nDqcOpw6nDqcOpw6nDqcOpw6nDqcOpw6nDqcOpw6nDqcOpw6nDqQ==?=
 =?UTF-8?B?w6nDqcOpw6nDqcOpw6nDqcOpw6nDqcOpw6nDqcOpw6nDqcOpw6nDqQ==?=
 =?UTF-8?B?w6nDqcOp?=
string(129) "Subject: éééééééééééééééééééééééééééééééééééééééééééééééééééééééééééé"
string(129) "Subject: éééééééééééééééééééééééééééééééééééééééééééééééééééééééééééé"
Subject: =?UTF-8?Q?=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9?=
 =?UTF-8?Q?=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9?=
 =?UTF-8?Q?=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9?=
 =?UTF-8?Q?=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9?=
 =?UTF-8?Q?=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9?=
 =?UTF-8?Q?=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9=C3=A9?=
 =?UTF-8?Q?=C3=A9?=
string(129) "Subject: éééééééééééééééééééééééééééééééééééééééééééééééééééééééééééé"
string(129) "Subject: éééééééééééééééééééééééééééééééééééééééééééééééééééééééééééé"
Subject: =?UTF-8?B?YSBhIGEgYSBhIGEgYSBhIGEgYSBhIGEgYSBhIGEgYSBhIGE=?=
 =?UTF-8?B?IGEgYSBhIGEgYSBhIGEgYSBhIGEgYSBhIGEgYSBhIGEgYSBhIGEgYSA=?=
 =?UTF-8?B?YSBhIGEgYSBhIGEgYSBhIGEgYSBhIGEgw6k=?=
string(111) "Subject: a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a é"
string(111) "Subject: a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a é"
Subject: =?UTF-8?Q?a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a?=
 =?UTF-8?Q?=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20?=
 =?UTF-8?Q?a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a=20a?=
 =?UTF-8?Q?=20a=20a=20a=20a=20a=20=C3=A9?=
string(111) "Subject: a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a é"
string(111) "Subject: a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a é"
array(2) {
  ["Subject"]=>
  string(3) "hé"
  ["To"]=>
  array(2) {
    [0]=>
    string(3) "a@b"
    [1]=>
    string(7) "c d e f"
  }
}

Warning: iconv_mime_decode(): Malformed string in %s on line 5
bool(false)

Warning: iconv_mime_decode(): Malformed string in %s on line 5
bool(false)
string(13) "=?UTF-8?X?a?="
string(13) "=?UTF-8?X?a?="

Warning: iconv_mime_decode(): Wrong encoding, conversion from "???" to "UTF-8" is not allowed in %s on line 5
bool(false)

Warning: iconv_mime_decode(): Wrong encoding, conversion from "???" to "UTF-8" is not allowed in %s on line 5
bool(false)
string(13) "=?nope?B?aa?="
string(13) "=?nope?B?aa?="

Warning: iconv_mime_decode(): Malformed string in %s on line 5
bool(false)

Warning: iconv_mime_decode(): Malformed string in %s on line 5
bool(false)
string(2) "a "
string(2) "a "
string(2) "ab"
string(14) "=?UTF-8?Q?a?=b"
string(2) "ab"
string(14) "=?UTF-8?Q?a?=b"
string(2) "ab"
string(2) "ab"
string(2) "ab"
string(2) "ab"

Warning: iconv_mime_decode(): Malformed string in %s on line 5
bool(false)

Warning: iconv_mime_decode(): Malformed string in %s on line 5
bool(false)
string(2) "x "
string(2) "x "

Deprecated: iconv_set_encoding(): Use of iconv.internal_encoding is deprecated in %s on line 6
bool(true)
string(10) "ISO-8859-1"
int(2)

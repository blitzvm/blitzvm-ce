--TEST--
mbstring: common functions
--FILE--
<?php
var_dump(extension_loaded("mbstring"), mb_strlen("héllo"), mb_substr("héllo", 1, 3), mb_strtoupper("straße éà"), mb_convert_case("hello WORLD", MB_CASE_TITLE));
echo mb_strpos("aébéc", "é", 2), " ", mb_strrpos("aébéc", "é"), " ", mb_stripos("ABÉ", "é"), "\n";
var_dump(bin2hex(mb_convert_encoding("é€", "UTF-16LE", "UTF-8")), bin2hex(mb_convert_encoding("é€", "Windows-1252", "UTF-8")), mb_convert_encoding("\xe9t\xe9", "UTF-8", "ISO-8859-1"));
var_dump(mb_check_encoding("\xff", "UTF-8"), mb_detect_encoding("\xe9", ["UTF-8", "ISO-8859-1"], true), mb_str_split("aébc", 2), mb_strimwidth("Hello World", 0, 8, "..."), mb_str_pad("é", 4, "-", STR_PAD_BOTH), mb_trim("  é  "), mb_ord("€"), mb_chr(233));
echo mb_encode_mimeheader("héllo wörld", "UTF-8"), "\n", mb_decode_mimeheader("=?UTF-8?Q?h=C3=A9?= x"), "\n";
echo mb_encode_numericentity("é", [0x80, 0x10FFFF, 0, 0x1FFFFF], "UTF-8"), "\n";
--EXPECT--
bool(true)
int(5)
string(4) "éll"
string(12) "STRASSE ÉÀ"
string(11) "Hello World"
3 3 2
string(8) "e900ac20"
string(4) "e980"
string(5) "été"
bool(false)
string(10) "ISO-8859-1"
array(2) {
  [0]=>
  string(3) "aé"
  [1]=>
  string(2) "bc"
}
string(8) "Hello..."
string(5) "-é--"
string(2) "é"
int(8364)
string(2) "é"
=?UTF-8?B?aMOpbGxvIHfDtnJsZA==?=
hé x
&#233;

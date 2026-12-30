--TEST--
hebrev, the C locale and comparison results
--FILE--
<?php
var_dump(bin2hex(hebrev("abc \xe0\xe1 (def) \xe2,\n\xe3 xyz")), bin2hex(hebrev("\xe0\xe1\xe2 hello world \xe3\xe4\xe5 and more text here", 10)));
var_dump(setlocale(LC_ALL,"C"), setlocale(LC_ALL,0), setlocale(LC_CTYPE,"xx_XX", "C"), nl_langinfo(CODESET), nl_langinfo(ABDAY_1), nl_langinfo(MON_12), nl_langinfo(D_T_FMT), nl_langinfo(NOEXPR), nl_langinfo(CRNCYSTR));
var_dump(strcasecmp("ab","abcd"), strcmp("abc","abz"), sprintf("[%.2x][%5.1b][%.x]", 255, 5, 3), explode(",","a,b",0));
--EXPECT--
string(42) "2ce220286465662920e1e0206162630a78797a20e3"
string(76) "776f726c6420e2e1e00ae5e4e32068656c6c6f0a7465787420686572650a616e64206d6f7265"
string(1) "C"
string(1) "C"
string(1) "C"
string(14) "ANSI_X3.4-1968"
string(3) "Sun"
string(8) "December"
string(20) "%a %b %e %H:%M:%S %Y"
string(5) "^[nN]"
string(1) "-"
int(-1)
int(-23)
string(12) "[][     ][3]"
array(1) {
  [0]=>
  string(3) "a,b"
}
--TEST--
ctype: character classes
--FILE--
<?php
foreach (['alnum','alpha','cntrl','digit','lower','graph','print','punct','space','upper','xdigit'] as $c) {
    $f = "ctype_$c";
    foreach (["", "abc", "AB1", " \t\n", "\x0b", "!?", "\x00", "é", "09af"] as $s) echo (int)$f($s);
    echo " $c\n";
}
set_error_handler(function ($level, $message) { echo $message, "\n"; return true; });
var_dump(ctype_digit(48), ctype_digit(-1000), ctype_digit(1000), ctype_alpha(1.5));
--EXPECT--
011000001 alnum
010000000 alpha
000010100 cntrl
000000000 digit
010000000 lower
011001001 graph
011001001 print
000001000 punct
000110000 space
000000000 upper
011000001 xdigit
ctype_digit(): Argument of type int will be interpreted as string in the future
ctype_digit(): Argument of type int will be interpreted as string in the future
ctype_digit(): Argument of type int will be interpreted as string in the future
ctype_alpha(): Argument of type float will be interpreted as string in the future
bool(true)
bool(false)
bool(true)
bool(false)

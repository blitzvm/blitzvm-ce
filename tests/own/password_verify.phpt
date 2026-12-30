--TEST--
password_verify() against hashes made by PHP
--FILE--
<?php
$long = str_repeat('a', 72) . 'tail';
$cases = [
    [$long, '$2y$04$JphqtJNJQyL4luCe8ftrh.ucMnGc1eYUdI4JWvp7nWeKAIblR1Nx6'],
    ['secret', '$2y$05$EwXrIN5OYAWoWb5gqYGnBunv4Z3IDGveIhDTB8MyZfJodtt8aQ/cm'],
    ["p\xc3\xa4ss\xff", '$2y$04$va7osQmcyA9K1PZPg5gsMufdx14hSgJ9PsxYuqJXP/LS75z6t9os.'],
    ['secret', '$argon2id$v=19$m=32,t=3,p=1$d29ZdFBpY1BKNGdPSnl5cA$/7GwQjXxKJxwaPRwi9jZfZ/vjvTAg9B1wBLgLWAEGCE'],
    ["a\0b", '$argon2id$v=19$m=128,t=2,p=2$ajJOWDVHeHU5emtXTDkxdg$eBYR3OmmHLaRdgo4+vGZ8ea8OOUHNthK1xaIB0yuFzI'],
    ['secret', '$argon2i$v=19$m=64,t=1,p=1$ZExFdmZpYTZLSDlIUWw2MQ$qa9DZVBY1RPKYYKJK64+ktnEq+Tx1PK0JCTCGXJDbl4'],
    ['secret', '$2a$04$abcdefghijklmnopqrstuu2r9OfJnfCsdneAXAGHnS4UpFFP8WIrW'],
    ['secret', '$2b$04$abcdefghijklmnopqrstuu2r9OfJnfCsdneAXAGHnS4UpFFP8WIrW'],
];
foreach ($cases as [$password, $hash]) {
    echo (int) password_verify($password, $hash), (int) password_verify('x' . $password, $hash), ' ';
}
echo "\n";
// bcrypt reads 72 bytes, and up to a null byte
var_dump(password_verify(str_repeat('a', 72), $cases[0][1]), password_verify(str_repeat('a', 71), $cases[0][1]));
var_dump(password_verify("secret\0junk", $cases[1][1]), password_verify("sec\0ret", $cases[1][1]));
var_dump(password_verify('a', $cases[4][1]));
try {
    password_hash("a\0b", PASSWORD_BCRYPT);
} catch (ValueError $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
10 10 10 10 10 10 10 10 
bool(true)
bool(false)
bool(true)
bool(false)
bool(false)
Bcrypt password must not contain null character
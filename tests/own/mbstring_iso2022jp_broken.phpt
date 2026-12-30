--TEST--
ISO-2022-JP: cut off and unknown escapes, JIS X 0212, ESC ( H
--EXTENSIONS--
mbstring
--FILE--
<?php
foreach ([
    '1b2442414a', '1b284821', '1b242844352121', '1b24284435211b2842', '1b2428976d', '0e1b2428', '0e1b242830', '0e1b284130',
    '1b2443', '1b2841', '1b2424', '1b24', '7e1b28487e', '1b284a5c7e1b2842', '0e31', 'b1', '1b2442b1', '1b244221200a',
] as $hex) {
    $s = hex2bin($hex);
    echo str_pad($hex, 18), ' ', bin2hex(mb_convert_encoding($s, 'UTF-8', 'ISO-2022-JP')), ' ',
        (int) mb_check_encoding($s, 'ISO-2022-JP'), ' ', mb_strlen($s, 'ISO-2022-JP'), "\n";
}
--EXPECT--
1b2442414a         e8a8b4 0 1
1b284821           21 0 1
1b242844352121     e592813f 0 2
1b24284435211b2842 e59281 0 1
1b2428976d         3f24283f6d 0 5
0e1b2428           3f 0 1
0e1b242830         3f2428efbdb0 0 4
0e1b284130         3f28efbe81efbdb0 0 4
1b2443             3f2443 0 3
1b2841             3f2841 0 3
1b2424             3f2424 0 3
1b24               3f 0 1
7e1b28487e         7e7e 0 2
1b284a5c7e1b2842   c2a5e280be 1 2
0e31               efbdb1 0 1
b1                 efbdb1 0 1
1b2442b1           efbdb1 0 1
1b244221200a       3f0a 0 2
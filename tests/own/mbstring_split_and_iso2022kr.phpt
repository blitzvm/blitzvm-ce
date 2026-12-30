--TEST--
mb_str_split() cuts the East Asian code pages by first bytes; ISO-2022-KR refuses what it has not
--EXTENSIONS--
mbstring
--FILE--
<?php
foreach (['SJIS', 'CP932', 'EUC-JP', 'CP936', 'BIG-5', 'EUC-KR', 'UHC', 'EUC-CN', 'CP950', 'GB18030'] as $e) {
    foreach (["\x80\xa1abc", "ab\x81\xfd\xfe\xffab", "a\x81", "\x8e\xa1\x8f\xa1\xa1z"] as $s) {
        echo $e, ' ', implode(',', array_map('bin2hex', mb_str_split($s, 1, $e))), ' ', implode(',', array_map('bin2hex', mb_str_split($s, 3, $e))), "\n";
    }
}
foreach ([0x2120, 0x2121, 0x2123, 0x6846, 0x8080, 0x8081, 0xAC00] as $code) {
    echo dechex($code), ' ', bin2hex(mb_convert_encoding(pack('n', $code), 'ISO-2022-KR', 'UTF-16BE')), "\n";
}
?>
--EXPECT--
SJIS 80,a1,61,62,63 80a161,6263
SJIS 61,62,81fd,fe,ff,61,62 616281fd,feff61,62
SJIS 61,81 6181
SJIS 8ea1,8fa1,a1,7a 8ea18fa1a1,7a
CP932 80,a1,61,62,63 80a161,6263
CP932 61,62,81fd,feff,61,62 616281fd,feff6162
CP932 61,81 6181
CP932 8ea1,8fa1,a1,7a 8ea18fa1a1,7a
EUC-JP 80,a161,62,63 80a16162,63
EUC-JP 61,62,81,fdfe,ff,61,62 616281,fdfeff61,62
EUC-JP 61,81 6181
EUC-JP 8ea1,8fa1a1,7a 8ea18fa1a17a
CP936 80,a161,62,63 80a16162,63
CP936 61,62,81fd,feff,61,62 616281fd,feff6162
CP936 61,81 6181
CP936 8ea1,8fa1,a17a 8ea18fa1a17a
BIG-5 80,a161,62,63 80a16162,63
BIG-5 61,62,81fd,feff,61,62 616281fd,feff6162
BIG-5 61,81 6181
BIG-5 8ea1,8fa1,a17a 8ea18fa1a17a
EUC-KR 80,a161,62,63 80a16162,63
EUC-KR 61,62,81,fdfe,ff,61,62 616281,fdfeff61,62
EUC-KR 61,81 6181
EUC-KR 8e,a18f,a1a1,7a 8ea18fa1a1,7a
UHC 80,a161,62,63 80a16162,63
UHC 61,62,81fd,feff,61,62 616281fd,feff6162
UHC 61,81 6181
UHC 8ea1,8fa1,a17a 8ea18fa1a17a
EUC-CN 80,a161,62,63 80a16162,63
EUC-CN 61,62,81,fdfe,ff,61,62 616281,fdfeff61,62
EUC-CN 61,81 6181
EUC-CN 8e,a18f,a1a1,7a 8ea18fa1a1,7a
CP950 80,a161,62,63 80a16162,63
CP950 61,62,81fd,feff,61,62 616281fd,feff6162
CP950 61,81 6181
CP950 8ea1,8fa1,a17a 8ea18fa1a17a
GB18030 3f,a161,62,63 3fa16162,63
GB18030 61,62,81fd,3f,61,62 616281fd,3f6162
GB18030 61,3f 613f
GB18030 8ea1,8fa1,a17a 8ea18fa1a17a
2120 1b2429433f
2121 1b2429430e22650f
2123 1b2429433f
6846 1b2429433f
8080 1b2429433f
8081 1b2429433f
ac00 1b2429430e30210f
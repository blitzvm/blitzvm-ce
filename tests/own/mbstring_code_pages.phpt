--TEST--
The Japanese, Chinese and Korean sets of encoding_rs read and write as mbstring has them
--EXTENSIONS--
mbstring
--FILE--
<?php
foreach (['CP932', 'CP936', 'UHC', 'SJIS', 'EUC-JP', 'EUC-KR', 'EUC-CN'] as $e) {
    foreach (["日本語テスト~\\", "¥‾−¢£¬", "中文€", "한국어 똠", "\u{E000}\u{E5E5}\u{F8F5}"] as $s) {
        $b = @mb_convert_encoding($s, $e, 'UTF-8');
        echo $e, ' ', bin2hex($b), ' ', bin2hex(mb_convert_encoding($b, 'UTF-8', $e)), ' ', mb_strlen($b, $e), "\n";
    }
    foreach (["\x80", "\x81", "\x81\x20", "\xa2\xe3", "\xc9A", "\xfe\xa1", "\xff", "\xfa\x40"] as $b) {
        echo bin2hex($b), ':', bin2hex(mb_convert_encoding($b, 'UTF-8', $e)), ' ', mb_check_encoding($b, $e) ? 'ok' : 'bad', "\n";
    }
    $b = mb_convert_encoding("a가あ中b", $e, 'UTF-8');
    for ($i = 0; $i <= strlen($b); $i++) echo bin2hex(mb_strcut($b, $i, 3, $e)), ',';
    echo "\n", mb_substr($b, 1, 2, $e) === substr($b, 1, 4) ? 'same' : bin2hex(mb_substr($b, 1, 2, $e)), ' ', mb_strwidth($b, $e), "\n";
    echo count(array_filter(mb_list_encodings(), fn($n) => $n === $e)), ' ', mb_preferred_mime_name($e), ' ', implode(',', mb_encoding_aliases($e)), "\n";
}
?>
--EXPECT--
CP932 93fa967b8cea8365835883677e5c e697a5e69cace8aa9ee38386e382b9e383887e5c 8
CP932 5c7e817c8191819281ca 5c7eefbc8defbfa0efbfa1efbfa2 6
CP932 928695b63f e4b8ade696873f 3
CP932 3f3f3f203f 3f3f3f203f 5
CP932 f040f8453f ee8080ee97a53f 3
80:3f bad
81:3f bad
8120:3f bad
a2e3:efbda23f bad
c941:efbe8941 ok
fea1:3fefbda1 bad
ff:3f bad
fa40:e285b0 ok
613f,3f82a0,82a0,82a0,928662,928662,62,,
3f82a0 7
1 Shift_JIS MS932,Windows-31J,MS_Kanji
CP936 c8d5b1bed55aa5c6a5b9a5c87e5c e697a5e69cace8aa9ee38386e382b9e383887e5c 8
CP936 3fa3fe3f3f3f3f 3fefbfa33f3f3f3f 6
CP936 d6d0cec480 e4b8ade69687e282ac 3
CP936 3f3f3f203f 3f3f3f203f 5
CP936 aaa1a3a0ff ee8080ee97a5efa3b5 3
80:e282ac ok
81:3f bad
8120:3f bad
a2e3:ee9dac ok
c941:e891be ok
fea1:ee91a8 ok
ff:efa3b5 ok
fa40:e9b6a3 ok
613f,3fa4a2,a4a2,a4a2,d6d062,d6d062,62,,
3fa4a2 7
1 CP936 CP-936,GBK
UHC eceddce2e5deabc6abb9abc87e5c e697a5e69cace8aa9ee38386e382b9e383887e5c 8
UHC 3f3f3f3f3f3f 3f3f3f3f3f3f 6
UHC f1e9d9fea2e6 e4b8ade69687e282ac 3
UHC c7d1b1b9beee208c63 ed959ceab5adec96b420eb98a0 5
UHC 3f3f3f 3f3f3f 3
80:3f bad
81:3f bad
8120:3f bad
a2e3:e38f82 ok
c941:3f41 bad
fea1:3f3f bad
ff:3f bad
fa40:3f bad
61b0a1,b0a1,b0a1,aaa2,aaa2,f1e962,f1e962,62,,
same 8
1 UHC CP949
SJIS 93fa967b8cea8365835883677e5c e697a5e69cace8aa9ee38386e382b9e383887e5c 8
SJIS 818f8150817c8191819281ca efbfa5efbfa3e28892c2a2c2a3c2ac 6
SJIS 928695b63f e4b8ade696873f 3
SJIS 3f3f3f203f 3f3f3f203f 5
SJIS 3f3f3f 3f3f3f 3
80:3f bad
81:3f bad
8120:3f bad
a2e3:efbda23f bad
c941:efbe8941 ok
fea1:3fefbda1 bad
ff:3f bad
fa40:3f40 bad
613f,3f82a0,82a0,82a0,928662,928662,62,,
3f82a0 7
1 Shift_JIS x-sjis,SHIFT-JIS
EUC-JP c6fccbdcb8eca5c6a5b9a5c87e5c e697a5e69cace8aa9ee38386e382b9e383887e5c 8
EUC-JP 3fa1b1a1dda1f1a1f2a2cc 3fefbfa3e28892c2a2c2a3c2ac 6
EUC-JP c3e6cab83f e4b8ade696873f 3
EUC-JP 3f3f3f203f 3f3f3f203f 5
EUC-JP 3f3f3f 3f3f3f 3
80:3f bad
81:3f bad
8120:3f20 bad
a2e3:e289aa ok
c941:3f bad
fea1:3f bad
ff:3f bad
fa40:3f bad
613f,3fa4a2,a4a2,a4a2,c3e662,c3e662,62,,
3fa4a2 7
1 EUC-JP EUC,EUC_JP,eucJP,x-euc-jp
EUC-KR eceddce2e5deabc6abb9abc87e5c e697a5e69cace8aa9ee38386e382b9e383887e5c 8
EUC-KR 3f3f3f3f3f3f 3f3f3f3f3f3f 6
EUC-KR f1e9d9fea2e6 e4b8ade69687e282ac 3
EUC-KR c7d1b1b9beee203f ed959ceab5adec96b4203f 5
EUC-KR 3f3f3f 3f3f3f 3
80:3f bad
81:3f bad
8120:3f20 bad
a2e3:e38f82 ok
c941:3f41 bad
fea1:3f3f bad
ff:3f bad
fa40:3f bad
61b0a1,b0a1,b0a1,aaa2,aaa2,f1e962,f1e962,62,,
same 8
1 EUC-KR EUC_KR,eucKR,x-euc-kr
EUC-CN c8d5b1be3fa5c6a5b9a5c87e5c e697a5e69cac3fe38386e382b9e383887e5c 8
EUC-CN 3f3f3f3f3f3f 3f3f3f3f3f3f 6
EUC-CN d6d0cec43f e4b8ade696873f 3
EUC-CN 3f3f3f203f 3f3f3f203f 5
EUC-CN 3f3f3f 3f3f3f 3
80:3f bad
81:3f bad
8120:3f20 bad
a2e3:3f bad
c941:3f bad
fea1:3f3f bad
ff:3f bad
fa40:3f40 bad
613f,3fa4a2,a4a2,a4a2,d6d062,d6d062,62,,
3fa4a2 7
1 CN-GB CN-GB,EUC_CN,eucCN,x-euc-cn,gb2312
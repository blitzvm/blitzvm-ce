--TEST--
getimagesizefromstring() reads PNG, GIF, BMP and ICO headers, and iptcparse() its tags
--FILE--
<?php
$images = [
    "\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR" . pack('NN', 3, 2) . "\x08\x06\0\0\0",
    "GIF89a" . pack('vv', 5, 4) . "\x80\0\0",
    "BM" . str_repeat("\0", 12) . pack('VVVvv', 40, 7, 6, 1, 24) . str_repeat("\0", 8),
    "\0\0\x01\0" . pack('v', 1) . "\x20\x10\0\0\x01\0\x08\0" . str_repeat("\0", 8),
    "not an image at all",
];
foreach ($images as $image) {
    $size = getimagesizefromstring($image);
    echo $size ? "$size[0]x$size[1] {$size['mime']} " . ($size['bits'] ?? '-') : 'false', "\n";
}
var_dump(iptcparse("\x1c\x02\x19\0\x02ab\x1c\x02\x19\0\x01c\0"));
?>
--EXPECT--
3x2 image/png 8
5x4 image/gif 1
7x6 image/bmp 24
32x16 image/vnd.microsoft.icon 8
false
array(1) {
  ["2#025"]=>
  array(2) {
    [0]=>
    string(2) "ab"
    [1]=>
    string(1) "c"
  }
}

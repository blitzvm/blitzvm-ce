--TEST--
zlib: the encodings, a gzip file and its stream, and compression a piece at a time
--EXTENSIONS--
zlib
--FILE--
<?php
$data = str_repeat("Hello, world! ", 100);
foreach ([ZLIB_ENCODING_RAW, ZLIB_ENCODING_GZIP, ZLIB_ENCODING_DEFLATE] as $encoding) {
    $small = zlib_encode($data, $encoding);
    echo strlen($small), " ", md5($small), " ", var_export(zlib_decode($small) === $data, true), "\n";
}
var_dump(gzuncompress(gzcompress($data), 10), gzdecode(""));
$deflate = deflate_init(ZLIB_ENCODING_GZIP, ["level" => 9]);
$out = deflate_add($deflate, $data, ZLIB_NO_FLUSH) . deflate_add($deflate, "", ZLIB_FINISH);
$inflate = inflate_init(ZLIB_ENCODING_GZIP);
var_dump(inflate_add($inflate, $out) === $data, inflate_get_status($inflate), inflate_get_read_len($inflate));
$file = __DIR__ . "/ext_zlib.gz";
$gz = gzopen($file, "wb9");
gzwrite($gz, "one\ntwo\n");
gzclose($gz);
$gz = gzopen($file, "rb");
var_dump(gzgets($gz), gzeof($gz), gzgets($gz), gzeof($gz), gzseek($gz, 1), gzread($gz, 3));
var_dump(gzfile($file), file_get_contents("compress.zlib://$file"));
?>
--CLEAN--
<?php @unlink(__DIR__ . "/ext_zlib.gz"); ?>
--EXPECTF--
28 d00e3e19230a4c4c1ef63dda978200c8 true
46 a90b991a45862f24a0bf1156bcc6f6a8 true
34 a090f6ebe1944d4f664d3af9f6da4fcb true

Warning: gzuncompress(): insufficient memory in %sext_zlib.php on line 7

Warning: gzdecode(): data error in %sext_zlib.php on line 7
bool(false)
bool(false)
bool(true)
int(1)
int(46)
string(4) "one
"
bool(false)
string(4) "two
"
bool(true)
int(0)
string(3) "ne
"
array(2) {
  [0]=>
  string(4) "one
"
  [1]=>
  string(4) "two
"
}
string(8) "one
two
"
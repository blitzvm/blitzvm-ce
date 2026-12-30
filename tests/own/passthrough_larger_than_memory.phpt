--TEST--
readfile(), fpassthru(), copy() and stream copies pass on more than memory_limit a piece at a time
--INI--
memory_limit=16M
--FILE--
<?php
$file = __FILE__ . '.big';
$handle = fopen($file, 'w');
for ($i = 0; $i < 40; $i++) {
    fwrite($handle, str_repeat('a', 1 << 20));
}
fclose($handle);

ob_start(fn () => '', 4096);
$results = [readfile($file), fpassthru(fopen($file, 'r'))];
$results[] = stream_copy_to_stream(fopen($file, 'r'), fopen('php://output', 'w'));
ob_end_clean();
var_dump(...$results);
var_dump(copy($file, "$file.copy"), file_put_contents("$file.copy", fopen($file, 'r')));

echo "kept?";
ob_start();
readfile($file);
echo "not reached";
?>
--CLEAN--
<?php
@unlink(str_replace('.clean.', '.', __FILE__) . '.big');
@unlink(str_replace('.clean.', '.', __FILE__) . '.big.copy');
?>
--EXPECTF--
int(41943040)
int(41943040)
int(41943040)
bool(true)
int(41943040)
kept?
Fatal error: Allowed memory size of 16777216 bytes exhausted%s(tried to allocate %d bytes) in %s on line %d%A

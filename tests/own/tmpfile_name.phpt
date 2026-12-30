--TEST--
tmpfile(): the file is there under its name until the stream goes
--FILE--
<?php
$h = tmpfile();
$path = stream_get_meta_data($h)['uri'];
var_dump(file_exists($path), is_writable($path));
fwrite($h, 'abc');
var_dump(file_get_contents($path));
fclose($h);
clearstatcache();
var_dump(file_exists($path));

$h = tmpfile();
$path = stream_get_meta_data($h)['uri'];
unset($h);
clearstatcache();
var_dump(file_exists($path));

// One still open when the script ends is gone afterwards.
$left = __DIR__ . '/tmpfile_name.txt';
$code = '$h = tmpfile(); file_put_contents($argv[1], stream_get_meta_data($h)["uri"]); $object = new stdClass; $object->h = $h;';
foreach (['', 'exit;', 'nothing();'] as $end) {
    $process = proc_open([PHP_BINARY, '-r', $code . $end, $left], [1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes);
    stream_get_contents($pipes[1]);
    stream_get_contents($pipes[2]);
    proc_close($process);
    clearstatcache();
    var_dump(file_exists(file_get_contents($left)));
}
?>
--CLEAN--
<?php @unlink(__DIR__ . '/tmpfile_name.txt'); ?>
--EXPECT--
bool(true)
bool(true)
string(3) "abc"
bool(false)
bool(false)
bool(false)
bool(false)
bool(false)

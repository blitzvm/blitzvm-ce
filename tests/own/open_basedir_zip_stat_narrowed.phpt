--TEST--
open_basedir: a zip:// stream and an added file after the limit was narrowed
--SKIPIF--
<?php if (!extension_loaded('zip')) die("skip extension missing"); ?>
--FILE--
<?php
$base = __DIR__ . '/open_basedir_zip_stat_narrowed.dir'; $in = "$base/in"; $out = "$base/out";
exec('rm -rf ' . escapeshellarg($base));
mkdir($in, 0777, true); mkdir($out);
chdir($in);
function t(string $label, callable $f): void {
    $GLOBALS['m'] = [];
    try { $v = $f(); } catch (Throwable $e) { $GLOBALS['m'][] = $e->getMessage(); $v = false; }
    $r = preg_grep('/open_basedir/', $GLOBALS['m']) ? 'refused' : ($v === false ? 'failed' : (is_string($v) ? "ok $v" : 'ok'));
    echo "$label: $r\n";
}
mkdir('sub');
$z = new ZipArchive; $z->open('a.zip', ZipArchive::CREATE); $z->addFromString('m', 'mm'); $z->close();
file_put_contents('f', 'data');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
$stream = fopen('zip://a.zip#m', 'r');
$added = new ZipArchive; $added->open('sub/b.zip', ZipArchive::CREATE); $added->addFile('f');
t('fstat', fn() => fstat($stream) !== false);
ini_set('open_basedir', "$in/sub");
t('fstat narrowed', fn() => fstat($stream) !== false);
t('get an added file', fn() => $added->getFromName('f'));
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_zip_stat_narrowed.dir')); ?>
--EXPECT--
fstat: ok
fstat narrowed: refused
get an added file: failed

--TEST--
open_basedir: a file mounted into a phar is judged again when it is read
--SKIPIF--
<?php if (!extension_loaded('phar')) die("skip extension missing"); ?>
--FILE--
<?php
$base = __DIR__ . '/open_basedir_phar_mounted.dir'; $in = "$base/in"; $out = "$base/out";
exec('rm -rf ' . escapeshellarg($base));
mkdir($in, 0777, true); mkdir($out);
chdir($in);
function t(string $label, callable $f): void {
    $GLOBALS['m'] = [];
    try { $v = $f(); } catch (Throwable $e) { $GLOBALS['m'][] = $e->getMessage(); $v = false; }
    $r = preg_grep('/open_basedir/', $GLOBALS['m']) ? 'refused' : ($v === false ? 'failed' : (is_string($v) ? "ok $v" : 'ok'));
    echo "$label: $r\n";
}
mkdir('d');
file_put_contents('s', 'inside'); file_put_contents('k', 'kept'); file_put_contents('d/f', 'listed');
file_put_contents('../out/f', 'outside'); mkdir('../out/dir'); file_put_contents('../out/dir/g', 'outside');
$p = new PharData("$in/a.tar"); $p['x'] = 'x'; $u = "phar://$in/a.tar";
Phar::mount("$u/file", "$in/s"); Phar::mount("$u/kept", "$in/k"); Phar::mount("$u/dir", "$in/d");
// the names lead elsewhere after they were mounted
unlink('s'); symlink('../out/f', 's');
rename('d', 'd0'); symlink('../out/dir', 'd');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
t('getContent', fn() => $p['file']->getContent());
t('getContent inside', fn() => $p['kept']->getContent());
t('scandir', fn() => scandir("$u/dir"));
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_phar_mounted.dir')); ?>
--EXPECT--
getContent: refused
getContent inside: ok kept
scandir: refused

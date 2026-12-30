--TEST--
open_basedir: zip_open() is under the limit
--SKIPIF--
<?php if (!(function_exists('zip_open') && extension_loaded('zip'))) die("skip extension missing"); ?>
--FILE--
<?php
$base = __DIR__ . '/open_basedir_zip_open.dir'; $in = "$base/in"; $out = "$base/out";
exec('rm -rf ' . escapeshellarg($base));
mkdir($in, 0777, true); mkdir($out);
chdir($in);
function t(string $label, callable $f): void {
    $GLOBALS['m'] = [];
    try { $v = $f(); } catch (Throwable $e) { $GLOBALS['m'][] = $e->getMessage(); $v = false; }
    $r = preg_grep('/open_basedir/', $GLOBALS['m']) ? 'refused' : ($v === false ? 'failed' : (is_string($v) ? "ok $v" : 'ok'));
    echo "$label: $r\n";
}
function sh(string $c): string { return trim((string) shell_exec($c)); }
function outside(): void { echo 'outside: ', sh('cd ../out && find . -mindepth 1 | LC_ALL=C sort | tr "\n" " "'), "\n"; }
mkdir('a/b/c', 0777, true); symlink('a/b/c', 'deep');
function zipped($p, $c) { $z = new ZipArchive; $z->open($p, ZipArchive::CREATE); $z->addFromString('m', $c); $z->close(); }
zipped('a/p.zip', 'inside'); zipped('../p.zip', 'OUTSIDE');
symlink('../p.zip', 'of');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
$first = function ($p) { $r = zip_open($p); return is_resource($r) ? zip_entry_read(zip_read($r)) : false; };
t('outside', fn() => $first('../p.zip'));
t('through a link', fn() => $first('of'));
t('through deep', fn() => $first('deep/../../p.zip'));
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_zip_open.dir')); ?>
--EXPECT--
outside: refused
through a link: refused
through deep: ok inside

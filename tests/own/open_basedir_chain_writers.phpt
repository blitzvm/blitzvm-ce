--TEST--
open_basedir: other writers and a link to a dangling link
--SKIPIF--
<?php if (!(extension_loaded('dom') && extension_loaded('xmlwriter') && extension_loaded('zip'))) die("skip extension missing"); ?>
--FILE--
<?php
$base = __DIR__ . '/open_basedir_chain_writers.dir'; $in = "$base/in"; $out = "$base/out";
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
symlink('k2', 'k1'); symlink('../out/k', 'k2');
mkdir('x'); symlink('../k1', 'x/m');
$z = new ZipArchive; $z->open('z.zip', ZipArchive::CREATE); $z->addFromString('m', 'z'); $z->close();
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
t('DOMDocument::save', function () { $d = new DOMDocument; $d->loadXML('<a/>'); return $d->save('k1'); });
t('XMLWriter::openUri', function () { $w = new XMLWriter; return $w->openUri('k1'); });
t('ZipArchive::extractTo', function () { $z = new ZipArchive; $z->open('z.zip'); return $z->extractTo('x'); });
t('ZipArchive close', function () { $z = new ZipArchive; if ($z->open('k1', ZipArchive::CREATE) !== true) return false; $z->addFromString('m', 'x'); return $z->close(); });
outside();
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_chain_writers.dir')); ?>
--EXPECT--
DOMDocument::save: refused
XMLWriter::openUri: refused
ZipArchive::extractTo: refused
ZipArchive close: refused
outside:

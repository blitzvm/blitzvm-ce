--TEST--
open_basedir: ZipArchive and zip:// use the file that was judged
--SKIPIF--
<?php if (!(extension_loaded('zip'))) die("skip extension missing"); ?>
--FILE--
<?php
$base = __DIR__ . '/open_basedir_ziparchive.dir'; $in = "$base/in"; $out = "$base/out";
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
zipped('z.zip', 'z');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
t('open', function () { $z = new ZipArchive; return $z->open('deep/../../p.zip') === true ? $z->getFromName('m') : false; });
t('zip://', fn() => file_get_contents('zip://deep/../../p.zip#m'));
t('create', function () { $z = new ZipArchive; $z->open('deep/../../n.zip', ZipArchive::CREATE); $z->addFromString('m', 'x'); return $z->close(); });
echo 'created: [', sh('cd .. && find . -name n.zip'), "]\n";
t('extract to a new directory', function () { $z = new ZipArchive; $z->open('z.zip'); return $z->extractTo('deep/../../newdir'); });
echo 'newdir: [', sh('cd .. && find . -name newdir'), "]\n";
t('extract to an old one', function () { $z = new ZipArchive; $z->open('z.zip'); return $z->extractTo('deep/../..'); });
echo 'm: [', sh('cd .. && find . -name m'), "]\n";
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_ziparchive.dir')); ?>
--EXPECT--
open: ok inside
zip://: ok inside
create: ok
created: [./in/a/n.zip]
extract to a new directory: refused
newdir: []
extract to an old one: ok
m: [./in/a/m]

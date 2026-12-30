--TEST--
open_basedir: a new PharData is written where it was judged
--SKIPIF--
<?php if (!(extension_loaded('phar'))) die("skip extension missing"); ?>
--FILE--
<?php
$base = __DIR__ . '/open_basedir_phardata.dir'; $in = "$base/in"; $out = "$base/out";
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
symlink('b.tar', 'c.tar'); symlink('../out/new.tar', 'b.tar');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
t('through deep', function () { $p = new PharData('deep/../../n.tar'); $p['m'] = 'x'; unset($p); return true; });
echo 'created: [', sh('cd .. && find . -name n.tar'), "]\n";
t('link to a link', function () { $p = new PharData('c.tar'); $p['m'] = 'x'; unset($p); return true; });
outside();
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_phardata.dir')); ?>
--EXPECT--
through deep: ok
created: [./in/a/n.tar]
link to a link: refused
outside:

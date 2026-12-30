--TEST--
open_basedir: recursive mkdir() makes the name it judged
--FILE--
<?php
$base = __DIR__ . '/open_basedir_mkdir_recursive.dir'; $in = "$base/in"; $out = "$base/out";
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
mkdir('d');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
t('symlink d/up', fn() => symlink('..', 'd/up'));
t('recursive', fn() => mkdir('d/up/../escaped', 0777, true));
t('recursive, two', fn() => mkdir('d/up/../e2/e3', 0777, true));
t('plain', fn() => mkdir('d/up/../plain'));
echo 'base: ', sh('ls .. | LC_ALL=C sort | tr "\n" " "'), "\n";
echo 'd: ', sh('ls d | LC_ALL=C sort | tr "\n" " "'), "\n";
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_mkdir_recursive.dir')); ?>
--EXPECT--
symlink d/up: ok
recursive: ok
recursive, two: ok
plain: refused
base: in out
d: e2 escaped up

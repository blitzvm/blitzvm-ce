--TEST--
open_basedir: a link changed after its name was resolved
--FILE--
<?php
$base = __DIR__ . '/open_basedir_realpath_cache.dir'; $in = "$base/in"; $out = "$base/out";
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
mkdir('good'); file_put_contents('good/f', 'good'); file_put_contents('../out/f', 'outside');
exec('ln -s good dl');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
$short = fn($p) => $p === false ? false : str_replace($in, '', $p);
t('first', fn() => file_get_contents('dl/f'));
exec('ln -sfn ../out dl');
clearstatcache(true);
t('cleared', fn() => file_get_contents('dl/f'));
t('realpath', fn() => $short(realpath('dl/f')));
exec('ln -sfn good dl');
clearstatcache(true);
t('realpath again', fn() => $short(realpath('dl/f')));
t('unlink dl', fn() => unlink('dl'));
t('realpath after unlink', fn() => $short(realpath('dl/f')));
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_realpath_cache.dir')); ?>
--EXPECT--
first: ok good
cleared: refused
realpath: refused
realpath again: ok /good/f
unlink dl: ok
realpath after unlink: failed

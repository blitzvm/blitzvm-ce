--TEST--
open_basedir: linkinfo() judges the directory part of the name
--FILE--
<?php
$base = __DIR__ . '/open_basedir_linkinfo.dir'; $in = "$base/in"; $out = "$base/out";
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
mkdir('d'); mkdir('../out/deep'); symlink('../out/deep', 'od');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
t('od', fn() => linkinfo('od'));
t('od/.', fn() => linkinfo('od/.'));
t('od/..', fn() => linkinfo('od/..'));
t('od/x', fn() => linkinfo('od/x'));
t('d/.', fn() => linkinfo('d/.'));
t('in/.', fn() => linkinfo("$in/."));
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_linkinfo.dir')); ?>
--EXPECT--
od: ok
od/.: refused
od/..: refused
od/x: refused
d/.: ok
in/.: ok

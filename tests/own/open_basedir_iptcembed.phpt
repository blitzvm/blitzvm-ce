--TEST--
open_basedir: iptcembed() reads the file that was judged
--FILE--
<?php
$base = __DIR__ . '/open_basedir_iptcembed.dir'; $in = "$base/in"; $out = "$base/out";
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
$jpeg = fn($t) => "\xFF\xD8\xFF\xDA\x00\x02$t\xFF\xD9";
file_put_contents('a/p.jpg', $jpeg('inside')); file_put_contents('../p.jpg', $jpeg('OUTSIDE'));
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
t('through deep', function () {
    $r = iptcembed('', 'deep/../../p.jpg');
    return $r === false ? false : (str_contains($r, 'OUTSIDE') ? 'OUTSIDE' : 'inside');
});
t('direct', fn() => iptcembed('', '../p.jpg'));
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_iptcembed.dir')); ?>
--EXPECT--
through deep: ok inside
direct: refused

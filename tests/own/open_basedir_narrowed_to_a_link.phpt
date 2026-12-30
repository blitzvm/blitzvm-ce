--TEST--
open_basedir: ini_set() keeps the directory a link led to
--FILE--
<?php
$base = __DIR__ . '/open_basedir_narrowed_to_a_link.dir'; $in = "$base/in"; $out = "$base/out";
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
mkdir('sub'); mkdir('sub_more'); file_put_contents('sub/f', 'inside'); file_put_contents('sub_more/f', 'more');
file_put_contents('../out/f', 'outside'); symlink('sub', 'dl');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
t('narrow', fn() => ini_set('open_basedir', "$in/dl") !== false);
exec('ln -sfn ../out dl');
clearstatcache(true);
t('through the changed link', fn() => file_get_contents("$in/dl/f"));
t('the old directory', fn() => file_get_contents("$in/sub/f"));
t('a name that starts alike', fn() => file_get_contents("$in/sub_more/f"));
t('widen', fn() => ini_set('open_basedir', $in) !== false);
ini_restore('open_basedir');
t('after ini_restore', fn() => file_get_contents("$in/sub_more/f"));
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_narrowed_to_a_link.dir')); ?>
--EXPECT--
narrow: ok
through the changed link: refused
the old directory: ok inside
a name that starts alike: refused
widen: failed
after ini_restore: refused

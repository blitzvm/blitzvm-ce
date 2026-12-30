--TEST--
open_basedir: symlink(), link(), rename() and copy() with either end outside
--FILE--
<?php
$base = __DIR__ . '/open_basedir_both_ends.dir'; $in = "$base/in"; $out = "$base/out";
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
file_put_contents('f', 'data'); file_put_contents('../out/secret', 'outside');
symlink('../out', 'od'); symlink('../out/secret', 'of');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
foreach (['symlink', 'link', 'rename', 'copy'] as $op) {
    t("$op from outside", fn() => $op('../out/secret', "$op-1"));
    t("$op to outside", fn() => $op('f', "../out/$op-2"));
    t("$op from through dir link", fn() => $op('od/secret', "$op-3"));
    t("$op to through dir link", fn() => $op('f', "od/$op-4"));
    t("$op from file link", fn() => $op('of', "$op-5"));
}
t('rename onto file link', fn() => rename('f', 'of'));
t('copy onto file link', fn() => copy('f', 'of'));
t('symlink ..', fn() => symlink('..', 'up'));
t('symlink via missing', fn() => symlink('a/../../out/secret', 's7'));
t('symlink inside', fn() => symlink('../in/f', 's6'));
t('link inside', fn() => link('f', 'h6'));
outside();
echo sh('cat ../out/secret'), "\n";
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_both_ends.dir')); ?>
--EXPECT--
symlink from outside: refused
symlink to outside: refused
symlink from through dir link: refused
symlink to through dir link: refused
symlink from file link: refused
link from outside: refused
link to outside: refused
link from through dir link: refused
link to through dir link: refused
link from file link: refused
rename from outside: refused
rename to outside: refused
rename from through dir link: refused
rename to through dir link: refused
rename from file link: refused
copy from outside: refused
copy to outside: refused
copy from through dir link: refused
copy to through dir link: refused
copy from file link: refused
rename onto file link: refused
copy onto file link: refused
symlink ..: refused
symlink via missing: refused
symlink inside: ok
link inside: ok
outside: ./secret
outside

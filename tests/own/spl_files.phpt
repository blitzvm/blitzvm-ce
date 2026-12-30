--TEST--
SplFileInfo, the directory iterators and SplFileObject
--FILE--
<?php
$dir = __DIR__ . '/spl_files.tmp';
@mkdir("$dir/sub", 0777, true);
file_put_contents("$dir/a.txt", "one\n\n\"x\ny\",z\n");
file_put_contents("$dir/sub/b.php", "<?php");

$found = [];
$walk = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($dir, FilesystemIterator::SKIP_DOTS), RecursiveIteratorIterator::SELF_FIRST);
foreach ($walk as $file) {
    $found[] = $walk->getSubPathname() . ' ' . $file->getExtension() . ' ' . ($file->isDir() ? 'dir' : $file->getSize());
}
sort($found);
print_r($found);

$file = new SplFileObject("$dir/a.txt");
$file->setFlags(SplFileObject::DROP_NEW_LINE | SplFileObject::SKIP_EMPTY | SplFileObject::READ_AHEAD);
foreach ($file as $number => $line) {
    echo $number, ' ', json_encode($line), "\n";
}
$file->setFlags(SplFileObject::READ_CSV);
$file->setCsvControl(',', '"', '');
foreach ($file as $number => $line) {
    echo $number, ' ', json_encode($line), "\n";
}
$info = new SplFileInfo("$dir/sub/b.php");
echo $info->getBasename('.php'), ' ', basename($info->getPath()), ' ', $info->getType(), "\n";
try {
    (new SplFileInfo("$dir/none"))->getSize();
} catch (RuntimeException $e) {
    echo str_replace($dir, 'DIR', $e->getMessage()), "\n";
}
?>
--CLEAN--
<?php
$dir = __DIR__ . '/spl_files.tmp';
@unlink("$dir/sub/b.php");
@unlink("$dir/a.txt");
@rmdir("$dir/sub");
@rmdir($dir);
?>
--EXPECTF--
Array
(
    [0] => a.txt txt 13
    [1] => sub  dir
    [2] => sub/b.php php 5
)
0 "one"
1 "\"x"
2 "y\",z"

Deprecated: Method SplFileObject::setCsvControl() is deprecated since 8.6 in %s on line 21
0 ["one"]
1 [null]
2 ["x\ny","z"]
3 false
b sub file
SplFileInfo::getSize(): stat failed for DIR/none

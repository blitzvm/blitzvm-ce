--TEST--
Reading a phar: mapPhar, phar:// names, include, directory listing, the Phar classes
--INI--
phar.require_hash=1
--FILE--
<?php
function number(int $n): string { return pack('V', $n); }

function phar(string $alias, array $files): string {
    $manifest = number(count($files)) . "\x11\x00" . number(0x10000) . number(strlen($alias)) . $alias . number(0);
    $contents = '';
    foreach ($files as $name => [$text, $flags]) {
        $stored = $flags & 0x1000 ? gzdeflate_stored($text) : $text;
        $manifest .= number(strlen($name)) . $name . number(strlen($text)) . number(1700000000)
            . number(strlen($stored)) . number(crc32($text)) . number($flags | 0644) . number(0);
        $contents .= $stored;
    }
    $data = "<?php Phar::mapPhar('$alias'); require 'phar://$alias/a.php'; __HALT_COMPILER(); ?>\r\n"
        . number(strlen($manifest)) . $manifest . $contents;
    return $data . hash('sha256', $data, true) . number(3) . 'GBMB';
}

// Deflate without compression: one final stored block.
function gzdeflate_stored(string $text): string {
    return "\x01" . pack('vv', strlen($text), ~strlen($text) & 0xffff) . $text;
}

$file = __DIR__ . '/phar_read.tmp.phar';
file_put_contents($file, phar('t.phar', [
    'a.php' => ['<?php include "lib/b.php"; var_dump(basename(Phar::running()), is_file(__DIR__ . "/lib/b.php"), is_writable(__FILE__));', 0],
    'lib/b.php' => ['<?php echo basename(__FILE__), "\n";', 0],
    'data.txt' => ["compressed text\n", 0x1000],
]));
include $file;
echo file_get_contents('phar://t.phar/data.txt');
print_r(scandir('phar://t.phar/'));
foreach (new RecursiveIteratorIterator(new Phar($file)) as $entry) {
    echo $entry->getFilename(), ' ', (int) $entry->isCompressed(), ' ', $entry->getSize(), "\n";
}
var_dump(file_exists('phar://t.phar/nope'), filesize('phar://t.phar/data.txt'));
?>
--CLEAN--
<?php @unlink(__DIR__ . '/phar_read.tmp.phar'); ?>
--EXPECT--
b.php
string(18) "phar_read.tmp.phar"
bool(true)
bool(false)
compressed text
Array
(
    [0] => a.php
    [1] => data.txt
    [2] => lib
)
a.php 0 119
data.txt 1 16
b.php 0 36
bool(false)
int(16)

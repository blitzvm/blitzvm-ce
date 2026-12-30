--TEST--
fileinfo: a chain of a compound document may have 10000 sectors, as in libmagic
--EXTENSIONS--
fileinfo
--FILE--
<?php
/** A compound document's header: the sector size, the first directory sector,
 * and the further lists of the allocation table. */
function compound_header(int $power, int $directory, string $master, int $next = -2, int $lists = 0): string {
    return "\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1" . str_repeat("\0", 22) . pack('vv', $power, 6)
        . str_repeat("\0", 14) . pack('V', $directory) . str_repeat("\0", 4)
        . pack('VVVVV', 4096, -2, 0, $next, $lists) . str_pad($master, 436, "\xff");
}

/** A document whose directory, of empty entries, has $length sectors. */
function document(int $length): string {
    // The sectors of the allocation table come first, then the directory.
    $tables = intdiv($length, 127) + 1;
    $sat = str_repeat(pack('V', -3), $tables);
    for ($i = 1; $i < $length; $i++) {
        $sat .= pack('V', $tables + $i);
    }
    $sat = str_pad($sat . pack('V', -2), $tables * 512, "\xff");
    return compound_header(9, $tables, pack('V*', ...range(0, $tables - 1))) . $sat . str_repeat("\0", $length * 512);
}

$finfo = new finfo();
echo $finfo->buffer(document(10000)), "\n";
echo $finfo->buffer(document(10001)), "\n";
?>
--EXPECT--
Composite Document File V2 Document, Cannot read section info
Composite Document File V2 Document

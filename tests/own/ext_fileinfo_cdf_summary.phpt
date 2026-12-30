--TEST--
fileinfo: summary properties that share one long string, or say too much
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

/** A document with the stream of summary information given. */
function document(string $stream): string {
    $stream = str_pad($stream, (intdiv(max(strlen($stream), 4096) - 1, 512) + 1) * 512, "\0");
    $length = intdiv(strlen($stream), 512);
    $tables = intdiv($length + 1, 127) + 1;
    // The sectors of the allocation table, the directory, then the stream.
    $sat = str_repeat(pack('V', -3), $tables) . pack('V', -2);
    for ($i = 1; $i < $length; $i++) {
        $sat .= pack('V', $tables + 1 + $i);
    }
    $sat = str_pad($sat . pack('V', -2), $tables * 512, "\xff");
    $name = "\x05\0" . implode("\0", str_split('SummaryInformation')) . "\0";
    $entry = str_pad($name, 64, "\0") . pack('vCC', strlen($name) + 2, 2, 0) . str_repeat("\0", 48)
        . pack('VVV', $tables + 1, strlen($stream), 0);
    $directory = str_pad($entry, 512, "\0");
    return compound_header(9, $tables, pack('V*', ...range(0, $tables - 1))) . $sat . $directory . $stream;
}

/** $count properties that are all the one value given. */
function summary(int $count, int $id, string $value): string {
    $section = str_repeat(pack('VV', $id, 8 + 8 * $count), $count) . $value;
    return pack('vvvv', 0xfffe, 0, 6, 2) . str_repeat("\0", 36) . pack('V', 48)
        . pack('VV', 8 + strlen($section), $count) . $section;
}

$finfo = new finfo();
// One string of a megabyte, of bytes that are not shown, 20000 times.
$string = pack('VV', 0x1e, 1 << 20) . str_repeat("\x01", 1 << 20);
echo $finfo->buffer(document(summary(20000, 2, $string))), "\n";
// More than a megabyte of numbers.
echo $finfo->buffer(document(summary(100000, 14, pack('VV', 3, 7)))), "\n";
?>
--EXPECT--
Composite Document File V2 Document, Cannot read section info
Composite Document File V2 Document, Cannot read section info

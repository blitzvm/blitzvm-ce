--TEST--
fileinfo: a compound document whose lists of the allocation table loop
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

$finfo = new finfo(FILEINFO_MIME_TYPE);

// A list that begins with a negative number ends the lists, though it names
// itself as the next.
$list = str_pad(pack('V', -1), 508, "\xff") . pack('V', 0);
echo $finfo->buffer(compound_header(9, -2, '', 0, -1) . $list), "\n";

// A list with nothing but the number of the next, itself: sectors of 4 bytes,
// number 24 at byte 100.
$head = substr_replace(compound_header(2, -2, '', 24, -1), pack('V', 24), 100, 4);
echo $finfo->buffer(str_pad($head, 1024, "\0")), "\n";
?>
--EXPECT--
application/x-ole-storage
application/x-ole-storage

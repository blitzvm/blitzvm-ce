--TEST--
fileinfo: the type and encoding of common formats, by buffer, file and stream
--EXTENSIONS--
fileinfo
--FILE--
<?php
$samples = [
    'empty' => '',
    'text' => "hello world\n",
    'utf8' => "h\xc3\xa9llo\r\n",
    'php' => "<?php echo 1;\n",
    'html' => "<!DOCTYPE html>\n<p>x</p>\n",
    'xml' => "<?xml version=\"1.0\"?>\n<a/>\n",
    'svg' => '<svg xmlns="http://www.w3.org/2000/svg"></svg>',
    'json' => "{\"a\": [1, 2]}\n",
    'csv' => "a,b\n1,2\n",
    'script' => "#!/usr/bin/env bash\necho\n",
    'png' => "\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x03\x08\x06\0\0\0xxxx",
    'gif' => "GIF89a\x02\0\x03\0\x80\0\0",
    'jpeg' => "\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0\xff\xd9",
    'pdf' => "%PDF-1.4\n",
    'gzip' => "\x1f\x8b\x08\0\0\0\0\0\0\x03",
    'binary' => "\0\1\2\3\4",
];
$finfo = new finfo(FILEINFO_MIME);
foreach ($samples as $name => $sample) {
    echo str_pad($name, 7), $finfo->buffer($sample), "\n";
}
var_dump($finfo->buffer($samples['png'], FILEINFO_NONE));
var_dump(finfo_buffer(finfo_open(), $samples['png']));
$file = tempnam(sys_get_temp_dir(), 'fi');
file_put_contents($file, $samples['gif']);
var_dump(mime_content_type($file), mime_content_type(__DIR__), mime_content_type(fopen($file, 'r')));
unlink($file);
var_dump(finfo_open(FILEINFO_MIME_TYPE)->file('data://text/plain,abc'));
var_dump($finfo->file('/nonexistent'));
?>
--EXPECTF--
empty  application/x-empty; charset=binary
text   text/plain; charset=us-ascii
utf8   text/plain; charset=utf-8
php    text/x-php; charset=us-ascii
html   text/html; charset=us-ascii
xml    text/xml; charset=us-ascii
svg    image/svg+xml; charset=us-ascii
json   application/json; charset=us-ascii
csv    text/csv; charset=us-ascii
script text/x-shellscript; charset=us-ascii
png    image/png; charset=binary
gif    image/gif; charset=binary
jpeg   image/jpeg; charset=binary
pdf    application/pdf; charset=us-ascii
gzip   application/gzip; charset=binary
binary application/octet-stream; charset=binary
string(25) "image/png; charset=binary"
string(55) "PNG image data, 2 x 3, 8-bit/color RGBA, non-interlaced"
string(9) "image/gif"
string(9) "directory"
string(9) "image/gif"
string(10) "text/plain"

Warning: finfo::file(): Failed to open stream: No such file or directory in %s on line %d
bool(false)
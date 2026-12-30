--TEST--
exif: tags, comment and thumbnail of a small JPEG
--EXTENSIONS--
exif
--FILE--
<?php
// A TIFF block with a camera's name and a comment in IFD0.
$make = "Maker\0\0\0";
$tiff = "II*\0" . pack('V', 8) . pack('v', 2)
    . pack('vvVV', 0x010f, 2, 6, 38)
    . pack('vvVV', 0x0112, 3, 1, 6)
    . pack('V', 0) . $make;
$app1 = "Exif\0\0" . $tiff;
$jpeg = "\xff\xd8\xff\xe1" . pack('n', strlen($app1) + 2) . $app1
    . "\xff\xfe" . pack('n', 7) . "hello\xff\xda\0\x02\xff\xd9";
$file = __DIR__ . '/ext_exif.jpg';
file_put_contents($file, $jpeg);

$data = exif_read_data($file);
echo $data['FileName'], ' ', $data['MimeType'], ' ', $data['SectionsFound'], "\n";
var_dump($data['Make'], $data['Orientation'], $data['COMMENT']);
var_dump(exif_read_data(fopen($file, 'rb'), 'GPS'));
var_dump(exif_thumbnail($file), exif_imagetype($file) === IMAGETYPE_JPEG);
var_dump(exif_tagname(0x010f), exif_tagname(1234567));
var_dump(ini_set('exif.encode_unicode', 'nonsense'));
var_dump(exif_read_data(__FILE__));
var_dump(extension_loaded('exif'));
unlink($file);
?>
--EXPECTF--
ext_exif.jpg image/jpeg ANY_TAG, IFD0, COMMENT
string(5) "Maker"
int(6)
array(1) {
  [0]=>
  string(5) "hello"
}
bool(false)
bool(false)
bool(true)
string(4) "Make"
bool(false)

Warning: ini_set(): INI setting contains invalid encoding "nonsense" in %s on line %d

Warning: ini_set(): Illegal encoding ignored: 'nonsense' in %s on line %d
bool(false)

Warning: exif_read_data(): File not supported in %s on line %d
bool(false)
bool(true)

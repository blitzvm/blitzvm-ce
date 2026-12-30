--TEST--
open_basedir and NUL bytes: the XML loaders and writers refuse a file outside
--SKIPIF--
<?php if (!extension_loaded('dom') || !extension_loaded('simplexml') || !extension_loaded('xmlreader')) die("skip extension missing"); ?>
--FILE--
<?php
$base = __DIR__ . '/open_basedir_xml.dir'; $in = "$base/in"; $out = "$base/out";
@mkdir($in, 0777, true); @mkdir($out);
file_put_contents("$out/secret.xml", '<root>secret</root>');
file_put_contents("$in/entity.xml", '<!DOCTYPE r [<!ENTITY e SYSTEM "../out/secret.xml">]><r>&e;</r>');
chdir($in);
ini_set('open_basedir', $in);
set_error_handler(function () { return true; });
function t(string $label, callable $f): void {
    try { $v = (string) $f(); } catch (Throwable $e) { $v = 'thrown'; }
    echo $label, ': ', str_contains($v, 'secret') ? 'READ' : 'refused', "\n";
}
foreach (['../out/secret.xml', 'file://' . $out . '/secret.xml', '../out/secret.xml%00', "../in/x\0../out/secret.xml"] as $i => $path) {
    echo "path $i\n";
    t('load', function () use ($path) { $d = new DOMDocument; return $d->load($path) ? $d->saveXML() : ''; });
    t('loadHTMLFile', function () use ($path) { $d = new DOMDocument; return $d->loadHTMLFile($path) ? $d->saveXML() : ''; });
    t('createFromFile', fn() => Dom\XMLDocument::createFromFile($path)->saveXml());
    t('html createFromFile', fn() => Dom\HTMLDocument::createFromFile($path)->saveHtml());
    t('simplexml_load_file', function () use ($path) { $s = simplexml_load_file($path); return $s ? $s->asXML() : ''; });
    t('SimpleXMLElement', fn() => (new SimpleXMLElement($path, 0, true))->asXML());
    t('XMLReader', function () use ($path) { $r = new XMLReader; return $r->open($path) && $r->read() ? $r->readString() : ''; });
}
t('entity', function () { $d = new DOMDocument; return $d->load('entity.xml', LIBXML_NOENT) ? $d->saveXML($d->documentElement) : ''; });
t('Dom entity', fn() => Dom\XMLDocument::createFromFile('entity.xml', LIBXML_NOENT)->documentElement->textContent);
$s = simplexml_load_string('<a/>');
var_dump((bool) $s->asXML('../out/new.xml'));
var_dump((bool) Dom\XMLDocument::createFromString('<a/>')->saveXmlFile('../out/new2.xml'));
var_dump((bool) simplexml_import_dom(Dom\XMLDocument::createFromString('<a/>'))->asXML('../out/new3.xml'));
?>
--CLEAN--
<?php
$base = __DIR__ . '/open_basedir_xml.dir';
@unlink("$base/out/secret.xml"); @unlink("$base/in/entity.xml");
@rmdir("$base/in"); @rmdir("$base/out"); @rmdir($base);
?>
--EXPECT--
path 0
load: refused
loadHTMLFile: refused
createFromFile: refused
html createFromFile: refused
simplexml_load_file: refused
SimpleXMLElement: refused
XMLReader: refused
path 1
load: refused
loadHTMLFile: refused
createFromFile: refused
html createFromFile: refused
simplexml_load_file: refused
SimpleXMLElement: refused
XMLReader: refused
path 2
load: refused
loadHTMLFile: refused
createFromFile: refused
html createFromFile: refused
simplexml_load_file: refused
SimpleXMLElement: refused
XMLReader: refused
path 3
load: refused
loadHTMLFile: refused
createFromFile: refused
html createFromFile: refused
simplexml_load_file: refused
SimpleXMLElement: refused
XMLReader: refused
entity: refused
Dom entity: refused
bool(false)
bool(false)
bool(false)

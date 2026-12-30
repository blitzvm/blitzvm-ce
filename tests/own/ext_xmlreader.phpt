--TEST--
xmlreader: walking a document, its attributes, expand() and the read-only properties
--EXTENSIONS--
xmlreader
--FILE--
<?php
$reader = new XMLReader;
var_dump($reader->XML('<list><item id="1">a</item><item id="2"/></list>'));
while ($reader->read()) {
    echo $reader->depth, " ", $reader->nodeType, " ", $reader->name, " ", $reader->getAttribute("id") ?? "-", " ", $reader->value, "\n";
}
$reader = XMLReader::XML('<list><item id="1">a</item><item id="2"/></list>');
$reader->read();
$reader->read();
echo $reader->readOuterXml(), "\n", $reader->expand()->textContent, "\n";
var_dump($reader->next("item"), $reader->moveToFirstAttribute(), $reader->value);
try {
    $reader->name = "x";
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
bool(true)
0 1 list - 
1 1 item 1 
2 3 #text - a
1 15 item 1 
1 1 item 2 
0 15 list - 
<item id="1">a</item>
a
bool(true)
bool(true)
string(1) "2"
Cannot modify readonly property XMLReader::$name

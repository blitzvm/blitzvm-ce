--TEST--
A node keeps its object after its tree is adopted by another document
--EXTENSIONS--
dom
--FILE--
<?php
$from = Dom\XMLDocument::createFromString('<r><a><b><c/></b></a></r>');
$to = Dom\XMLDocument::createFromString('<r/>');
$a = $from->documentElement->firstChild;
$held = $a->firstChild->firstChild;
$list = $a->firstChild->childNodes;
var_dump($list->item(0) === $held);
$to->documentElement->appendChild($to->adoptNode($a));
var_dump($a->firstChild->firstChild === $held);
var_dump($list->item(0) === $held);
var_dump($held->ownerDocument === $to);
?>
--EXPECT--
bool(true)
bool(true)
bool(true)
bool(true)

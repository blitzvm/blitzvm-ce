--TEST--
SimpleXML elements as scalars, arrays and writable trees
--EXTENSIONS--
simplexml
dom
--FILE--
<?php
$x = simplexml_load_string('<r a="5" b="0"><i>1</i><i>2</i><s>hi</s><e/><f>0</f></r>');
var_dump((int)$x->i, (float)$x->i[1], (string)$x->s, (bool)$x->e, (bool)$x->f, $x->i[0] + 3, $x['a'] * 2, $x->i[1] == 2, $x->s == "hi", empty($x['b']), empty($x['a']), empty($x->f), isset($x->f), isset($x['z']), count($x->i), count($x));
var_dump(json_encode($x), (array)$x->i, get_object_vars($x), in_array('hi', [$x->s]), intval($x->i), strval($x->s), strlen($x->s));
var_export($x); echo "\n"; print_r($x); var_dump(array_map('strval', iterator_to_array($x, false)));
foreach ($x->attributes() as $k => $v) echo "$k=$v\n";
$y = clone $x; $y->s = "changed"; echo $x->s, $y->s, "\n";
$x->i[0] += 10; $x->n['k'] = 'v'; $x['a'] .= "z"; $x->addChild('q', 'a &amp; b'); echo $x->asXML();
var_dump(extension_loaded('simplexml'), extension_loaded('SimpleXML'));
$d = dom_import_simplexml($x); echo $d->nodeName, "\n"; echo simplexml_import_dom($d)->s, "\n";
--EXPECTF--
int(1)
float(2)
string(2) "hi"
bool(true)
bool(true)
int(4)
int(10)
bool(true)
bool(true)
bool(true)
bool(false)
bool(true)
bool(true)
bool(false)
int(2)
int(5)
string(71) "{"@attributes":{"a":"5","b":"0"},"i":["1","2"],"s":"hi","e":{},"f":"0"}"
array(2) {
  [0]=>
  string(1) "1"
  [1]=>
  string(1) "2"
}
array(5) {
  ["@attributes"]=>
  array(2) {
    ["a"]=>
    string(1) "5"
    ["b"]=>
    string(1) "0"
  }
  ["i"]=>
  array(2) {
    [0]=>
    string(1) "1"
    [1]=>
    string(1) "2"
  }
  ["s"]=>
  string(2) "hi"
  ["e"]=>
  object(SimpleXMLElement)#3 (0) {
  }
  ["f"]=>
  string(1) "0"
}
bool(true)
int(1)
string(2) "hi"
int(2)
\SimpleXMLElement::__set_state(array(
   '@attributes' => 
  array (
    'a' => '5',
    'b' => '0',
  ),
   'i' => 
  array (
    0 => '1',
    1 => '2',
  ),
   's' => 'hi',
   'e' => 
  \SimpleXMLElement::__set_state(array(
  )),
   'f' => '0',
))
SimpleXMLElement Object
(
    [@attributes] => Array
        (
            [a] => 5
            [b] => 0
        )

    [i] => Array
        (
            [0] => 1
            [1] => 2
        )

    [s] => hi
    [e] => SimpleXMLElement Object
        (
        )

    [f] => 0
)
array(5) {
  [0]=>
  string(1) "1"
  [1]=>
  string(1) "2"
  [2]=>
  string(2) "hi"
  [3]=>
  string(0) ""
  [4]=>
  string(1) "0"
}
a=5
b=0
hichanged
<?xml version="1.0"?>
<r a="5z" b="0"><i>11</i><i>2</i><s>hi</s><e/><f>0</f><n k="v"/><q>a &amp; b</q></r>
bool(true)
bool(true)
r
hi

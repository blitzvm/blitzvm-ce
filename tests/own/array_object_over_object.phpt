--TEST--
ArrayObject over an object walks and counts its properties as they are
--FILE--
<?php
$p = new class { public $a = 1; protected $b = 2; private $c = 3; public int $u; public $d = 4; };
$o = @new ArrayObject($p);
var_dump(count($o));
foreach ($o as $k => $v) {
    echo "$k=$v\n";
    if ($k === 'a') {
        $o['e'] = 5;
        unset($o['d']);
    }
}
$s = new stdClass;
foreach (range(1, 20) as $n) {
    $s->{"p$n"} = $n;
}
$o = @new ArrayIterator($s);
foreach ($o as $k => $v) {
    echo $k, ' ';
    unset($s->$k);
}
echo "\n", count($o), "\n";
?>
--EXPECT--
int(2)
a=1
e=5
p1 p3 p5 p7 p9 p11 p13 p15 p17 p19 
10

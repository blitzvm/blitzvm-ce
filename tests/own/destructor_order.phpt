--TEST--
When destructors run
--FILE--
<?php
class D { function __construct(public string $n) { echo "+$this->n "; } function __destruct() { echo "-$this->n "; } }
echo "# d01\n";
function f0() { $a = new D("a"); $b = new D("b"); echo "body "; } f0(); echo "after\n";
echo "# d02\n";
function f1() { $a = new D("a"); return 1; } echo f1(), " after\n"; new D("tmp"); echo "x\n";
echo "# d04\n";
$x = [new D("e1"), new D("e2")]; unset($x); echo "|\n"; $y = [new D("f1"), [new D("f2")]]; $y = null; echo "|\n";
echo "# d05\n";
$a = new D("outer"); $a->child = new D("inner"); unset($a); echo "|\n";
echo "# d09\n";
function g() { $a = new D("g"); try { throw new Exception("x"); } finally { echo "finally "; } } try { g(); } catch (Exception $e) { echo "caught "; } echo "|\n"; unset($e); echo "done\n";
echo "# d10\n";
function gen() { $a = new D("gen"); try { yield 1; yield 2; } finally { echo "fin "; } } $g = gen(); $g->current(); unset($g); echo "|\n";
echo "# d12\n";
$f = function() { $x = new D("cap"); return fn() => $x->n; }; $c = $f(); echo $c(), " "; unset($c); echo "|\n";
echo "# d18\n";
function take($o) { echo "in "; } take(new D("arg")); echo "| "; echo (new D("prop"))->n, " |\n";
echo "# d19\n";
foreach ([1,2,3] as $i) { $o = new D("i$i"); } echo "|\n";
echo "# d23\n";
function f9() { $a = [new D("v1"), new D("v2")]; foreach ($a as $v) { echo "loop "; break; } echo "| "; } f9(); echo "\n";
--EXPECTF--
# d01
+a +b body -a -b after
# d02
+a -a 1 after
+tmp -tmp x
# d04
+e1 +e2 -e1 -e2 |
+f1 +f2 -f1 -f2 |
# d05
+outer +inner 
Deprecated: Creation of dynamic property D::$child is deprecated in %s on line 10
-outer -inner |
# d09
+g finally -g caught |
done
# d10
+gen fin -gen |
# d12
+cap cap -cap |
# d18
+arg in -arg | +prop -prop prop |
# d19
+i1 +i2 -i1 +i3 -i2 |
# d23
+v1 +v2 loop | -v2 -v1 
-i3 

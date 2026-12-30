--TEST--
No object number is given twice while the last destructors run
--FILE--
<?php
class B {}
class A
{
    public $self;

    function __destruct()
    {
        for ($i = 0; $i < 3; $i++) {
            var_dump(new B);
        }
    }
}
$a = new A;
$a->self = $a;
?>
--EXPECT--
object(B)#2 (0) {
}
object(B)#3 (0) {
}
object(B)#4 (0) {
}

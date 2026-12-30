--TEST--
iterable as a member of a union is Traversable|array when signatures are compared
--FILE--
<?php
class Finder implements IteratorAggregate
{
    public function getIterator(): Iterator
    {
        return new ArrayIterator([]);
    }
}
abstract class Extractor
{
    abstract public function all(): iterable;
    abstract public function take(iterable $from): void;
}
class AstExtractor extends Extractor
{
    public function all(): iterable|Finder
    {
        return new Finder();
    }

    public function take(iterable|string $from): void
    {
    }
}
var_dump((new AstExtractor())->all());
?>
--EXPECTF--
object(Finder)#%d (0) {
}

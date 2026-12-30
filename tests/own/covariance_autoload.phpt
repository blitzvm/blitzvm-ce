--TEST--
A return type check loads the classes it needs
--FILE--
<?php
spl_autoload_register(function ($name) {
    echo "load $name\n";
    if ($name === 'Items') {
        eval('class Items implements Iterator {
            public function current(): mixed { return null; }
            public function key(): mixed { return null; }
            public function next(): void {}
            public function rewind(): void {}
            public function valid(): bool { return false; }
        }');
    }
});
eval('class Set_ implements IteratorAggregate { public function getIterator(): Items { return new Items; } }');
echo get_class((new Set_)->getIterator()), "\n";
?>
--EXPECT--
load Items
Items

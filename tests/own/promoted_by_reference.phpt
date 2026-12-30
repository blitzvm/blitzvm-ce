--TEST--
A constructor property promoted by reference is the argument itself
--FILE--
<?php
class Log {
    public function __construct(private array &$lines) {}
    public function add(string $line): void { $this->lines[] = $line; }
}
$lines = [];
(new Log($lines))->add('a');
echo implode(' ', $lines), "\n";
--EXPECT--
a

<?php
// EmptyIterator and RecursiveTreeIterator (ext/spl/spl_iterators.c).

class EmptyIterator implements Iterator {
    public function current(): never { throw new BadMethodCallException('Accessing the value of an EmptyIterator'); }
    public function key(): never { throw new BadMethodCallException('Accessing the key of an EmptyIterator'); }
    public function next(): void {}
    public function rewind(): void {}
    public function valid(): false { return false; }
}

// Draws the structure in front of each element. The levels are wrapped in
// RecursiveCachingIterator so that it is known whether a sibling follows.
class RecursiveTreeIterator extends RecursiveIteratorIterator {
    public const BYPASS_CURRENT = 4;
    public const BYPASS_KEY = 8;
    public const PREFIX_LEFT = 0;
    public const PREFIX_MID_HAS_NEXT = 1;
    public const PREFIX_MID_LAST = 2;
    public const PREFIX_END_HAS_NEXT = 3;
    public const PREFIX_END_LAST = 4;
    public const PREFIX_RIGHT = 5;

    private $prefix = ['', '| ', '  ', '|-', '\\-', ''];
    private $postfix = '';
    private $treeFlags = self::BYPASS_KEY;

    public function __construct($iterator, int $flags = self::BYPASS_KEY, int $cachingIteratorFlags = CachingIterator::CATCH_GET_CHILD, int $mode = self::SELF_FIRST) {
        if (is_array($iterator)) {
            $iterator = new RecursiveArrayIterator($iterator);
        } elseif ($iterator instanceof IteratorAggregate) {
            $iterator = $iterator->getIterator();
        }
        $this->treeFlags = $flags;
        parent::__construct(new RecursiveCachingIterator($iterator, $cachingIteratorFlags), $mode);
    }

    public function setPrefixPart(int $part, string $value): void {
        if ($part < 0 || $part > 5) {
            throw new ValueError('RecursiveTreeIterator::setPrefixPart(): Argument #1 ($part) must be a RecursiveTreeIterator::PREFIX_* constant');
        }
        $this->prefix[$part] = $value;
    }

    public function setPostfix(string $postfix): void { $this->postfix = $postfix; }
    public function getPostfix(): string { return $this->postfix; }

    public function getPrefix(): string {
        $text = $this->prefix[self::PREFIX_LEFT];
        $depth = $this->getDepth();
        for ($level = 0; $level < $depth; $level++) {
            $text .= $this->prefix[$this->getSubIterator($level)->hasNext() ? self::PREFIX_MID_HAS_NEXT : self::PREFIX_MID_LAST];
        }
        $text .= $this->prefix[$this->getSubIterator($depth)->hasNext() ? self::PREFIX_END_HAS_NEXT : self::PREFIX_END_LAST];
        return $text . $this->prefix[self::PREFIX_RIGHT];
    }

    public function getEntry(): string {
        $current = parent::current();
        return is_array($current) ? 'Array' : (string) $current;
    }

    public function current(): mixed {
        if ($this->treeFlags & self::BYPASS_CURRENT) {
            return parent::current();
        }
        if (!$this->valid()) {
            return null;
        }
        return $this->getPrefix() . $this->getEntry() . $this->postfix;
    }

    public function key(): mixed {
        $key = parent::key();
        if ($this->treeFlags & self::BYPASS_KEY) {
            return $key;
        }
        return $this->getPrefix() . $key . $this->postfix;
    }
}

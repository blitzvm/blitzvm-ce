<?php
// SplDoublyLinkedList, SplQueue, SplStack (ext/spl/spl_dllist.c).

class SplDoublyLinkedList implements Iterator, Countable, ArrayAccess, Serializable {
    public const IT_MODE_LIFO = 2;
    public const IT_MODE_FIFO = 0;
    public const IT_MODE_DELETE = 1;
    public const IT_MODE_KEEP = 0;

    // The elements and the walks over them are native (linked_list.rs).
    // SplStack and SplQueue have the direction frozen (bit 4).
    protected $__flags = 0;

    public function push(mixed $value): void { __spl_dll_push($this, $value, false); }
    public function unshift(mixed $value): void { __spl_dll_push($this, $value, true); }

    public function pop(): mixed {
        if (!__spl_dll_count($this)) {
            throw new RuntimeException("Can't pop from an empty datastructure");
        }
        return __spl_dll_pop($this, false);
    }

    public function shift(): mixed {
        if (!__spl_dll_count($this)) {
            throw new RuntimeException("Can't shift from an empty datastructure");
        }
        return __spl_dll_pop($this, true);
    }

    public function top(): mixed {
        if (!__spl_dll_count($this)) {
            throw new RuntimeException("Can't peek at an empty datastructure");
        }
        return __spl_dll_end($this, false);
    }

    public function bottom(): mixed {
        if (!__spl_dll_count($this)) {
            throw new RuntimeException("Can't peek at an empty datastructure");
        }
        return __spl_dll_end($this, true);
    }

    public function add(int $index, mixed $value): void {
        if ($index < 0 || $index > __spl_dll_count($this)) {
            throw new OutOfRangeException('SplDoublyLinkedList::add(): Argument #1 ($index) is out of range');
        }
        __spl_dll_add($this, $index, $this->__flags, $value);
    }

    public function count(): int { return __spl_dll_count($this); }
    // Asks a subclass that counts for itself.
    public function isEmpty(): bool { return count($this) === 0; }

    public function setIteratorMode(int $mode): int {
        if (($this->__flags & 4) && ($this->__flags & 2) !== ($mode & 2)) {
            throw new RuntimeException("Iterators' LIFO/FIFO modes for SplStack/SplQueue objects are frozen");
        }
        $this->__flags = ($mode & 3) | ($this->__flags & 4);
        return $this->__flags;
    }

    public function getIteratorMode(): int { return $this->__flags; }

    public function offsetExists($index): bool {
        $index = __spl_dll_index($index, 'offsetExists', 'int');
        return $index >= 0 && $index < __spl_dll_count($this);
    }

    // Offsets count from the tail in a LIFO list.
    public function offsetGet($index): mixed {
        return __spl_dll_get($this, $this->__offset($index, 'offsetGet'), $this->__flags);
    }

    public function offsetSet($index, mixed $value): void {
        if ($index === null) {
            __spl_dll_push($this, $value, false);
        } else {
            __spl_dll_set($this, $this->__offset($index, 'offsetSet', '?int'), $this->__flags, $value);
        }
    }

    public function offsetUnset($index): void {
        __spl_dll_unset($this, $this->__offset($index, 'offsetUnset'), $this->__flags);
    }

    private function __offset(mixed $index, string $method, string $type = 'int'): int {
        $index = __spl_dll_index($index, $method, $type);
        if ($index < 0 || $index >= __spl_dll_count($this)) {
            throw new OutOfRangeException("SplDoublyLinkedList::$method(): Argument #1 (\$index) is out of range");
        }
        return $index;
    }

    // What foreach walks while a subclass keeps the methods of Iterator: a
    // place of its own in the list (spl_dllist_get_iterator).
    private function __walk(): Generator {
        $mode = $this->__flags;
        $walk = __spl_dll_walk($this);
        try {
            __spl_dll_rewind($this, $walk, $mode);
            while (__spl_dll_linked($this, $walk)) {
                yield __spl_dll_key($this, $walk) => __spl_dll_current($this, $walk);
                __spl_dll_move($this, $walk, $mode);
            }
        } finally {
            __spl_dll_done($this, $walk);
        }
    }

    public function rewind(): void { __spl_dll_rewind($this, 0, $this->__flags); }
    public function valid(): bool { return __spl_dll_valid($this, 0); }
    public function current(): mixed { return __spl_dll_current($this, 0); }
    public function key(): int { return __spl_dll_key($this, 0); }
    public function prev(): void { __spl_dll_move($this, 0, $this->__flags ^ 2); }
    public function next(): void { __spl_dll_move($this, 0, $this->__flags); }

    // One numbering for the flags and every element, so that r: and R: reach
    // across them.
    public function serialize(): string {
        return __spl_numbered_write(fn(): string => $this->__serialized());
    }

    private function __serialized(): string {
        $text = serialize($this->__flags);
        // The list as it is while the values are serialized: the next element
        // is found before, and the walk ends if that one is then removed.
        $walk = __spl_dll_walk($this);
        try {
            __spl_dll_rewind($this, $walk, 0);
            while (__spl_dll_linked($this, $walk)) {
                $value = __spl_dll_current($this, $walk);
                __spl_dll_move($this, $walk, 0);
                $text .= ':' . serialize($value);
            }
        } finally {
            __spl_dll_done($this, $walk);
        }
        return $text;
    }

    public function unserialize(string $data): void {
        if ($data === '') {
            return;
        }
        $at = __METHOD__ . '()';
        while (__spl_dll_count($this)) {
            __spl_dll_pop($this, false);
        }
        // The elements may refer to the flags and to each other.
        [$valid, $offset] = __spl_numbered_read(fn(): array => $this->__read($data, $at));
        // What follows a NUL byte is not looked at.
        if (!$valid || ($data[$offset] ?? "\0") !== "\0") {
            $length = strlen($data);
            throw new UnexpectedValueException("Error at offset $offset of $length bytes");
        }
    }

    // As `PHP_METHOD(SplDoublyLinkedList, unserialize)`: the flags, then each
    // element after a colon. Gives whether all of them read, and where it got.
    private function __read(string $data, string $at): array {
        $offset = 0;
        $valid = __spl_unserialize_next($data, $offset, $flags, $at) && is_int($flags);
        if ($valid) {
            $this->__flags = $flags;
        }
        while ($valid && ($data[$offset] ?? '') === ':') {
            $offset++;
            $valid = __spl_unserialize_next($data, $offset, $value, $at);
            if ($valid) {
                __spl_dll_push($this, $value, false);
            }
        }
        return [$valid, $offset];
    }

    public function __serialize(): array {
        return [$this->__flags, __spl_dll_values($this), __spl_debug($this, 'SplDoublyLinkedList', ['__flags'], [])];
    }

    public function __unserialize(array $data): void {
        if (!isset($data[0], $data[1], $data[2]) || !is_int($data[0]) || !is_array($data[1]) || !is_array($data[2])) {
            throw new UnexpectedValueException('Incomplete or ill-typed serialization data');
        }
        $this->__flags = $data[0];
        foreach ($data[1] as $value) {
            __spl_dll_push($this, $value, false);
        }
        __spl_load_properties($this, $data[2]);
    }

    public function __debugInfo(): array {
        return __spl_debug($this, 'SplDoublyLinkedList', ['__flags'],
            ['flags' => $this->__flags, 'dllist' => __spl_dll_values($this)]);
    }
}

class SplQueue extends SplDoublyLinkedList {
    protected $__flags = 4;
    // Other names for push() and shift(), whatever a subclass makes of those.
    public function enqueue(mixed $value): void { __spl_dll_push($this, $value, false); }
    public function dequeue(): mixed {
        if (!__spl_dll_count($this)) {
            throw new RuntimeException("Can't shift from an empty datastructure");
        }
        return __spl_dll_pop($this, true);
    }
}

class SplStack extends SplDoublyLinkedList {
    protected $__flags = 6;
}

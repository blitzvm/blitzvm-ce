<?php
// SplObjectStorage (ext/spl/spl_observer.c; BSD-3-Clause, The PHP Group and
// Contributors).

/** Attaches the objects of a `SplObjectStorage::unserialize` payload, as
 *  `PHP_METHOD(SplObjectStorage, unserialize)` reads it: the members, or the
 *  offset where it is wrong. */
function __spl_read_storage(SplObjectStorage $storage, string $data, string $at): array|int {
    return __spl_numbered('__spl_read_storage_parts', [$storage, $data, $at]);
}

function __spl_read_storage_parts(SplObjectStorage $storage, string $data, string $at): array|int {
    if (($data[0] ?? '') !== 'x') {
        return 0;
    }
    if (($data[1] ?? '') !== ':') {
        return 1;
    }
    $offset = 2;
    if (!__spl_unserialize_next($data, $offset, $count, $at) || !is_int($count)) {
        return $offset;
    }
    // Back to the semicolon that ends the count.
    $offset--;
    if ($count < 0) {
        return $offset;
    }
    while ($count-- > 0) {
        if (($data[$offset] ?? '') !== ';') {
            return $offset;
        }
        $offset++;
        if (!in_array($data[$offset] ?? '', ['O', 'C', 'r'], true)) {
            return $offset;
        }
        if (!__spl_unserialize_next($data, $offset, $object, $at)) {
            return $offset;
        }
        $info = null;
        if (($data[$offset] ?? '') === ',') {
            $offset++;
            if (!__spl_unserialize_next($data, $offset, $info, $at)) {
                return $offset;
            }
        }
        if (!is_object($object)) {
            return $offset;
        }
        $storage->offsetSet($object, $info);
    }
    if (($data[$offset] ?? '') !== ';') {
        return $offset;
    }
    $offset++;
    if (($data[$offset] ?? '') !== 'm') {
        return $offset;
    }
    if (($data[$offset + 1] ?? '') !== ':') {
        return $offset + 1;
    }
    $offset += 2;
    if (!__spl_unserialize_next($data, $offset, $members, $at) || !is_array($members)) {
        return $offset;
    }
    return $members;
}

// SplObjectStorage (ext/spl/spl_observer.c): objects with data, looked up by
// getHash(), which a subclass may override.

class SplObjectStorage implements Countable, SeekableIterator, Serializable, ArrayAccess {
    private $storage = [];
    private $index = 0;
    // How many getHash() calls are running (spl_object_storage_get_hash_depth).
    private static int $__hashing = 0;

    public function getHash(object $object): string {
        return sprintf('%016x%016x', spl_object_id($object), 0);
    }

    private function __hash(mixed $object, string $method = '__hash'): string {
        if (!is_object($object)) {
            throw new TypeError("SplObjectStorage::$method(): Argument #1 (\$object) must be of type object, " . get_debug_type($object) . ' given');
        }
        self::$__hashing++;
        try {
            $hash = $this->getHash($object);
        } finally {
            self::$__hashing--;
        }
        if (!is_string($hash)) {
            throw new TypeError(static::class . '::getHash(): Return value must be of type string, ' . get_debug_type($hash) . ' returned');
        }
        return $hash;
    }

    public function offsetExists(mixed $object): bool {
        return isset($this->storage[$this->__hash($object, 'offsetExists')]);
    }

    public function offsetGet(mixed $object): mixed {
        $hash = $this->__hash($object, 'offsetGet');
        if (!isset($this->storage[$hash])) {
            throw new UnexpectedValueException('Object not found');
        }
        return $this->storage[$hash]['inf'];
    }

    private function __checkHashing(): void {
        if (self::$__hashing) {
            throw new Error('Modification of SplObjectStorage during getHash() is prohibited');
        }
    }

    public function offsetSet(mixed $object, mixed $info = null): void {
        $this->__checkHashing();
        $hash = $this->__hash($object, 'offsetSet');
        if (isset($this->storage[$hash])) {
            $this->storage[$hash]['inf'] = $info;
        } else {
            $this->storage[$hash] = ['obj' => $object, 'inf' => $info];
        }
    }

    public function offsetUnset(mixed $object): void {
        $this->__checkHashing();
        unset($this->storage[$this->__hash($object, 'offsetUnset')]);
    }

    #[\Deprecated(since: '8.5', message: 'use method SplObjectStorage::offsetSet() instead')]
    public function attach(object $object, mixed $info = null): void {
        $this->offsetSet($object, $info);
    }

    #[\Deprecated(since: '8.5', message: 'use method SplObjectStorage::offsetUnset() instead')]
    public function detach(object $object): void {
        $this->offsetUnset($object);
    }

    #[\Deprecated(since: '8.5', message: 'use method SplObjectStorage::offsetExists() instead')]
    public function contains(object $object): bool {
        return $this->offsetExists($object);
    }

    public function addAll(SplObjectStorage $storage): int {
        foreach ($storage->storage as $element) {
            $this->offsetSet($element['obj'], $element['inf']);
        }
        return count($this->storage);
    }

    public function removeAll(SplObjectStorage $storage): int {
        foreach ($storage->storage as $element) {
            $this->offsetUnset($element['obj']);
        }
        $this->rewind();
        return count($this->storage);
    }

    public function removeAllExcept(SplObjectStorage $storage): int {
        foreach ($this->storage as $element) {
            if (!$storage->offsetExists($element['obj'])) {
                $this->offsetUnset($element['obj']);
            }
        }
        return count($this->storage);
    }

    public function count(int $mode = COUNT_NORMAL): int {
        if ($mode === COUNT_RECURSIVE) {
            $total = 0;
            foreach ($this->storage as $element) {
                $total += 1 + (is_array($element['inf']) ? count($element['inf'], COUNT_RECURSIVE) : 0);
            }
            return $total;
        }
        return count($this->storage);
    }

    public function rewind(): void {
        reset($this->storage);
        $this->index = 0;
    }

    public function valid(): bool { return key($this->storage) !== null; }
    public function key(): int { return $this->index; }

    public function current(): object {
        if (key($this->storage) === null) {
            throw new RuntimeException('Called current() on invalid iterator');
        }
        return current($this->storage)['obj'];
    }

    public function next(): void {
        next($this->storage);
        $this->index++;
    }

    public function seek(int $offset): void {
        if ($offset < 0 || $offset >= count($this->storage)) {
            throw new OutOfBoundsException("Seek position $offset is out of range");
        }
        $this->rewind();
        while ($this->index < $offset) {
            $this->next();
        }
    }

    public function getInfo(): mixed {
        return $this->valid() ? current($this->storage)['inf'] : null;
    }

    public function setInfo(mixed $info): void {
        if ($this->valid()) {
            $this->storage[key($this->storage)]['inf'] = $info;
        }
    }

    public function serialize(): string {
        $values = [count($this->storage)];
        foreach ($this->storage as $element) {
            $values[] = $element['obj'];
            $values[] = $element['inf'];
        }
        $values[] = [];
        $written = __spl_serialize_each($values);
        $text = 'x:' . $written[0];
        for ($i = 1; $i + 1 < count($written); $i += 2) {
            $text .= $written[$i] . ',' . $written[$i + 1] . ';';
        }
        return $text . 'm:' . $written[$i];
    }

    public function unserialize(string $data): void {
        if ($data === '') {
            return;
        }
        $members = __spl_read_storage($this, $data, __METHOD__ . '()');
        if (is_int($members)) {
            throw new UnexpectedValueException("Error at offset $members of " . strlen($data) . " bytes");
        }
        foreach ($members as $name => $value) {
            $this->{str_replace("\0*\0", '', $name)} = $value;
        }
    }

    public function __serialize(): array {
        $flat = [];
        foreach ($this->storage as $element) {
            $flat[] = $element['obj'];
            $flat[] = $element['inf'];
        }
        return [$flat, __spl_debug($this, 'SplObjectStorage', ['storage', 'index'], [])];
    }

    public function __unserialize(array $data): void {
        if (!isset($data[0], $data[1]) || !is_array($data[0]) || !is_array($data[1])) {
            throw new UnexpectedValueException('Incomplete or ill-typed serialization data');
        }
        if (count($data[0]) % 2 !== 0) {
            throw new UnexpectedValueException('Odd number of elements');
        }
        for ($i = 0; $i < count($data[0]); $i += 2) {
            if (!is_object($data[0][$i])) {
                throw new UnexpectedValueException('Non-object key');
            }
            $this->offsetSet($data[0][$i], $data[0][$i + 1]);
        }
        __spl_load_properties($this, $data[1]);
    }

    public function __debugInfo(): array {
        return __spl_debug($this, 'SplObjectStorage', ['storage', 'index'], ['storage' => array_values($this->storage)]);
    }
}

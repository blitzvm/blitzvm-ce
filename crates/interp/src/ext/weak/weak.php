<?php
// WeakReference and WeakMap. Neither keeps its objects alive. WeakMap is kept
// in plain arrays keyed by object id; an entry whose key has died is dropped
// when the map is next looked at (PHP drops it at once).

final class WeakReference {
    public function __construct() {
        throw new Error('Direct instantiation of WeakReference is not allowed, use WeakReference::create instead');
    }
    public static function create(object $object): WeakReference {}
    public function get(): ?object {}
    public function __debugInfo(): array { return ['object' => $this->get()]; }
    public function __set($name, $value) { throw new Error("Cannot create dynamic property WeakReference::$$name"); }
    public function __serialize(): array { throw new Exception("Serialization of 'WeakReference' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'WeakReference' is not allowed"); }
}

final class WeakMap implements ArrayAccess, Countable, IteratorAggregate {
    // Both are keyed by the object id of the key; the objects themselves are
    // held weakly by the interpreter.
    private array $keys = [];
    private array $values = [];

    public function offsetExists(mixed $object): bool {
        return $this->find($object) !== null && $this->values[spl_object_id($object)] !== null;
    }

    public function &offsetGet(mixed $object): mixed {
        $id = $this->find($object);
        if ($id === null) {
            throw new Error('Object ' . get_class($object) . '#' . spl_object_id($object) . ' not contained in WeakMap');
        }
        return $this->values[$id];
    }

    // Holds the key weakly and notes that this map has an entry for it.
    private function watch(object $key): void {}
    // The living object with this id, if a map has held it.
    private static function held(int $id): ?object {}

    public function offsetSet(mixed $object, mixed $value): void {
        if ($object === null) {
            throw new Error('Cannot append to WeakMap');
        }
        $this->find($object);
        $id = spl_object_id($object);
        $this->keys[$id] = true;
        $this->values[$id] = $value;
        $this->watch($object);
    }

    public function offsetUnset(mixed $object): void {
        $id = $this->find($object);
        if ($id !== null) {
            unset($this->keys[$id], $this->values[$id]);
        }
    }

    public function count(): int {
        $this->prune();
        return count($this->keys);
    }

    public function getIterator(): Iterator {
        foreach (array_keys($this->keys) as $id) {
            $object = isset($this->keys[$id]) ? self::held($id) : null;
            if ($object !== null) {
                yield $object => $this->values[$id];
            }
        }
    }

    public function __clone() {
        foreach ($this->keys as $id => $_) {
            $this->watch(self::held($id));
        }
    }

    public function __debugInfo(): array {
        $this->prune();
        $entries = [];
        foreach ($this->keys as $id => $_) {
            $entries[] = ['key' => self::held($id), 'value' => $this->values[$id]];
        }
        return $entries;
    }

    public function __set($name, $value) { throw new Error("Cannot create dynamic property WeakMap::$$name"); }
    public function __serialize(): array { throw new Exception("Serialization of 'WeakMap' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'WeakMap' is not allowed"); }

    // The id under which $object is stored, or null. Ids are reused, so an
    // entry may belong to a dead object that had the same id.
    private function find(mixed $object): ?int {
        if (!is_object($object)) {
            throw new TypeError('WeakMap key must be an object');
        }
        $id = spl_object_id($object);
        if (!isset($this->keys[$id])) {
            return null;
        }
        if (self::held($id) !== $object) {
            unset($this->keys[$id], $this->values[$id]);
            return null;
        }
        return $id;
    }

    private function prune(): void {
        foreach ($this->keys as $id => $_) {
            if (self::held($id) === null) {
                unset($this->keys[$id], $this->values[$id]);
            }
        }
    }
}

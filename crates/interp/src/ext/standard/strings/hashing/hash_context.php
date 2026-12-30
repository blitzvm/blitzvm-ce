<?php
// The HashContext class. Its state is in private properties that only the
// hash_* functions touch, so that `clone` and hash_copy() copy it for free.

final class HashContext {
    private string $algo = '';
    private ?string $data = null;
    private string $key = '';
    private mixed $seed = null;

    private function __construct() {}
    public function __clone() {
        if ($this->data === null) {
            throw new ValueError('Cannot clone a finalized HashContext');
        }
    }
    public function __debugInfo(): array { return ['algo' => $this->algo]; }
    public function __serialize(): array {
        if ($this->key !== '') {
            throw new Exception('HashContext with HASH_HMAC option cannot be serialized');
        }
        throw new Exception('HashContext for algorithm "' . $this->algo . '" cannot be serialized');
    }
    public function __unserialize(array $data): void {
        throw new Exception('HashContext::__unserialize called on initialized object');
    }
}

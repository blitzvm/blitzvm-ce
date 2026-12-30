<?php
// The objects of the enchant extension. Their contents live in Rust; one made
// by `new` holds nothing, and the functions refuse it.

final class EnchantBroker {
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class EnchantBroker'); }
    public function __serialize(): array { throw new Exception("Serialization of 'EnchantBroker' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'EnchantBroker' is not allowed"); }
}

final class EnchantDictionary {
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class EnchantDictionary'); }
    public function __serialize(): array { throw new Exception("Serialization of 'EnchantDictionary' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'EnchantDictionary' is not allowed"); }
}

<?php

namespace FFI {
    class Exception extends \Error {}

    final class ParserException extends Exception {}

    final class CData implements \ArrayAccess, \Countable, \IteratorAggregate
    {
        public function __serialize(): array { throw new \Exception("Serialization of 'FFI\\CData' is not allowed"); }
        public function __unserialize(array $data): void { throw new \Exception("Unserialization of 'FFI\\CData' is not allowed"); }
        public function __get(string $name): mixed { return \__ffi_read($this, $name); }
        public function __set(string $name, mixed $value): void { \__ffi_write($this, $name, $value); }
        public function __isset(string $name): bool { return \__ffi_read($this, $name) !== null; }
        public function __unset(string $name): void { throw new Exception('Cannot unset properties of FFI\\CData'); }
        public function offsetExists(mixed $offset): bool { return \__ffi_dim_read($this, $offset) !== null; }
        public function offsetGet(mixed $offset): mixed { return \__ffi_dim_read($this, $offset); }
        public function offsetSet(mixed $offset, mixed $value): void { \__ffi_dim_write($this, $offset, $value); }
        public function offsetUnset(mixed $offset): void { throw new Exception('Cannot unset offsets of FFI\\CData'); }
        public function count(): int { return \__ffi_count($this); }
        public function getIterator(): \Iterator
        {
            for ($i = 0, $n = \__ffi_iterable($this); $i < $n; $i++) {
                yield $i => $this[$i];
            }
        }
        public function __invoke(mixed ...$args): mixed { return \__ffi_invoke($this, $args); }
        public function __toString(): string { return \__ffi_to_string($this); }
        public function __debugInfo(): array { return \__ffi_debug($this); }
    }

    final class CType
    {
        public const int TYPE_VOID = 0;
        public const int TYPE_FLOAT = 1;
        public const int TYPE_DOUBLE = 2;
        public const int TYPE_LONGDOUBLE = 3;
        public const int TYPE_UINT8 = 4;
        public const int TYPE_SINT8 = 5;
        public const int TYPE_UINT16 = 6;
        public const int TYPE_SINT16 = 7;
        public const int TYPE_UINT32 = 8;
        public const int TYPE_SINT32 = 9;
        public const int TYPE_UINT64 = 10;
        public const int TYPE_SINT64 = 11;
        public const int TYPE_ENUM = 12;
        public const int TYPE_BOOL = 13;
        public const int TYPE_CHAR = 14;
        public const int TYPE_POINTER = 15;
        public const int TYPE_FUNC = 16;
        public const int TYPE_ARRAY = 17;
        public const int TYPE_STRUCT = 18;

        public const int ATTR_CONST = 1;
        public const int ATTR_INCOMPLETE_TAG = 2;
        public const int ATTR_VARIADIC = 4;
        public const int ATTR_INCOMPLETE_ARRAY = 8;
        public const int ATTR_VLA = 16;
        public const int ATTR_UNION = 32;
        public const int ATTR_PACKED = 64;
        public const int ATTR_MS_STRUCT = 128;
        public const int ATTR_GCC_STRUCT = 256;

        public const int ABI_DEFAULT = 0;
        public const int ABI_CDECL = 1;
        public const int ABI_FASTCALL = 2;
        public const int ABI_THISCALL = 3;
        public const int ABI_STDCALL = 4;
        public const int ABI_PASCAL = 5;
        public const int ABI_REGISTER = 6;
        public const int ABI_MS = 7;
        public const int ABI_SYSV = 8;
        public const int ABI_VECTORCALL = 9;

        public function __serialize(): array { throw new \Exception("Serialization of 'FFI\\CType' is not allowed"); }
        public function __unserialize(array $data): void { throw new \Exception("Unserialization of 'FFI\\CType' is not allowed"); }

        public function getName(): string { return \__ffi_ctype($this, 'getName', null); }
        public function getKind(): int { return \__ffi_ctype($this, 'getKind', null); }
        public function getSize(): int { return \__ffi_ctype($this, 'getSize', null); }
        public function getAlignment(): int { return \__ffi_ctype($this, 'getAlignment', null); }
        public function getAttributes(): int { return \__ffi_ctype($this, 'getAttributes', null); }
        public function getEnumKind(): int { return \__ffi_ctype($this, 'getEnumKind', null); }
        public function getArrayElementType(): CType { return \__ffi_ctype($this, 'getArrayElementType', null); }
        public function getArrayLength(): int { return \__ffi_ctype($this, 'getArrayLength', null); }
        public function getPointerType(): CType { return \__ffi_ctype($this, 'getPointerType', null); }
        public function getStructFieldNames(): array { return \__ffi_ctype($this, 'getStructFieldNames', null); }
        public function getStructFieldOffset(string $name): int { return \__ffi_ctype($this, 'getStructFieldOffset', $name); }
        public function getStructFieldType(string $name): CType { return \__ffi_ctype($this, 'getStructFieldType', $name); }
        public function getFuncABI(): int { return \__ffi_ctype($this, 'getFuncABI', null); }
        public function getFuncReturnType(): CType { return \__ffi_ctype($this, 'getFuncReturnType', null); }
        public function getFuncParameterCount(): int { return \__ffi_ctype($this, 'getFuncParameterCount', null); }
        public function getFuncParameterType(int $index): CType { return \__ffi_ctype($this, 'getFuncParameterType', $index); }
    }
}

namespace {
    // `new`, `cast` and `type` are left to __call and __callStatic, which
    // tell an instance from the class.
    final class FFI
    {
        public const int __BIGGEST_ALIGNMENT__ = 16;

        public function __serialize(): array { throw new Exception("Serialization of 'FFI' is not allowed"); }
        public function __unserialize(array $data): void { throw new Exception("Unserialization of 'FFI' is not allowed"); }

        public static function cdef(string $code = "", ?string $lib = null): FFI { return __ffi_cdef($code, $lib); }
        public static function load(string $filename): ?FFI { return __ffi_load($filename); }
        public static function scope(string $name): FFI { return __ffi_scope($name); }
        public static function free(FFI\CData $ptr): void { __ffi_free($ptr); }
        public static function typeof(FFI\CData $ptr): FFI\CType { return __ffi_typeof($ptr); }
        public static function arrayType(FFI\CType $type, array $dimensions): FFI\CType { return __ffi_array_type($type, $dimensions); }
        public static function addr(FFI\CData $ptr): FFI\CData { return __ffi_addr($ptr); }
        public static function sizeof(FFI\CData|FFI\CType $ptr): int { return __ffi_sizeof($ptr); }
        public static function alignof(FFI\CData|FFI\CType $ptr): int { return __ffi_alignof($ptr); }
        public static function memcpy(FFI\CData $to, $from, int $size): void { __ffi_memcpy($to, $from, $size); }
        public static function memcmp($ptr1, $ptr2, int $size): int { return __ffi_memcmp($ptr1, $ptr2, $size); }
        public static function memset(FFI\CData $ptr, int $value, int $size): void { __ffi_memset($ptr, $value, $size); }
        public static function string(FFI\CData $ptr, ?int $size = null): string { return __ffi_string($ptr, $size); }
        public static function isNull(FFI\CData $ptr): bool { return __ffi_is_null($ptr); }

        public function __call(string $name, array $args): mixed { return __ffi_call($this, $name, $args); }
        public static function __callStatic(string $name, array $args): mixed { return __ffi_call(null, $name, $args); }
        public function __get(string $name): mixed { return __ffi_variable($this, $name); }
        public function __set(string $name, mixed $value): void { __ffi_set_variable($this, $name, $value); }
    }
}

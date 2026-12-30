<?php
// The classes and functions of the zend_test extension that need nothing of
// the interpreter. Declarations follow php-src ext/zend_test/test.stub.php,
// object_handlers.stub.php and test.c.

namespace {
    #[\Deprecated]
    const ZEND_TEST_DEPRECATED = 42;
    const ZEND_CONSTANT_A = "global";
    #[\Deprecated(message: "use something else", since: "version 1.5")]
    const ZEND_TEST_ATTRIBUTED_CONSTANT = 42;

    interface _ZendTestInterface
    {
        /** @genstubs-expose-comment-block
         * "Lorem ipsum"
         * @see https://www.php.net
         * @since 8.2
         */
        public const DUMMY = 0;
    }

    trait _ZendTestTraitForInternalClass
    {
        public const ZEND_TRAIT_CONST = 123;

        public int $traitProp = 456;

        public function traitMethod(): int { return 123; }
    }

    trait _ZendTestTraitForInternalClass2
    {
        public const ZEND_TRAIT_CONST2 = 321;

        public static int $staticTraitProp = 999;

        public function traitMethod2(): int { return 456; }
    }

    class _ZendTestClassWithTraits
    {
        use _ZendTestTraitForInternalClass;
        use _ZendTestTraitForInternalClass2;
    }

    class _ZendTestClass implements _ZendTestInterface
    {
        public const mixed TYPED_CLASS_CONST1 = [];
        public const int|array TYPED_CLASS_CONST2 = 42;
        public const int|string TYPED_CLASS_CONST3 = 1;

        #[\Deprecated]
        public const int ZEND_TEST_DEPRECATED = 42;

        #[\Deprecated(message: "custom message")]
        public const int ZEND_TEST_DEPRECATED_ATTR = 42;

        public static $_StaticProp;
        public static int $staticIntProp = 123;

        public static string $doubleQuoteEscaped = "BEGIN \n\r\t\v\e\f\\\$\"\101\x41\u{41} END";
        public static string $singleQuoteEscaped = 'BEGIN \n\r\t\v\e\f\\\$\"\101\x41\u{41} END';
        public static string $escapeInterpolated = "begin \$ \\$ end";

        public int $intProp = 123;
        public ?stdClass $classProp = null;
        public stdClass|Iterator|null $classUnionProp = null;
        public Traversable&Countable $classIntersectionProp;
        public readonly int $readonlyProp;
        public final int $finalProp;
        public Iterator|(Traversable&Countable) $dnfProperty;

        public static function is_object(): int { return 42; }

        #[\Deprecated]
        public function __toString(): string { return ""; }

        public function returnsStatic(): static { return new static; }

        public function returnsThrowable(): Throwable { throw new Error("Dummy"); }

        static public function variadicTest(string|Iterator ...$elements): static { return new static; }

        public function takesUnionType(stdclass|Iterator $arg): void {}
    }

    class_alias('_ZendTestClass', '_ZendTestClassAlias');

    class _ZendTestMagicCall
    {
        public function __call(string $name, array $args): mixed { return [$name, $args]; }
    }

    class _ZendTestMagicCallForward
    {
        public function __call(string $name, array $args): mixed { return $name(); }
    }

    class _ZendTestChildClass extends _ZendTestClass
    {
        public function returnsThrowable(): Exception { throw new Error("Dummy"); }
    }

    final class ZendTestGenStubFlagCompatibilityTest
    {
        public function __serialize(): array { throw new Exception("Serialization of 'ZendTestGenStubFlagCompatibilityTest' is not allowed"); }
        public function __unserialize(array $data): void { throw new Exception("Unserialization of 'ZendTestGenStubFlagCompatibilityTest' is not allowed"); }
    }

    class ZendAttributeTest
    {
        #[ZendTestRepeatableAttribute]
        #[ZendTestRepeatableAttribute]
        public const TEST_CONST = 1;

        #[ZendTestRepeatableAttribute]
        #[ZendTestPropertyAttribute("testProp")]
        public $testProp;

        #[ZendTestAttribute]
        public function testMethod(): bool { return true; }
    }

    trait _ZendTestTrait
    {
        public $testProp;
        public Traversable|Countable $classUnionProp;

        public function testMethod(): bool { return true; }
    }

    #[Attribute(Attribute::TARGET_ALL)]
    final class ZendTestAttribute {}

    #[Attribute(Attribute::TARGET_ALL)]
    final class ZendTestAttributeWithArguments
    {
        public readonly mixed $arg;

        public function __construct(mixed $arg) { $this->arg = $arg; }
    }

    #[Attribute(Attribute::TARGET_ALL|Attribute::IS_REPEATABLE)]
    final class ZendTestRepeatableAttribute {}

    #[Attribute(Attribute::TARGET_PARAMETER)]
    final class ZendTestParameterAttribute
    {
        public string $parameter;

        public function __construct(string $parameter) { $this->parameter = $parameter; }
    }

    /** @genstubs-expose-comment-block
     * "Lorem ipsum"
     * @see https://www.php.net
     * @since 8.1
     */
    #[Attribute(Attribute::TARGET_PROPERTY)]
    final class ZendTestPropertyAttribute
    {
        /** @genstubs-expose-comment-block
         * "Lorem ipsum"
         * @see https://www.php.net
         * @since 8.4
         */
        public string $parameter;

        public function __construct(string $parameter) { $this->parameter = $parameter; }
    }

    class ZendTestClassWithMethodWithParameterAttribute
    {
        final public function no_override(
            #[ZendTestParameterAttribute("value2")]
            string $parameter
        ): int { return 2; }

        public function override(
            #[ZendTestParameterAttribute("value3")]
            string $parameter
        ): int { return 3; }
    }

    class ZendTestChildClassWithMethodWithParameterAttribute extends ZendTestClassWithMethodWithParameterAttribute
    {
        public function override(
            #[ZendTestParameterAttribute("value4")]
            string $parameter
        ): int { return 4; }
    }

    class ZendTestClassWithPropertyAttribute
    {
        #[ZendTestAttribute]
        public string $attributed;
    }

    final class ZendTestForbidDynamicCall
    {
        public function call(): void {}
        public static function callStatic(): void {}
    }

    enum ZendTestUnitEnum
    {
        case Foo;
        case Bar;
    }

    enum ZendTestStringEnum: string
    {
        case Foo = "Test1";
        case Bar = 'Test2';
        case Baz = "Test2\\a";
        case FortyTwo = "42";
    }

    enum ZendTestIntEnum: int
    {
        case Foo = 1;
        case Bar = 3;
        case Baz = -1;
    }

    enum ZendTestEnumWithInterface implements _ZendTestInterface
    {
        case Foo;
        case Bar;
    }

    final class DoOperationNoCast
    {
        private int $val;
        public function __construct(int $val) { $this->val = $val; }
    }

    final class LongCastableNoOperations
    {
        private int $val;
        public function __construct(int $val) { $this->val = $val; }
    }

    final class FloatCastableNoOperations
    {
        private float $val;
        public function __construct(float $val) { $this->val = $val; }
    }

    final class NumericCastableNoOperations
    {
        private int|float $val;
        public function __construct(int|float $val) { $this->val = $val; }
    }

    function zend_test_array_return(): array { return []; }

    /** @genstubs-expose-comment-block
     * "Lorem ipsum"
     * @see https://www.php.net
     * @since 8.3
     */
    function zend_test_nullable_array_return(): null|array { return null; }

    function zend_test_void_return(): void {}

    function &zend_test_forward_reference(mixed &$value): mixed { return $value; }

    #[\Deprecated]
    function zend_test_deprecated(mixed $arg = null): void {}

    #[\Deprecated(message: "custom message")]
    function zend_test_deprecated_attr(): void {}

    #[\NoDiscard(message: "custom message")]
    function zend_test_nodiscard(): int { return 1; }

    #[\Deprecated(message: "custom message")]
    #[\NoDiscard(message: "custom message 2")]
    function zend_test_deprecated_nodiscard(): int { return 1; }

    function zend_test_aliased(): void {}

    #[\Deprecated]
    function zend_test_deprecated_aliased(): void {}

    function zend_create_unterminated_string(string $str): string { return $str; }

    function zend_terminate_string(string &$str): void {}

    function zend_leak_variable(mixed $variable): void {}

    function zend_leak_bytes(int $bytes = 3): void {}

    function zend_delref(mixed $variable): void {}

    function zend_test_emalloc(int $size): void {}

    function zend_iterable_legacy(iterable $arg1, ?iterable $arg2 = null): iterable { return $arg1; }

    function zend_test_internal_dnf_arguments(Iterator|(Traversable&Countable) $arg): Iterator|(Traversable&Countable) { return $arg; }

    final class __ZendTestWeakMap
    {
        public static ?WeakMap $map = null;
    }

    function zend_weakmap_attach(object $object, mixed $value): bool
    {
        $map = __ZendTestWeakMap::$map ??= new WeakMap;
        if (isset($map[$object])) {
            return false;
        }
        $map[$object] = $value;
        return true;
    }

    function zend_weakmap_remove(object $object): bool
    {
        if (!isset(__ZendTestWeakMap::$map[$object])) {
            return false;
        }
        unset(__ZendTestWeakMap::$map[$object]);
        return true;
    }

    function zend_weakmap_dump(): array
    {
        $entries = [];
        foreach (__ZendTestWeakMap::$map ?? [] as $object => $value) {
            $entries[spl_object_id($object)] = $value;
        }
        return $entries;
    }

    function zend_get_unit_enum(): ZendTestUnitEnum { return ZendTestUnitEnum::Foo; }

    #[ZendTestAttributeWithArguments(arg: "foo")]
    function zend_test_attribute_with_named_argument(): void {}

    function zend_test_parameter_with_attribute(
        #[ZendTestParameterAttribute("value1")]
        string $parameter
    ): int { return 1; }

    function zend_object_init_with_constructor(string $class, mixed ...$args): mixed { return new $class(...$args); }

    function zend_object_init_with_constructor_array(string $class, array $args): mixed { return new $class(...$args); }

    function zend_test_fill_packed_array(array &$array): void
    {
        if (!array_is_list($array)) {
            throw new ValueError('zend_test_fill_packed_array(): Argument #1 ($array) must be a packed array');
        }
        for ($element = count($array); $element > 0; $element--) {
            for ($i = 0; $i < 10; $i++) {
                $array[] = $i;
            }
        }
    }

    function get_open_basedir(): ?string
    {
        $value = ini_get('open_basedir');
        return $value === '' ? null : $value;
    }

    function zend_test_is_pcre_bundled(): bool { return false; }

    function zend_test_handle_post_data(mixed $stream, string $content_type, int $content_length): void
    {
        [$GLOBALS['_POST'], $GLOBALS['_FILES']] = __zend_test_parse_post(stream_get_contents($stream), $content_type, $content_length);
    }

    function zend_new_singleton_array(): array { return []; }

    function zend_test_opcache_preloading(): bool { return false; }
}

namespace ZendTestNS {
    class Foo
    {
        public function method(): int { return 0; }
    }

    interface Bar {}

    class UnlikelyCompileError
    {
        public function method(): ?UnlikelyCompileError { return null; }
    }

    class NotUnlikelyCompileError
    {
        public function method(): ?NotUnlikelyCompileError { return null; }
    }
}

namespace ZendTestNS2 {
    use ZendTestNS\Foo as FooAlias;
    use ZendTestNS\UnlikelyCompileError;
    use ZendTestNS\{NotUnlikelyCompileError};

    const ZEND_CONSTANT_A = "namespaced";

    class Foo
    {
        public ZendSubNS\Foo $foo;
        public ZendSubNS\Foo&\ZendTestNS\Bar $intersectionProp;
        public ZendSubNS\Foo|\ZendTestNS\Bar $unionProp;
        public FooAlias $fooAlias;
        public UnlikelyCompileError $unlProp;
        public NotUnlikelyCompileError $notUnlProp;

        public function method(): void {}
    }

    function namespaced_func(): bool { return true; }

    #[\Deprecated]
    function namespaced_deprecated_func(): void {}

    function namespaced_aliased_func(): void {}

    #[\Deprecated]
    function namespaced_deprecated_aliased_func(): void {}
}

namespace ZendTestNS2\ZendSubNS {
    const ZEND_CONSTANT_A = \ZendTestNS2\ZEND_CONSTANT_A;

    class Foo
    {
        public function method(): void {}
    }

    function namespaced_func(): bool { return true; }

    #[\Deprecated]
    function namespaced_deprecated_func(): void {}

    function namespaced_aliased_func(): void {}

    #[\Deprecated]
    function namespaced_deprecated_aliased_func(): void {}
}

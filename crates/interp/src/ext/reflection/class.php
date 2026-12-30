<?php
// ReflectionClass and ReflectionObject.
//
// Follows the behaviour and messages of ext/reflection/php_reflection.c from
// php-src (PHP 8.6). Authors: Timm Friebe, George Schlossnagle, Andrei
// Zmievski, Marcus Boerger, Johannes Schlueter; Copyright © The PHP Group and
// Contributors. Licence: Modified BSD License (BSD-3-Clause).

class ReflectionClass implements Reflector
{
    public const IS_IMPLICIT_ABSTRACT = 16;
    public const IS_EXPLICIT_ABSTRACT = 64;
    public const IS_FINAL = 32;
    public const IS_READONLY = 65536;
    public const SKIP_INITIALIZATION_ON_SERIALIZE = 8;
    public const SKIP_DESTRUCTOR = 16;

    public string $name;

    public function __construct(object|string $objectOrClass)
    {
        $info = \Reflection\Internal\class_info($objectOrClass);
        if ($info === false) {
            throw new ReflectionException("Class \"$objectOrClass\" does not exist", -1);
        }
        // ReflectionObject also needs the object, for its dynamic properties.
        $info['object'] = is_object($objectOrClass) && $this instanceof ReflectionObject ? $objectOrClass : null;
        \Reflection\Internal\set_state($this, $info);
        $this->name = $info['name'];
    }

    public function __toString(): string
    {
        return \Reflection\Internal\class_string($this, \Reflection\Internal\info($this)['object'], '');
    }

    public function getName(): string { return $this->name; }
    public function getShortName(): string { return \Reflection\Internal\short_part($this->name); }
    public function getNamespaceName(): string { return \Reflection\Internal\namespace_part($this->name); }
    public function inNamespace(): bool { return str_contains($this->name, '\\'); }

    public function isInternal(): bool { return \Reflection\Internal\info($this)['internal']; }
    public function isUserDefined(): bool { return !$this->isInternal(); }
    public function isAnonymous(): bool { return str_contains($this->name, "@anonymous\0"); }
    public function isInterface(): bool { return \Reflection\Internal\info($this)['kind'] === 'interface'; }
    public function isTrait(): bool { return \Reflection\Internal\info($this)['kind'] === 'trait'; }
    public function isEnum(): bool { return \Reflection\Internal\info($this)['kind'] === 'enum'; }
    public function isAbstract(): bool { return \Reflection\Internal\info($this)['abstract']; }
    public function isFinal(): bool { return \Reflection\Internal\info($this)['final']; }
    public function isReadOnly(): bool { return \Reflection\Internal\info($this)['readonly']; }

    public function getModifiers(): int
    {
        $info = \Reflection\Internal\info($this);
        return ($info['declaredAbstract'] ? self::IS_EXPLICIT_ABSTRACT : 0)
            | ($info['final'] ? self::IS_FINAL : 0)
            | ($info['readonly'] ? self::IS_READONLY : 0);
    }

    public function isInstantiable(): bool
    {
        $info = \Reflection\Internal\info($this);
        if ($info['kind'] !== 'class' || $info['abstract'] || $this->name === 'Closure') {
            return false;
        }
        return $this->getConstructor()?->isPublic() ?? true;
    }

    public function isCloneable(): bool
    {
        $info = \Reflection\Internal\info($this);
        // Some built-in classes have no clone handler.
        if ($info['kind'] !== 'class' || $info['abstract'] || $info['uncloneable']) {
            return false;
        }
        return !$this->hasMethod('__clone') || $this->getMethod('__clone')->isPublic();
    }

    public function isIterable(): bool
    {
        $info = \Reflection\Internal\info($this);
        return $info['kind'] === 'class' && !$info['abstract'] && in_array('Traversable', $info['interfaces'], true);
    }

    public function isIterateable(): bool { return $this->isIterable(); }

    public function getFileName(): string|false { return \Reflection\Internal\info($this)['file']; }
    public function getStartLine(): int|false { return \Reflection\Internal\info($this)['start']; }
    public function getEndLine(): int|false { return \Reflection\Internal\info($this)['end']; }
    public function getDocComment(): string|false { return \Reflection\Internal\info($this)['doc']; }
    public function getExtensionName(): string|false { return \Reflection\Internal\info($this)['extension']; }

    public function getExtension(): ?ReflectionExtension
    {
        $name = $this->getExtensionName();
        return $name === false ? null : new ReflectionExtension($name);
    }

    public function getParentClass(): ReflectionClass|false
    {
        $parent = \Reflection\Internal\info($this)['parent'];
        return $parent === null ? false : \Reflection\Internal\class_reflector($parent);
    }

    public function getInterfaceNames(): array { return \Reflection\Internal\info($this)['interfaces']; }

    public function getInterfaces(): array
    {
        $all = [];
        foreach ($this->getInterfaceNames() as $name) {
            $all[$name] = \Reflection\Internal\class_reflector($name);
        }
        return $all;
    }

    public function getTraitNames(): array { return \Reflection\Internal\info($this)['traits']; }

    public function getTraits(): array
    {
        $all = [];
        foreach ($this->getTraitNames() as $name) {
            $all[$name] = \Reflection\Internal\class_reflector($name);
        }
        return $all;
    }

    public function getTraitAliases(): array { return \Reflection\Internal\info($this)['aliases']; }

    public function implementsInterface(ReflectionClass|string $interface): bool
    {
        if (is_string($interface)) {
            $found = \Reflection\Internal\class_info($interface);
            if ($found === false) {
                throw new ReflectionException("Interface \"$interface\" does not exist", -1);
            }
            $interface = \Reflection\Internal\class_reflector($found['name']);
        }
        if (!$interface->isInterface()) {
            throw new ReflectionException("{$interface->name} is not an interface", -1);
        }
        return $this->name === $interface->name || in_array($interface->name, $this->getInterfaceNames(), true);
    }

    public function isSubclassOf(ReflectionClass|string $class): bool
    {
        if (is_string($class)) {
            $class = \Reflection\Internal\class_reflector($class);
        }
        return $this->name !== $class->name && is_a($this->name, $class->name, true);
    }

    public function isInstance(object $object): bool { return $object instanceof $this->name; }

    // Methods.

    public function hasMethod(string $name): bool
    {
        $lower = strtolower($name);
        return isset(\Reflection\Internal\methods($this->name)[$lower]) || $this->name === 'Closure' && $lower === '__invoke';
    }

    public function getMethod(string $name): ReflectionMethod
    {
        $object = \Reflection\Internal\info($this)['object'];
        if ($this->name === 'Closure' && strtolower($name) === '__invoke') {
            return \Reflection\Internal\any_closure(new ReflectionMethod($object ?? static function () {}, $name));
        }
        if (!$this->hasMethod($name)) {
            throw new ReflectionException("Method {$this->name}::$name() does not exist");
        }
        return new ReflectionMethod($this->name, $name);
    }

    public function getMethods(?int $filter = null): array
    {
        $all = [];
        foreach (\Reflection\Internal\methods($this->name) as $method) {
            if (!$method['hidden'] && ($filter === null || $method['modifiers'] & $filter)) {
                $all[] = new ReflectionMethod($method['class'], $method['name']);
            }
        }
        // A closure object also has the method that calls it.
        $object = \Reflection\Internal\info($this)['object'];
        if ($this->name === 'Closure' && ($filter === null || $filter & ReflectionMethod::IS_PUBLIC)) {
            $all[] = \Reflection\Internal\any_closure(new ReflectionMethod($object ?? static function () {}, '__invoke'));
        }
        return $all;
    }

    public function getConstructor(): ?ReflectionMethod
    {
        return $this->hasMethod('__construct') ? new ReflectionMethod($this->name, '__construct') : null;
    }

    // Properties.

    /** Public dynamic properties of the reflected object. */
    private function dynamicNames(): array
    {
        $object = \Reflection\Internal\info($this)['object'];
        if ($object === null) {
            return [];
        }
        $declared = \Reflection\Internal\properties($this->name);
        $names = [];
        foreach (array_keys(\get_mangled_object_vars($object)) as $key) {
            $key = (string) $key;
            if (!str_starts_with($key, "\0") && (!isset($declared[$key]) || $declared[$key]['hidden'])) {
                $names[] = $key;
            }
        }
        return $names;
    }

    public function hasProperty(string $name): bool
    {
        $property = \Reflection\Internal\properties($this->name)[$name] ?? null;
        // A parent's private property is not the child's, but a dynamic one may
        // have its name.
        if ($property !== null && !$property['hidden']) {
            return true;
        }
        return in_array($name, $this->dynamicNames(), true);
    }

    public function getProperty(string $name): ReflectionProperty
    {
        $object = \Reflection\Internal\info($this)['object'];
        if ($this->hasProperty($name)) {
            return new ReflectionProperty($object ?? $this->name, $name);
        }
        // `Parent::name` reaches a parent's property.
        if (str_contains($name, '::')) {
            [$class, $property] = explode('::', $name, 2);
            $parent = \Reflection\Internal\class_reflector($class);
            if (!($this->name === $parent->name || $this->isSubclassOf($parent->name))) {
                throw new ReflectionException("Fully qualified property name {$parent->name}::\$$property does not specify a base class of {$this->name}", -1);
            }
            return $parent->getProperty($property);
        }
        throw new ReflectionException("Property {$this->name}::\$$name does not exist");
    }

    public function getProperties(?int $filter = null): array
    {
        $all = [];
        foreach (\Reflection\Internal\properties($this->name) as $name => $property) {
            if (!$property['hidden'] && ($filter === null || $property['modifiers'] & $filter)) {
                $all[] = new ReflectionProperty($this->name, (string) $name);
            }
        }
        $object = \Reflection\Internal\info($this)['object'];
        if ($filter === null || $filter & ReflectionProperty::IS_PUBLIC) {
            foreach ($this->dynamicNames() as $name) {
                $all[] = new ReflectionProperty($object, $name);
            }
        }
        return $all;
    }

    public function getDefaultProperties(): array
    {
        $defaults = [];
        $properties = \Reflection\Internal\properties($this->name);
        // PHP lists the static properties first.
        foreach ([16, 0] as $static) {
            foreach ($properties as $name => $property) {
                if (($property['modifiers'] & 16) === $static && !$property['hidden'] && $property['hasDefault']) {
                    $defaults[$name] = \Reflection\Internal\property_default($this->name, (string) $name);
                }
            }
        }
        return $defaults;
    }

    public function getStaticProperties(): array
    {
        // `zend_update_class_constants`: a constant that does not fit its type
        // is reported before anything is listed.
        foreach (array_keys(\Reflection\Internal\constants($this->name)) as $name) {
            \Reflection\Internal\constant_value($this->name, (string) $name);
        }
        $values = [];
        foreach (\Reflection\Internal\properties($this->name) as $name => $property) {
            if ($property['modifiers'] & 16 && !$property['hidden']
                && \Reflection\Internal\property_initialized($this->name, (string) $name, null)) {
                $values[$name] = \Reflection\Internal\property_get($this->name, (string) $name, null);
            }
        }
        return $values;
    }

    private function staticProperty(string $name): ?array
    {
        $property = \Reflection\Internal\properties($this->name)[$name] ?? null;
        return $property !== null && $property['modifiers'] & 16 && !$property['hidden'] ? $property : null;
    }

    public function getStaticPropertyValue(string $name, mixed $default = null): mixed
    {
        if ($this->staticProperty($name) !== null) {
            // This method words it unlike ReflectionProperty::getValue.
            if (!\Reflection\Internal\property_initialized($this->name, $name, null)) {
                if (func_num_args() > 1) {
                    return $default;
                }
                throw new Error("Typed property {$this->name}::\$$name must not be accessed before initialization");
            }
            return \Reflection\Internal\property_get($this->name, $name, null);
        }
        if (func_num_args() > 1) {
            return $default;
        }
        throw new ReflectionException("Property {$this->name}::\$$name does not exist");
    }

    public function setStaticPropertyValue(string $name, mixed $value): void
    {
        if ($this->staticProperty($name) === null) {
            throw new ReflectionException("Property {$this->name}::\$$name does not exist");
        }
        \Reflection\Internal\property_set($this->name, $name, null, $value);
    }

    // Constants.

    public function hasConstant(string $name): bool
    {
        return isset(\Reflection\Internal\constants($this->name)[$name]);
    }

    public function getConstant(string $name): mixed
    {
        if (!$this->hasConstant($name)) {
            trigger_error('ReflectionClass::getConstant() for a non-existent constant is deprecated, use ReflectionClass::hasConstant() to check if the constant exists', E_USER_DEPRECATED);
            return false;
        }
        return \Reflection\Internal\constant_value($this->name, $name);
    }

    public function getConstants(?int $filter = null): array
    {
        $values = [];
        foreach (\Reflection\Internal\constants($this->name) as $name => $constant) {
            if ($filter === null || $constant['modifiers'] & $filter) {
                $values[$name] = \Reflection\Internal\constant_value($this->name, (string) $name);
            }
        }
        return $values;
    }

    public function getReflectionConstant(string $name): ReflectionClassConstant|false
    {
        return $this->hasConstant($name) ? new ReflectionClassConstant($this->name, $name) : false;
    }

    public function getReflectionConstants(?int $filter = null): array
    {
        $all = [];
        foreach (\Reflection\Internal\constants($this->name) as $name => $constant) {
            if ($filter === null || $constant['modifiers'] & $filter) {
                $all[] = new ReflectionClassConstant($this->name, (string) $name);
            }
        }
        return $all;
    }

    public function getAttributes(?string $name = null, int $flags = 0): array
    {
        return \Reflection\Internal\attributes_of('class', $this->name, null, 1, $name, $flags);
    }

    // Making instances.

    /** `new` with the checks of the reflection methods. */
    private function create(array $args): object
    {
        $constructor = $this->getConstructor();
        if ($constructor !== null && !$constructor->isPublic()) {
            throw new ReflectionException("Access to non-public constructor of class {$this->name}");
        }
        if ($constructor === null && $args !== []) {
            \Reflection\Internal\instantiate($this->name);
            throw new ReflectionException("Class {$this->name} does not have a constructor, so you cannot pass any constructor arguments");
        }
        $class = $this->name;
        foreach ($constructor === null ? [] : \Reflection\Internal\info($constructor)['parameters'] as $parameter) {
            if ($parameter['byRef']) {
                // Passed as `call_user_func_array` does: a value is warned about.
                $object = \Reflection\Internal\instantiate($class);
                \call_user_func_array([$object, '__construct'], $args);
                return $object;
            }
        }
        return new $class(...$args);
    }

    public function newInstance(mixed ...$args): object { return $this->create($args); }
    public function newInstanceArgs(array $args = []): ?object { return $this->create($args); }

    public function newLazyGhost(callable $initializer, int $options = 0): object {}
    public function newLazyProxy(callable $factory, int $options = 0): object {}
    public function resetAsLazyGhost(object $object, callable $initializer, int $options = 0): void {}
    public function resetAsLazyProxy(object $object, callable $factory, int $options = 0): void {}
    public function initializeLazyObject(object $object): object {}
    public function isUninitializedLazyObject(object $object): bool {}
    public function markLazyObjectAsInitialized(object $object): object {}
    public function getLazyInitializer(object $object): ?callable {}

    public function newInstanceWithoutConstructor(): object
    {
        $info = \Reflection\Internal\info($this);
        // PHP refuses a final class with its own way of making objects, which
        // `Directory` does not have.
        if ($info['internal'] && $info['final'] && $this->name !== 'Directory') {
            throw new ReflectionException("Class {$this->name} is an internal class marked as final that cannot be instantiated without invoking its constructor");
        }
        return \Reflection\Internal\instantiate($this->name);
    }
}

class ReflectionObject extends ReflectionClass
{
    public function __construct(object $object)
    {
        parent::__construct($object);
    }
}

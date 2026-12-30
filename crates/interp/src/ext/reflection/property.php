<?php
// ReflectionProperty: a declared property, or a dynamic one of an object.
//
// Follows the behaviour and messages of ext/reflection/php_reflection.c from
// php-src (PHP 8.6). Authors: Timm Friebe, George Schlossnagle, Andrei
// Zmievski, Marcus Boerger, Johannes Schlueter; Copyright © The PHP Group and
// Contributors. Licence: Modified BSD License (BSD-3-Clause).

namespace Reflection\Internal {
    /** The reflector of a property hook, a method named $prop::get. */
    function hook_method(string $class, string $property, string $kind): \ReflectionMethod
    {
        $reference = [$class, $property, $kind];
        $info = function_info($reference);
        $info['reference'] = $reference;
        $info['asked'] = $class;
        return method_reflector($info);
    }

    /** A closure bound to a class, seen as a method of it. */
    function closure_method(\Closure $closure, string $class): \ReflectionMethod
    {
        $info = function_info($closure);
        $info['reference'] = $closure;
        $info['asked'] = $class;
        return method_reflector($info);
    }

    function method_reflector(array $info): \ReflectionMethod
    {
        // Made without another object, so that it takes the next handle as in PHP.
        $reflector = instantiate(\ReflectionMethod::class);
        set_state($reflector, $info);
        set_name($reflector, $info['name']);
        set_class($reflector, $info['class']);
        return $reflector;
    }
}

namespace {
enum PropertyHookType: string
{
    case Get = 'get';
    case Set = 'set';
}

class ReflectionProperty implements Reflector
{
    public const IS_STATIC = 16;
    public const IS_READONLY = 128;
    public const IS_PUBLIC = 1;
    public const IS_PROTECTED = 2;
    public const IS_PRIVATE = 4;
    public const IS_ABSTRACT = 64;
    public const IS_PROTECTED_SET = 2048;
    public const IS_PRIVATE_SET = 4096;
    public const IS_VIRTUAL = 512;
    public const IS_FINAL = 32;

    public string $name;
    public string $class;

    public function __construct(object|string $class, string $property)
    {
        $found = \Reflection\Internal\class_info($class);
        if ($found === false) {
            throw new ReflectionException("Class \"$class\" does not exist", -1);
        }
        $info = \Reflection\Internal\properties($found['name'])[$property] ?? null;
        if ($info !== null && !$info['hidden']) {
            $info['dynamic'] = false;
            $declaring = $info['class'];
        } elseif (is_object($class) && array_key_exists($property, get_object_vars($class))) {
            $info = ['dynamic' => true, 'modifiers' => self::IS_PUBLIC, 'type' => null, 'doc' => false,
                'hasDefault' => false, 'promoted' => false, 'getHook' => null, 'setHook' => null];
            $declaring = $found['name'];
        } else {
            throw new ReflectionException("Property {$found['name']}::\$$property does not exist");
        }
        $info['declaring'] = $declaring;
        \Reflection\Internal\set_state($this, $info);
        $this->name = $property;
        $this->class = $declaring;
    }

    public function __toString(): string { return \Reflection\Internal\property_string($this, ''); }

    public function getName(): string { return $this->name; }

    public function getMangledName(): string
    {
        return match (true) {
            $this->isPrivate() => "\0{$this->class}\0{$this->name}",
            $this->isProtected() => "\0*\0{$this->name}",
            default => $this->name,
        };
    }

    public function getModifiers(): int { return \Reflection\Internal\info($this)['modifiers']; }
    public function isPublic(): bool { return (bool) ($this->getModifiers() & self::IS_PUBLIC); }
    public function isPrivate(): bool { return (bool) ($this->getModifiers() & self::IS_PRIVATE); }
    public function isProtected(): bool { return (bool) ($this->getModifiers() & self::IS_PROTECTED); }
    public function isPrivateSet(): bool { return (bool) ($this->getModifiers() & self::IS_PRIVATE_SET); }
    public function isProtectedSet(): bool { return (bool) ($this->getModifiers() & self::IS_PROTECTED_SET); }
    public function isStatic(): bool { return (bool) ($this->getModifiers() & self::IS_STATIC); }
    public function isReadOnly(): bool { return (bool) ($this->getModifiers() & self::IS_READONLY); }
    public function isAbstract(): bool { return (bool) ($this->getModifiers() & self::IS_ABSTRACT); }
    public function isVirtual(): bool { return (bool) ($this->getModifiers() & self::IS_VIRTUAL); }
    public function isFinal(): bool { return (bool) ($this->getModifiers() & self::IS_FINAL); }
    public function isDefault(): bool { return !$this->isDynamic(); }
    public function isDynamic(): bool { return \Reflection\Internal\info($this)['dynamic']; }
    public function isPromoted(): bool { return \Reflection\Internal\info($this)['promoted']; }

    public function getDeclaringClass(): ReflectionClass { return \Reflection\Internal\class_reflector($this->class); }
    public function getDocComment(): string|false { return \Reflection\Internal\info($this)['doc']; }
    #[\Deprecated(since: '8.5', message: 'as it has no effect since PHP 8.1')]
    public function setAccessible(bool $accessible): void {}

    public function hasType(): bool { return \Reflection\Internal\info($this)['type'] !== null; }
    public function getType(): ?ReflectionType { return \Reflection\Internal\make_type(\Reflection\Internal\info($this)['type']); }

    public function getSettableType(): ?ReflectionType
    {
        // A virtual property without a set hook cannot be written at all.
        if ($this->isVirtual() && !$this->hasHook(PropertyHookType::Set)) {
            return \Reflection\Internal\make_type(['kind' => 'named', 'name' => 'never', 'nullable' => false, 'builtin' => true, 'text' => 'never']);
        }
        return $this->hasHook(PropertyHookType::Set)
            ? $this->getHook(PropertyHookType::Set)->getParameters()[0]->getType()
            : $this->getType();
    }

    public function hasDefaultValue(): bool { return \Reflection\Internal\info($this)['hasDefault']; }

    public function getDefaultValue(): mixed
    {
        if (!$this->hasDefaultValue()) {
            trigger_error('ReflectionProperty::getDefaultValue() for a property without a default value is deprecated, use ReflectionProperty::hasDefaultValue() to check if the default value exists', E_USER_DEPRECATED);
            return null;
        }
        return \Reflection\Internal\property_default($this->class, $this->name);
    }

    /** The object an instance property is read from, checked. */
    private function receiver(?object $object, string $method): ?object
    {
        if ($this->isStatic()) {
            return null;
        }
        if ($object === null) {
            throw new TypeError("ReflectionProperty::$method(): Argument #1 (\$object) must be provided for instance properties");
        }
        if (!$object instanceof $this->class) {
            throw new ReflectionException('Given object is not an instance of the class this property was declared in');
        }
        return $object;
    }

    public function getValue(?object $object = null): mixed
    {
        $object = $this->receiver($object, 'getValue');
        return \Reflection\Internal\property_get($this->class, $this->name, $object);
    }

    public function setValue(mixed $objectOrValue, mixed $value = null): void
    {
        if ($this->isStatic()) {
            // A static property takes the value alone, or after a placeholder.
            if (func_num_args() === 1) {
                trigger_error('Calling ReflectionProperty::setValue() with a single argument is deprecated', E_USER_DEPRECATED);
                $value = $objectOrValue;
            } elseif ($objectOrValue !== null && !is_object($objectOrValue)) {
                trigger_error('Calling ReflectionProperty::setValue() with a 1st argument which is not null or an object is deprecated', E_USER_DEPRECATED);
            }
            \Reflection\Internal\property_set($this->class, $this->name, null, $value);
            return;
        }
        if (func_num_args() < 2) {
            throw new ArgumentCountError('ReflectionProperty::setValue() expects exactly 2 arguments, ' . func_num_args() . ' given');
        }
        if (!is_object($objectOrValue)) {
            throw new TypeError('ReflectionProperty::setValue(): Argument #1 ($objectOrValue) must be of type object, ' . get_debug_type($objectOrValue) . ' given');
        }
        $object = $objectOrValue;
        // The properties of an enum case never change.
        if ($object instanceof UnitEnum) {
            throw new Error("Cannot modify readonly property {$this->class}::\${$this->name}");
        }
        if (!$object instanceof $this->class) {
            trigger_error('Calling ReflectionProperty::setValue() with a given object that is not an instance of the class this property was declared in is deprecated', E_USER_DEPRECATED);
        }
        \Reflection\Internal\property_set($this->class, $this->name, $object, $value);
    }

    public function isInitialized(?object $object = null): bool
    {
        $object = $this->receiver($object, 'isInitialized');
        return \Reflection\Internal\property_initialized($this->class, $this->name, $object);
    }

    public function hasHooks(): bool
    {
        $info = \Reflection\Internal\info($this);
        return $info['getHook'] !== null || $info['setHook'] !== null;
    }

    public function hasHook(PropertyHookType $type): bool
    {
        return \Reflection\Internal\info($this)[$type->value . 'Hook'] !== null;
    }

    public function getHook(PropertyHookType $type): ?ReflectionMethod
    {
        return $this->hasHook($type)
            ? \Reflection\Internal\hook_method($this->class, $this->name, $type->value)
            : null;
    }

    public function getHooks(): array
    {
        // Asking by name makes no enum case object, which would take a handle.
        $info = \Reflection\Internal\info($this);
        $hooks = [];
        foreach (['get', 'set'] as $kind) {
            if ($info[$kind . 'Hook'] !== null) {
                $hooks[$kind] = \Reflection\Internal\hook_method($this->class, $this->name, $kind);
            }
        }
        return $hooks;
    }

    /** Raw access goes to the backing value, past the hooks. */
    private function raw(object $object, string $access): void
    {
        if ($this->isStatic()) {
            throw new Error('May not use ' . ($access === 'read' ? 'getRawValue' : 'setRawValue') . ' on static properties');
        }
        if (!$object instanceof $this->class) {
            throw new ReflectionException('Given object is not an instance of the class this property was declared in');
        }
        // Unless private, it is the object's own property that counts.
        $modifiers = $this->getModifiers();
        if (!$this->isPrivate()) {
            $modifiers = \Reflection\Internal\properties(get_class($object))[$this->name]['modifiers'] ?? $modifiers;
        }
        if ($modifiers & self::IS_STATIC) {
            throw new Error('May not use ' . ($access === 'read' ? 'getRawValue' : 'setRawValue') . ' on static properties');
        }
        // XMLReader's properties have handlers of their own instead of a
        // backing value, which raw reading goes through.
        if ($modifiers & self::IS_VIRTUAL && !($access === 'read' && $this->class === 'XMLReader')) {
            $verb = $access === 'read' ? 'Must not read from' : 'Must not write to';
            throw new Error("$verb virtual property {$this->class}::\${$this->name}");
        }
    }

    public function getRawValue(object $object): mixed
    {
        $this->raw($object, 'read');
        if ($this->class === 'XMLReader') {
            return $object->{$this->name};
        }
        return \Reflection\Internal\property_raw_get($this->class, $this->name, $object);
    }

    public function setRawValueWithoutLazyInitialization(object $object, mixed $value): void {}
    public function skipLazyInitialization(object $object): void {}
    public function isLazy(object $object): bool {}

    public function setRawValue(object $object, mixed $value): void
    {
        if (!$this->isStatic() && !$object instanceof $this->class) {
            trigger_error('Calling ReflectionProperty::setRawValue() with a given object that is not an instance of the class this property was declared in is deprecated', E_USER_DEPRECATED);
            $object->{$this->name} = $value;
            return;
        }
        $this->raw($object, 'write');
        \Reflection\Internal\property_raw_set($this->class, $this->name, $object, $value);
    }

    /** The class a scope name stands for; null is code outside any class. */
    private function scopeClass(?string $scope): ?string
    {
        if ($scope === null) {
            return null;
        }
        $class = \Reflection\Internal\class_info($scope);
        if ($class === false) {
            throw new Error("Class \"$scope\" not found");
        }
        return $class['name'];
    }

    private function visibleFrom(?string $scope, bool $private, bool $protected): bool
    {
        if ($private) {
            return $scope === $this->class;
        }
        return !$protected
            || $scope !== null && (is_a($scope, $this->class, true) || is_a($this->class, $scope, true));
    }

    private function checkTarget(?object $object): void
    {
        if ($object !== null && !$this->isDynamic()) {
            if ($this->isStatic()) {
                throw new ReflectionException('null is expected as object argument for static properties');
            }
            if (!$object instanceof $this->class) {
                throw new ReflectionException('Given object is not an instance of the class this property was declared in');
            }
        }
    }

    public function isReadable(?string $scope, ?object $object = null): bool
    {
        $this->checkTarget($object);
        $class = $object === null ? $this->class : get_class($object);
        $magic = fn(): bool => method_exists($class, '__get')
            && ($object === null || !method_exists($class, '__isset') || (bool) $object->__isset($this->name));
        if ($this->isDynamic()) {
            if ($object !== null && array_key_exists($this->name, (array) $object)) {
                return true;
            }
            // Only without __get is a lazy object initialized to be looked at.
            if (method_exists($class, '__get')) {
                return $magic();
            }
            if ($object === null) {
                return false;
            }
            $object = (new ReflectionClass($object))->initializeLazyObject($object);
            return array_key_exists($this->name, (array) $object);
        }
        $scope = $this->scopeClass($scope);
        if (!$this->visibleFrom($scope, $this->isPrivate(), $this->isProtected())) {
            return !$this->isStatic() && $magic();
        }
        if ($this->isVirtual()) {
            return $this->hasHook(PropertyHookType::Get);
        }
        if ($this->isStatic()) {
            return \Reflection\Internal\property_initialized($this->class, $this->name, null);
        }
        if ($object !== null && !$this->hasHook(PropertyHookType::Get)) {
            $state = \Reflection\Internal\property_state($this->class, $this->name, $object);
            // An unset property falls back to __get, a never written one does not.
            return $state === 'set' || $state === 'reinitializable' || $state === 'unset' && $magic();
        }
        return true;
    }

    public function isWritable(?string $scope, ?object $object = null): bool
    {
        $this->checkTarget($object);
        $class = $object === null ? $this->class : get_class($object);
        if ($this->isDynamic()) {
            return true;
        }
        $scope = $this->scopeClass($scope);
        if (!$this->visibleFrom($scope, $this->isPrivate(), $this->isProtected())) {
            return !$this->isStatic() && method_exists($class, '__set');
        }
        $private = $this->isPrivateSet() || $this->isPrivate();
        $protected = $this->isProtectedSet() || $this->isProtected();
        if (!$this->visibleFrom($scope, $private, $protected)) {
            return false;
        }
        if ($this->isVirtual()) {
            return $this->hasHook(PropertyHookType::Set);
        }
        if ($this->isReadOnly() && $object !== null) {
            return \Reflection\Internal\property_state($this->class, $this->name, $object) !== 'set';
        }
        return true;
    }

    public function getAttributes(?string $name = null, int $flags = 0): array
    {
        return \Reflection\Internal\attributes_of('property', $this->class, $this->name, 8, $name, $flags);
    }
}
}

<?php
// ReflectionFunctionAbstract, ReflectionFunction and ReflectionMethod.
// A function is named by a "reference": a name, [class, method] or a Closure.
//
// Follows the behaviour and messages of ext/reflection/php_reflection.c from
// php-src (PHP 8.6). Authors: Timm Friebe, George Schlossnagle, Andrei
// Zmievski, Marcus Boerger, Johannes Schlueter; Copyright © The PHP Group and
// Contributors. Licence: Modified BSD License (BSD-3-Clause).

namespace Reflection\Internal {
    /**
     * A closure's `__invoke` found through its class rather than made from the
     * object, which any closure may be given to (`intern->obj` is unset).
     */
    function any_closure(\ReflectionMethod $method): \ReflectionMethod
    {
        set_state($method, ['anyClosure' => true] + info($method));
        return $method;
    }

    /**
     * Calls `$closure` for `$function`. Where it takes a parameter by
     * reference, an argument that is not one is warned about, not bound.
     */
    function call_with(\ReflectionFunctionAbstract $function, \Closure $closure, array $args): mixed
    {
        foreach (info($function)['parameters'] as $parameter) {
            if ($parameter['byRef']) {
                return \call_user_func_array($closure, $args);
            }
        }
        return $closure(...$args);
    }
}

namespace {
abstract class ReflectionFunctionAbstract implements Reflector
{
    public string $name;

    public function getName(): string { return $this->name; }

    public function getShortName(): string
    {
        return str_starts_with($this->name, '{closure') ? $this->name : \Reflection\Internal\short_part($this->name);
    }

    public function getNamespaceName(): string
    {
        return str_starts_with($this->name, '{closure') ? '' : \Reflection\Internal\namespace_part($this->name);
    }

    public function inNamespace(): bool { return $this->getNamespaceName() !== ''; }

    public function isClosure(): bool { return \Reflection\Internal\info($this)['closure']; }
    public function isInternal(): bool { return \Reflection\Internal\info($this)['internal']; }
    public function isUserDefined(): bool { return !$this->isInternal(); }
    public function isGenerator(): bool { return \Reflection\Internal\info($this)['generator']; }
    public function isDeprecated(): bool { return \Reflection\Internal\info($this)['deprecated']; }
    public function isStatic(): bool { return \Reflection\Internal\info($this)['static']; }
    public function returnsReference(): bool { return \Reflection\Internal\info($this)['returnsRef']; }

    public function isVariadic(): bool
    {
        $parameters = \Reflection\Internal\info($this)['parameters'];
        return $parameters !== [] && $parameters[count($parameters) - 1]['variadic'];
    }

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

    public function getNumberOfParameters(): int { return count(\Reflection\Internal\info($this)['parameters']); }
    public function getNumberOfRequiredParameters(): int { return \Reflection\Internal\info($this)['required']; }

    public function getParameters(): array
    {
        $info = \Reflection\Internal\info($this);
        $reference = $info['reference'];
        // The parameters of a closure's `__invoke` are declared by the method.
        if ($reference instanceof Closure && $info['name'] === '__invoke') {
            $reference = [$reference, '__invoke'];
        }
        $all = [];
        foreach ($info['parameters'] as $position => $parameter) {
            $all[] = new ReflectionParameter($reference, $position);
        }
        return $all;
    }

    public function hasReturnType(): bool { return \Reflection\Internal\info($this)['return'] !== null; }

    public function getReturnType(): ?ReflectionType
    {
        return \Reflection\Internal\make_type(\Reflection\Internal\info($this)['return']);
    }

    public function hasTentativeReturnType(): bool { return \Reflection\Internal\info($this)['tentative'] !== null; }

    public function getTentativeReturnType(): ?ReflectionType
    {
        return \Reflection\Internal\make_type(\Reflection\Internal\info($this)['tentative']);
    }

    public function getStaticVariables(): array
    {
        return \Reflection\Internal\static_variables(\Reflection\Internal\info($this)['reference']);
    }

    /** What the reflected closure is bound to, or false for anything else. */
    private function closureInfo(): array|false
    {
        $reference = \Reflection\Internal\info($this)['reference'];
        return $reference instanceof Closure ? \Reflection\Internal\closure_info($reference) : false;
    }

    public function getClosureThis(): ?object { return $this->closureInfo()['this'] ?? null; }

    public function getClosureScopeClass(): ?ReflectionClass
    {
        $scope = $this->closureInfo()['scope'] ?? null;
        return $scope === null ? null : \Reflection\Internal\class_reflector($scope);
    }

    public function getClosureCalledClass(): ?ReflectionClass
    {
        $called = $this->closureInfo()['called'] ?? null;
        return $called === null ? null : \Reflection\Internal\class_reflector($called);
    }

    public function getClosureUsedVariables(): array { return $this->closureInfo()['used'] ?? []; }

    public function getAttributes(?string $name = null, int $flags = 0): array
    {
        $info = \Reflection\Internal\info($this);
        // 2 and 4 are Attribute::TARGET_FUNCTION and TARGET_METHOD. A closure
        // made from a method is still a method.
        $method = $this instanceof ReflectionMethod
            || $info['class'] !== null && !str_starts_with($this->name, '{closure');
        $target = $method ? 4 : 2;
        return \Reflection\Internal\attributes_of('function', $info['reference'], null, $target, $name, $flags);
    }
}

class ReflectionFunction extends ReflectionFunctionAbstract
{
    public const IS_DEPRECATED = 2048;

    public function __construct(Closure|string $function)
    {
        $reference = is_string($function) ? ltrim($function, '\\') : $function;
        $info = \Reflection\Internal\function_info($reference);
        if ($info === false) {
            throw new ReflectionException("Function $function() does not exist");
        }
        $info['reference'] = $reference;
        \Reflection\Internal\set_state($this, $info);
        $this->name = $info['name'];
    }

    public function __toString(): string
    {
        $info = \Reflection\Internal\info($this);
        return \Reflection\Internal\function_string($info, null, '', $info['reference']);
    }

    public function isAnonymous(): bool { return str_starts_with($this->name, '{closure'); }
    #[\Deprecated(since: '8.0', message: 'as ReflectionFunction can no longer be constructed for disabled functions')]
    public function isDisabled(): bool { return false; }

    public function getClosure(): Closure
    {
        return \Reflection\Internal\closure_of(\Reflection\Internal\info($this)['reference']);
    }

    public function invoke(mixed ...$args): mixed
    {
        return \Reflection\Internal\call_with($this, $this->getClosure(), $args);
    }

    public function invokeArgs(array $args): mixed
    {
        return \Reflection\Internal\call_with($this, $this->getClosure(), $args);
    }
}

class ReflectionMethod extends ReflectionFunctionAbstract
{
    public const IS_STATIC = 16;
    public const IS_PUBLIC = 1;
    public const IS_PROTECTED = 2;
    public const IS_PRIVATE = 4;
    public const IS_ABSTRACT = 64;
    public const IS_FINAL = 32;

    public string $class;

    public function __construct(object|string $objectOrMethod, ?string $method = null)
    {
        if ($method === null) {
            trigger_error('Calling ReflectionMethod::__construct() with 1 argument is deprecated, use ReflectionMethod::createFromMethodName() instead', E_USER_DEPRECATED);
            if (!is_string($objectOrMethod) || !str_contains($objectOrMethod, '::')) {
                throw new ReflectionException('ReflectionMethod::__construct(): Argument #1 ($objectOrMethod) must be a valid method name', -1);
            }
            // The parameters are left as given, for traces.
            [$class, $name] = explode('::', $objectOrMethod, 2);
            $this->load($class, $name);
            return;
        }
        $this->load($objectOrMethod, $method);
    }

    private function load(object|string $objectOrMethod, string $method): void
    {
        $class = \Reflection\Internal\class_info($objectOrMethod);
        if ($class === false) {
            throw new ReflectionException("Class \"$objectOrMethod\" does not exist", -1);
        }
        // The `__invoke` of a closure object is the closure itself.
        if ($objectOrMethod instanceof Closure && strtolower($method) === '__invoke') {
            $info = \Reflection\Internal\function_info($objectOrMethod);
            $info = ['reference' => $objectOrMethod, 'name' => '__invoke', 'class' => 'Closure', 'modifiers' => 1,
                'closure' => false, 'static' => false, 'internal' => true, 'extension' => null] + $info;
            // The method's parameters come with no default values (`zend_get_closure_invoke_method`).
            foreach ($info['parameters'] as $position => $parameter) {
                $info['parameters'][$position] = ['default' => null] + $parameter;
            }
        } else {
            $info = \Reflection\Internal\function_info([$class['name'], $method]);
            if ($info === false) {
                throw new ReflectionException("Method {$class['name']}::$method() does not exist");
            }
            $info['reference'] = [$class['name'], $info['name']];
        }
        // The class asked for, which for `getClosure` is the called one.
        $info['asked'] = $class['name'];
        \Reflection\Internal\set_state($this, $info);
        $this->name = $info['name'];
        $this->class = $info['class'];
    }

    public static function createFromMethodName(string $method): static
    {
        if (!str_contains($method, '::')) {
            throw new ReflectionException('ReflectionMethod::createFromMethodName(): Argument #1 ($method) must be a valid method name', -1);
        }
        // PHP does not run the constructor of a subclass here.
        $reflector = (new ReflectionClass(static::class))->newInstanceWithoutConstructor();
        $reflector->load(...explode('::', $method, 2));
        return $reflector;
    }

    public function __toString(): string
    {
        $info = \Reflection\Internal\info($this);
        return \Reflection\Internal\function_string($info, $info['asked'], '', $info['reference']);
    }

    public function getModifiers(): int { return \Reflection\Internal\info($this)['modifiers']; }
    public function isPublic(): bool { return (bool) ($this->getModifiers() & self::IS_PUBLIC); }
    public function isPrivate(): bool { return (bool) ($this->getModifiers() & self::IS_PRIVATE); }
    public function isProtected(): bool { return (bool) ($this->getModifiers() & self::IS_PROTECTED); }
    public function isAbstract(): bool { return (bool) ($this->getModifiers() & self::IS_ABSTRACT); }
    public function isFinal(): bool { return (bool) ($this->getModifiers() & self::IS_FINAL); }
    public function isConstructor(): bool { return strcasecmp($this->name, '__construct') === 0; }
    public function isDestructor(): bool { return strcasecmp($this->name, '__destruct') === 0; }

    public function getDeclaringClass(): ReflectionClass { return \Reflection\Internal\class_reflector($this->class); }

    public function hasPrototype(): bool { return \Reflection\Internal\info($this)['prototype'] !== null; }

    public function getPrototype(): ReflectionMethod
    {
        $prototype = \Reflection\Internal\info($this)['prototype'];
        if ($prototype === null) {
            throw new ReflectionException("Method {$this->class}::{$this->name}() does not have a prototype");
        }
        return new ReflectionMethod($prototype, $this->name);
    }

    #[\Deprecated(since: '8.5', message: 'as it has no effect since PHP 8.1')]
    public function setAccessible(bool $accessible): void {}

    /** The object a call goes to, checked as `invoke` and `getClosure` do. */
    private function receiver(?object $object): ?object
    {
        if ($this->isStatic()) {
            return null;
        }
        if ($object === null) {
            throw new ReflectionException("Trying to invoke non static method {$this->class}::{$this->name}() without an object");
        }
        if (!$object instanceof $this->class) {
            throw new ReflectionException('Given object is not an instance of the class this method was declared in');
        }
        return $object;
    }

    public function getClosure(?object $object = null): Closure
    {
        $info = \Reflection\Internal\info($this);
        if ($info['reference'] instanceof Closure) {
            return $info['reference'];
        }
        if ($this->isAbstract()) {
            throw new ReflectionException("Trying to create a closure from abstract method {$this->class}::{$this->name}()");
        }
        if (!$this->isStatic() && $object === null) {
            throw new ValueError('ReflectionMethod::getClosure(): Argument #1 ($object) cannot be null for non-static methods');
        }
        $object = $this->receiver($object);
        return \Reflection\Internal\closure_of($info['reference'], $object);
    }

    private function call(?object $object, array $args, string $caller): mixed
    {
        $info = \Reflection\Internal\info($this);
        if ($this->isAbstract()) {
            throw new ReflectionException("Trying to invoke abstract method {$this->class}::{$this->name}()");
        }
        // `__invoke` of a closure runs the closure it is called on, which
        // must be of the same function.
        if ($info['reference'] instanceof Closure) {
            if (!($info['anyClosure'] ?? false) && $object instanceof Closure
                && !\Reflection\Internal\same_function($object, $info['reference'])) {
                throw new ReflectionException('Given Closure is not the same as the reflected Closure');
            }
            return \Reflection\Internal\call_with($this, $object instanceof Closure ? $object : $info['reference'], $args);
        }
        if ($this->isStatic() && $object !== null) {
            trigger_error("Calling ReflectionMethod::$caller() for static method {$this->class}::{$this->name}() does not need an object parameter", E_USER_DEPRECATED);
        }
        $closure = \Reflection\Internal\closure_of($info['reference'], $this->receiver($object));
        return \Reflection\Internal\call_with($this, $closure, $args);
    }

    public function invoke(?object $object, mixed ...$args): mixed { return $this->call($object, $args, 'invoke'); }
    public function invokeArgs(?object $object, array $args): mixed { return $this->call($object, $args, 'invokeArgs'); }
}
}

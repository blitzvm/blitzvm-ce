<?php
// ReflectionParameter: one entry of a function's parameter list.
//
// Follows the behaviour and messages of ext/reflection/php_reflection.c from
// php-src (PHP 8.6). Authors: Timm Friebe, George Schlossnagle, Andrei
// Zmievski, Marcus Boerger, Johannes Schlueter; Copyright © The PHP Group and
// Contributors. Licence: Modified BSD License (BSD-3-Clause).

class ReflectionParameter implements Reflector
{
    public string $name;

    public function __construct($function, int|string $param)
    {
        $reflector = match (true) {
            $function instanceof Closure => new ReflectionFunction($function),
            is_string($function) && str_contains($function, '::') => new ReflectionMethod(...explode('::', $function, 2)),
            is_string($function) => new ReflectionFunction($function),
            // A property hook: its class, its property and which of the two.
            is_array($function) && isset($function[2]) => \Reflection\Internal\hook_method(...$function),
            is_array($function) && isset($function[0], $function[1]) => new ReflectionMethod($function[0], $function[1]),
            default => throw new ReflectionException('ReflectionParameter::__construct(): Argument #1 ($function) must be a string, an array(class, method), or a callable object, ' . get_debug_type($function) . ' given'),
        };
        $owner = \Reflection\Internal\info($reflector);
        $position = is_int($param) ? $param : null;
        if (is_int($param)) {
            if ($param < 0) {
                throw new ValueError('ReflectionParameter::__construct(): Argument #2 ($param) must be greater than or equal to 0');
            }
        } else {
            foreach ($owner['parameters'] as $i => $parameter) {
                if ($parameter['name'] === $param) {
                    $position = $i;
                    break;
                }
            }
            if ($position === null) {
                throw new ReflectionException('The parameter specified by its name could not be found');
            }
        }
        if (!isset($owner['parameters'][$position])) {
            throw new ReflectionException('The parameter specified by its offset could not be found');
        }
        $info = $owner['parameters'][$position];
        $info['position'] = $position;
        $info['reference'] = $owner['reference'];
                // The function's reflector is not kept: PHP's parameter holds no object.
        $info['declaring'] = ['internal' => $owner['internal'], 'class' => $owner['class'],
            'asked' => $owner['asked'] ?? $owner['class']];
        \Reflection\Internal\set_state($this, $info);
        $this->name = $info['name'];
    }

    public function __toString(): string
    {
        $info = \Reflection\Internal\info($this);
        return \Reflection\Internal\parameter_string($info, $info['position'], $info['declaring']['internal']);
    }

    public function getName(): string { return $this->name; }
    public function getPosition(): int { return \Reflection\Internal\info($this)['position']; }
    public function getDocComment(): string|false { return \Reflection\Internal\info($this)['doc']; }
    public function isPassedByReference(): bool { return \Reflection\Internal\info($this)['byRef']; }
    public function canBePassedByValue(): bool
    {
        // `array_multisort` alone takes its by-reference arguments by value too.
        return !$this->isPassedByReference() || $this->getDeclaringFunction()->name === 'array_multisort';
    }
    public function isVariadic(): bool { return \Reflection\Internal\info($this)['variadic']; }
    public function isOptional(): bool { return \Reflection\Internal\info($this)['optional']; }
    public function isPromoted(): bool { return \Reflection\Internal\info($this)['promoted']; }

    public function getDeclaringFunction(): ReflectionFunctionAbstract
    {
        $info = \Reflection\Internal\info($this);
        $reference = $info['reference'];
        $class = $info['declaring']['class'];
        if (is_array($reference)) {
            return isset($reference[2])
                ? \Reflection\Internal\hook_method(...$reference)
                : new ReflectionMethod($info['declaring']['asked'], $reference[1]);
        }
        if (is_string($reference)) {
            return new ReflectionFunction($reference);
        }
        if ($class === 'Closure') {
            return new ReflectionMethod($reference, '__invoke');
        }
        // A closure of a class is a method of it.
        return $class === null ? new ReflectionFunction($reference)
            : \Reflection\Internal\closure_method($reference, $class);
    }

    public function getDeclaringClass(): ?ReflectionClass
    {
        $function = $this->getDeclaringFunction();
        return $function instanceof ReflectionMethod ? $function->getDeclaringClass() : null;
    }

    public function hasType(): bool { return \Reflection\Internal\info($this)['type'] !== null; }

    public function getType(): ?ReflectionType
    {
        return \Reflection\Internal\make_type(\Reflection\Internal\info($this)['type']);
    }

    public function allowsNull(): bool
    {
        return \Reflection\Internal\info($this)['type']['nullable'] ?? true;
    }

    /** The class of a single-class type. */
    #[\Deprecated(since: '8.0', message: 'use ReflectionParameter::getType() instead')]
    public function getClass(): ?ReflectionClass
    {
        $type = \Reflection\Internal\info($this)['type'];
        // PHP keeps one class name beside the built-in types of a union.
        if ($type !== null && $type['kind'] === 'union') {
            $classes = [];
            foreach ($type['types'] as $member) {
                if ($member['kind'] !== 'named' || !$member['builtin']) {
                    $classes[] = $member;
                }
            }
            $type = count($classes) === 1 ? $classes[0] : null;
        }
        if ($type === null || $type['kind'] !== 'named' || $type['builtin']) {
            return null;
        }
        $name = strtolower($type['name']);
        if ($name === 'self' || $name === 'parent') {
            $class = $this->getDeclaringClass() ?? $this->getDeclaringFunction()->getClosureScopeClass();
            if ($class === null) {
                throw new ReflectionException("Parameter uses \"$name\" as type but function is not a class member");
            }
            if ($name === 'self') {
                return $class;
            }
            return $class->getParentClass() ?: throw new ReflectionException('Parameter uses "parent" as type although class does not have a parent');
        }
        return \Reflection\Internal\class_reflector($type['name']);
    }

    #[\Deprecated(since: '8.0', message: 'use ReflectionParameter::getType() instead')]
    public function isArray(): bool { return ltrim((string) ($this->getType() ?? ''), '?') === 'array'; }
    #[\Deprecated(since: '8.0', message: 'use ReflectionParameter::getType() instead')]
    public function isCallable(): bool { return ltrim((string) ($this->getType() ?? ''), '?') === 'callable'; }

    public function isDefaultValueAvailable(): bool { return \Reflection\Internal\info($this)['default'] !== null; }

    private function availableDefault(): array
    {
        return \Reflection\Internal\info($this)['default']
            ?? throw new ReflectionException('Internal error: Failed to retrieve the default value');
    }

    public function getDefaultValue(): mixed
    {
        $this->availableDefault();
        $info = \Reflection\Internal\info($this);
        return \Reflection\Internal\parameter_default($info['reference'], $info['position']);
    }

    public function isDefaultValueConstant(): bool { return $this->availableDefault()['constant'] !== null; }
    public function getDefaultValueConstantName(): ?string { return $this->availableDefault()['constant']; }

    public function getAttributes(?string $name = null, int $flags = 0): array
    {
        $info = \Reflection\Internal\info($this);
        return \Reflection\Internal\attributes_of('parameter', $info['reference'], $info['position'], 32, $name, $flags);
    }
}

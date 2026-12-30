<?php
// ReflectionEnum and the reflectors of its cases.
//
// Follows the behaviour and messages of ext/reflection/php_reflection.c from
// php-src (PHP 8.6). Authors: Timm Friebe, George Schlossnagle, Andrei
// Zmievski, Marcus Boerger, Johannes Schlueter; Copyright © The PHP Group and
// Contributors. Licence: Modified BSD License (BSD-3-Clause).

class ReflectionEnum extends ReflectionClass
{
    public function __construct(object|string $objectOrClass)
    {
        parent::__construct($objectOrClass);
        if (!$this->isEnum()) {
            throw new ReflectionException("Class \"{$this->name}\" is not an enum", -1);
        }
    }

    public function isBacked(): bool { return \Reflection\Internal\info($this)['backing'] !== null; }

    public function getBackingType(): ?ReflectionNamedType
    {
        $backing = \Reflection\Internal\info($this)['backing'];
        return $backing === null ? null : \Reflection\Internal\make_type(
            ['kind' => 'named', 'name' => $backing, 'nullable' => false, 'builtin' => true, 'text' => $backing]
        );
    }

    public function hasCase(string $name): bool
    {
        return \Reflection\Internal\constants($this->name)[$name]['case'] ?? false;
    }

    public function getCase(string $name): ReflectionEnumUnitCase
    {
        $constant = \Reflection\Internal\constants($this->name)[$name] ?? null;
        if ($constant === null) {
            throw new ReflectionException("Case {$this->name}::$name does not exist", -1);
        }
        if (!$constant['case']) {
            throw new ReflectionException("{$this->name}::$name is not a case", -1);
        }
        return $this->isBacked()
            ? new ReflectionEnumBackedCase($this->name, $name)
            : new ReflectionEnumUnitCase($this->name, $name);
    }

    public function getCases(): array
    {
        $cases = [];
        foreach (\Reflection\Internal\constants($this->name) as $name => $constant) {
            if ($constant['case']) {
                $cases[] = $this->getCase((string) $name);
            }
        }
        return $cases;
    }
}

class ReflectionEnumUnitCase extends ReflectionClassConstant
{
    public function __construct(object|string $class, string $constant)
    {
        parent::__construct($class, $constant);
        if (!$this->isEnumCase()) {
            throw new ReflectionException("Constant {$this->class}::{$this->name} is not a case");
        }
    }

    public function getEnum(): ReflectionEnum { return new ReflectionEnum($this->class); }
    public function getValue(): UnitEnum { return parent::getValue(); }
}

class ReflectionEnumBackedCase extends ReflectionEnumUnitCase
{
    public function __construct(object|string $class, string $constant)
    {
        parent::__construct($class, $constant);
        if (!$this->getEnum()->isBacked()) {
            throw new ReflectionException("Enum case {$this->class}::{$this->name} is not a backed case");
        }
    }

    public function getBackingValue(): int|string { return $this->getValue()->value; }
}

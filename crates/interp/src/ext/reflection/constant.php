<?php
// ReflectionClassConstant and ReflectionConstant (a global constant).
//
// Follows the behaviour and messages of ext/reflection/php_reflection.c from
// php-src (PHP 8.6). Authors: Timm Friebe, George Schlossnagle, Andrei
// Zmievski, Marcus Boerger, Johannes Schlueter; Copyright © The PHP Group and
// Contributors. Licence: Modified BSD License (BSD-3-Clause).

class ReflectionClassConstant implements Reflector
{
    public const IS_PUBLIC = 1;
    public const IS_PROTECTED = 2;
    public const IS_PRIVATE = 4;
    public const IS_FINAL = 32;

    public string $name;
    public string $class;

    public function __construct(object|string $class, string $constant)
    {
        $found = \Reflection\Internal\class_info($class);
        if ($found === false) {
            throw new ReflectionException("Class \"$class\" does not exist", -1);
        }
        $info = \Reflection\Internal\constants($found['name'])[$constant] ?? null;
        if ($info === null) {
            throw new ReflectionException("Constant {$found['name']}::$constant does not exist");
        }
        \Reflection\Internal\set_state($this, $info);
        $this->name = $constant;
        $this->class = $info['class'];
    }

    public function __toString(): string
    {
        return $this->isEnumCase() && !$this instanceof ReflectionClassConstant
            ? \Reflection\Internal\enum_case_string($this, '')
            : \Reflection\Internal\class_constant_string($this, '');
    }

    public function getName(): string { return $this->name; }
    public function getValue(): mixed { return \Reflection\Internal\constant_value($this->class, $this->name); }
    public function getModifiers(): int { return \Reflection\Internal\info($this)['modifiers']; }
    public function isPublic(): bool { return (bool) ($this->getModifiers() & self::IS_PUBLIC); }
    public function isPrivate(): bool { return (bool) ($this->getModifiers() & self::IS_PRIVATE); }
    public function isProtected(): bool { return (bool) ($this->getModifiers() & self::IS_PROTECTED); }
    public function isFinal(): bool { return (bool) ($this->getModifiers() & self::IS_FINAL); }
    public function getDeclaringClass(): ReflectionClass { return \Reflection\Internal\class_reflector($this->class); }
    public function getDocComment(): string|false { return \Reflection\Internal\info($this)['doc']; }
    public function isEnumCase(): bool { return \Reflection\Internal\info($this)['case']; }
    public function hasType(): bool { return \Reflection\Internal\info($this)['type'] !== null; }
    public function getType(): ?ReflectionType { return \Reflection\Internal\make_type(\Reflection\Internal\info($this)['type']); }

    public function isDeprecated(): bool { return $this->getAttributes('Deprecated') !== []; }

    public function getAttributes(?string $name = null, int $flags = 0): array
    {
        return \Reflection\Internal\attributes_of('constant', $this->class, $this->name, 16, $name, $flags);
    }
}

class ReflectionConstant implements Reflector
{
    public string $name;

    public function __construct(string $name)
    {
        $info = \Reflection\Internal\global_constant($name);
        if ($info === false) {
            throw new ReflectionException("Constant \"$name\" does not exist");
        }
        \Reflection\Internal\set_state($this, $info);
        // The name stays as it was asked for, a leading `\` and all.
        $this->name = str_starts_with($name, '\\') ? "\\{$info['name']}" : $info['name'];
    }

    public function getName(): string { return $this->name; }
    public function getShortName(): string { return \Reflection\Internal\short_part($this->name); }
    // A leading `\` in the name asked for is no namespace.
    public function getNamespaceName(): string { return \Reflection\Internal\namespace_part(ltrim($this->name, '\\')); }
    public function inNamespace(): bool { return (int) strrpos(ltrim($this->name, '\\'), '\\') > 0; }
    public function getValue(): mixed { return \Reflection\Internal\info($this)['value']; }
    public function isDeprecated(): bool { return \Reflection\Internal\info($this)['deprecated']; }
    public function getFileName(): string|false { return \Reflection\Internal\info($this)['file']; }
    public function getExtensionName(): string|false
    {
        if (!\Reflection\Internal\info($this)['internal']) {
            return false;
        }
        foreach (get_defined_constants(true) as $extension => $constants) {
            if (array_key_exists($this->name, $constants)) {
                return $extension;
            }
        }
        return 'Core';
    }

    public function getExtension(): ?ReflectionExtension
    {
        $name = $this->getExtensionName();
        return $name === false ? null : new ReflectionExtension($name);
    }

    public function __toString(): string
    {
        $info = \Reflection\Internal\info($this);
        $flags = [];
        if ($info['internal']) $flags[] = 'persistent';
        if ($info['deprecated']) $flags[] = 'deprecated';
        $value = $info['value'];
        $text = \Reflection\Internal\constant_text($value);
        return 'Constant [ ' . ($flags ? '<' . implode(', ', $flags) . '> ' : '')
            . \Reflection\Internal\value_type($value) . " {$this->name} ] { $text }\n";
    }

    public function getAttributes(?string $name = null, int $flags = 0): array
    {
        return \Reflection\Internal\attributes_of('global', $this->name, null, 64, $name, $flags);
    }
}

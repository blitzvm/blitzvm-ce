<?php
// ReflectionAttribute: an attribute as written; `newInstance` checks it.
//
// Follows the behaviour and messages of ext/reflection/php_reflection.c from
// php-src (PHP 8.6). Authors: Timm Friebe, George Schlossnagle, Andrei
// Zmievski, Marcus Boerger, Johannes Schlueter; Copyright © The PHP Group and
// Contributors. Licence: Modified BSD License (BSD-3-Clause).

namespace Reflection\Internal {
    /**
     * The reflectors of the attributes on one declaration, `$target` being
     * its `Attribute::TARGET_*` bit.
     */
    function attributes_of(string $kind, mixed $of, mixed $member, int $target, ?string $name, int $flags): array
    {
        if ($flags & ~\ReflectionAttribute::IS_INSTANCEOF) {
            $reflector = match ($kind) {
                'class' => 'ReflectionClass',
                'property' => 'ReflectionProperty',
                'constant' => 'ReflectionClassConstant',
                'parameter' => 'ReflectionParameter',
                'global' => 'ReflectionConstant',
                default => 'ReflectionFunctionAbstract',
            };
            throw new \ValueError($reflector . '::getAttributes(): Argument #2 ($flags) must be a valid attribute filter flag');
        }
        $base = null;
        if ($name !== null && $flags & \ReflectionAttribute::IS_INSTANCEOF) {
            $base = class_info($name) ?: throw new \Error("Class \"$name\" not found");
            $base = $base['name'];
        }
        $all = [];
        foreach (attributes($kind, $of, $member) as $index => $attribute) {
            if ($base !== null) {
                if (!is_a($attribute['name'], $base, true)) continue;
            } elseif ($name !== null && strcasecmp($attribute['name'], $name) !== 0) {
                continue;
            }
            $reflector = instantiate(\ReflectionAttribute::class);
            set_state($reflector, $attribute + [
                'kind' => $kind, 'of' => $of, 'member' => $member, 'index' => $index, 'target' => $target,
            ]);
            set_name($reflector, $attribute['name']);
            $all[] = $reflector;
        }
        return $all;
    }

    /**
     * What the validator of one of PHP's own attributes refuses
     * (zend_attributes.c). Without #[\DelayedTargetValidation] these stop the
     * compilation, so only delayed ones are met here.
     */
    function validation_error(string $name, array $info): ?string
    {
        $name = strtolower($name);
        if ($name === 'nodiscard') {
            // A hook is referred to by class, property and kind.
            $hook = $info['kind'] === 'function' && is_array($info['of']) && count($info['of']) === 3;
            return $hook ? '#[\\NoDiscard] is not supported for property hooks' : null;
        }
        if ($info['target'] !== \Attribute::TARGET_CLASS) {
            return null;
        }
        $class = new \ReflectionClass($info['of']);
        $kind = match (true) {
            $class->isTrait() => 'trait',
            $class->isInterface() => 'interface',
            $class->isEnum() => 'enum',
            default => 'class',
        };
        $shown = "$kind {$class->name}";
        return match ($name) {
            'attribute' => match (true) {
                $kind !== 'class' => "Cannot apply #[\\Attribute] to $shown",
                $class->isAbstract() => "Cannot apply #[\\Attribute] to abstract $shown",
                default => null,
            },
            'allowdynamicproperties' => match (true) {
                $class->isReadOnly() && $kind !== 'trait' && $kind !== 'interface'
                    => "Cannot apply #[\\AllowDynamicProperties] to readonly $shown",
                $kind !== 'class' => "Cannot apply #[\\AllowDynamicProperties] to $shown",
                default => null,
            },
            'deprecated' => $kind !== 'trait' ? "Cannot apply #[\\Deprecated] to $shown" : null,
            default => null,
        };
    }

    function target_names(int $targets): string
    {
        $words = [1 => 'class', 2 => 'function', 4 => 'method', 8 => 'property', 16 => 'class constant', 32 => 'parameter', 64 => 'constant'];
        $names = [];
        foreach ($words as $bit => $word) {
            if ($targets & $bit) $names[] = $word;
        }
        return implode(', ', $names);
    }
}

namespace {
    class ReflectionAttribute implements Reflector
    {
        public const IS_INSTANCEOF = 2;

        public string $name;

        private function __construct(mixed ...$arguments)
        {
            throw new ReflectionException('Cannot directly instantiate ReflectionAttribute');
        }

        public function getName(): string { return $this->name; }
        public function getShortName(): string { return \Reflection\Internal\short_part($this->name); }
        public function getNamespaceName(): string { return \Reflection\Internal\namespace_part($this->name); }
        public function inNamespace(): bool { return str_contains($this->name, '\\'); }
        public function getTarget(): int { return \Reflection\Internal\info($this)['target']; }
        public function isRepeated(): bool { return \Reflection\Internal\info($this)['repeated']; }

        public function getArguments(): array
        {
            $info = \Reflection\Internal\info($this);
            return \Reflection\Internal\attribute_arguments($info['kind'], $info['of'], $info['member'], $info['index']);
        }

        public function newInstance(): object
        {
            $info = \Reflection\Internal\info($this);
            $name = $this->name;
            if (!class_exists($name)) {
                throw new Error("Attribute class \"$name\" not found");
            }
            $markers = (new ReflectionClass($name))->getAttributes(Attribute::class);
            if ($markers === []) {
                throw new Error("Attempting to use non-attribute class \"$name\" as attribute");
            }
            // The first argument, by whatever name it was passed.
            $allowed = array_values($markers[0]->getArguments())[0] ?? Attribute::TARGET_ALL;
            if (!is_int($allowed)) {
                throw new Error('Attribute::__construct(): Argument #1 ($flags) must be of type int, ' . get_debug_type($allowed) . ' given');
            }
            if ($allowed & ~(Attribute::TARGET_ALL | Attribute::TARGET_CONSTANT | Attribute::IS_REPEATABLE)) {
                throw new Error('Invalid attribute flags specified');
            }
            if (!($allowed & $info['target'])) {
                $target = \Reflection\Internal\target_names($info['target']);
                $targets = \Reflection\Internal\target_names($allowed);
                throw new Error("Attribute \"$name\" cannot target $target (allowed targets: $targets)");
            }
            if (!($allowed & Attribute::IS_REPEATABLE) && $info['repeated']) {
                throw new Error("Attribute \"$name\" must not be repeated");
            }
            $error = \Reflection\Internal\validation_error($name, $info);
            if ($error !== null) {
                throw new Error($error);
            }
            return \Reflection\Internal\construct_attribute($info['kind'], $info['of'], $info['member'], $info['index']);
        }

        public function __toString(): string
        {
            $info = \Reflection\Internal\info($this);
            $arguments = \Reflection\Internal\attribute_sources($info['kind'], $info['of'], $info['member'], $info['index']);
            $out = "Attribute [ {$this->name} ]";
            if ($arguments === []) {
                return "$out\n";
            }
            $out .= " {\n  - Arguments [" . count($arguments) . "] {\n";
            foreach ($arguments as $i => $argument) {
                $label = $argument['name'] !== null ? "{$argument['name']} = " : '';
                $value = $argument['source'] ?? \Reflection\Internal\format_value($argument['value']);
                $out .= "    Argument #$i [ $label$value ]\n";
            }
            return "$out  }\n}\n";
        }
    }
}

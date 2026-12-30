<?php
// ReflectionType and its three kinds, made from the description in types.rs.
//
// Follows the behaviour and messages of ext/reflection/php_reflection.c from
// php-src (PHP 8.6). Authors: Timm Friebe, George Schlossnagle, Andrei
// Zmievski, Marcus Boerger, Johannes Schlueter; Copyright © The PHP Group and
// Contributors. Licence: Modified BSD License (BSD-3-Clause).

namespace Reflection\Internal {
    function make_type(?array $type): ?\ReflectionType
    {
        if ($type === null) {
            return null;
        }
        $reflector = match ($type['kind']) {
            'named' => new \ReflectionNamedType,
            'union' => new \ReflectionUnionType,
            'intersection' => new \ReflectionIntersectionType,
        };
        set_state($reflector, $type);
        return $reflector;
    }
}

namespace {
    abstract class ReflectionType implements Stringable
    {
        public function allowsNull(): bool
        {
            return \Reflection\Internal\info($this)['nullable'];
        }

        public function __toString(): string
        {
            return \Reflection\Internal\info($this)['text'];
        }
    }

    class ReflectionNamedType extends ReflectionType
    {
        public function getName(): string
        {
            return \Reflection\Internal\info($this)['name'];
        }

        public function isBuiltin(): bool
        {
            return \Reflection\Internal\info($this)['builtin'];
        }

        public function __toString(): string
        {
            $type = \Reflection\Internal\info($this);
            // `iterable` keeps its name here although it is compiled to a union.
            return $type['name'] === 'iterable' ? ($type['nullable'] ? '?iterable' : 'iterable') : $type['text'];
        }
    }

    class ReflectionUnionType extends ReflectionType
    {
        public function getTypes(): array
        {
            return array_map(\Reflection\Internal\make_type(...), \Reflection\Internal\info($this)['types']);
        }
    }

    class ReflectionIntersectionType extends ReflectionType
    {
        public function getTypes(): array
        {
            return array_map(\Reflection\Internal\make_type(...), \Reflection\Internal\info($this)['types']);
        }
    }
}

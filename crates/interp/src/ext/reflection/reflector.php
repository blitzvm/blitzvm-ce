<?php
// The base of the Reflection classes. A reflector keeps what it knows about its
// subject out of its properties (see runtime.rs): only `name` and `class` show.
//
// Follows `ext/reflection/php_reflection.c`
// of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
// THIRD_PARTY_NOTICES.md.

namespace Reflection\Internal {
    /** The state of a reflector; a subclass that skips the constructor has none. */
    function info(object $reflector): array
    {
        return state($reflector)
            ?? throw new \ReflectionException('Internal error: Failed to retrieve the reflection object');
    }

    /** `A\B\C` is namespace `A\B` and short name `C`. */
    function namespace_part(string $name): string
    {
        $at = strrpos($name, '\\');
        return $at === false ? '' : substr($name, 0, $at);
    }

    /** The reflector PHP hands out for a class: enums get their own. */
    function class_reflector(string $name): \ReflectionClass
    {
        // Built first so that a missing class is autoloaded only once.
        $class = new \ReflectionClass($name);
        return $class->isEnum() ? new \ReflectionEnum($name) : $class;
    }

    function short_part(string $name): string
    {
        $at = strrpos($name, '\\');
        return $at === false ? $name : substr($name, $at + 1);
    }
}

namespace {
    class ReflectionException extends Exception {}

    interface Reflector extends Stringable {}

    class Reflection
    {
        public static function getModifierNames(int $modifiers): array
        {
            $names = [];
            if ($modifiers & 64) $names[] = 'abstract';
            if ($modifiers & 32) $names[] = 'final';
            if ($modifiers & 512) $names[] = 'virtual';
            // Visibility and set visibility are each one of a kind.
            match ($modifiers & 7) {
                1 => $names[] = 'public',
                2 => $names[] = 'protected',
                4 => $names[] = 'private',
                default => null,
            };
            match ($modifiers & 6144) {
                2048 => $names[] = 'protected(set)',
                4096 => $names[] = 'private(set)',
                default => null,
            };
            if ($modifiers & 16) $names[] = 'static';
            if ($modifiers & (128 | 65536)) $names[] = 'readonly';
            return $names;
        }
    }
}

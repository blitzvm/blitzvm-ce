<?php
// The `__toString` formats. They follow `ext/reflection/php_reflection.c` of
// php-src (PHP 8.6). Authors: Timm Friebe, George Schlossnagle, Andrei
// Zmievski, Marcus Boerger, Johannes Schlueter; Copyright © The PHP Group and
// Contributors. Licence: Modified BSD License (BSD-3-Clause).

namespace Reflection\Internal;

/** Control characters and backslashes, as PHP escapes a string it prints. */
function escape(string $text): string
{
    $out = '';
    for ($i = 0, $length = strlen($text); $i < $length; $i++) {
        $byte = ord($text[$i]);
        $out .= match (true) {
            $byte === 10 => '\n',
            $byte === 13 => '\r',
            $byte === 9 => '\t',
            $byte === 12 => '\f',
            $byte === 11 => '\v',
            $byte === 27 => '\e',
            $byte === 92 => '\\\\',
            $byte < 32 || $byte > 126 => sprintf('\x%02X', $byte),
            default => $text[$i],
        };
    }
    return $out;
}

/** A default value or attribute argument. */
function format_value(mixed $value): string
{
    if (is_string($value)) {
        return "'" . escape($value) . "'";
    }
    if (is_array($value)) {
        $list = true;
        $next = 0;
        foreach ($value as $key => $item) {
            $list = $list && $key === $next++;
        }
        $items = [];
        foreach ($value as $key => $item) {
            $prefix = $list ? '' : (is_string($key) ? "'" . escape($key) . "'" : $key) . ' => ';
            $items[] = $prefix . format_value($item);
        }
        return '[' . implode(', ', $items) . ']';
    }
    if ($value === null) {
        return 'NULL';
    }
    if (is_object($value)) {
        return $value instanceof \UnitEnum ? get_class($value) . '::' . $value->name : 'object(' . get_class($value) . ')';
    }
    return var_export($value, true);
}

/** The value of a constant in a `Constant [ ... ]` line. */
function constant_text(mixed $value): string
{
    return match (true) {
        is_array($value) => 'Array',
        is_object($value) => 'Object',
        is_bool($value) => $value ? 'true' : 'false',
        // Converting NAN to string would warn (`smart_str_append_scalar`).
        is_float($value) && is_nan($value) => 'NAN',
        default => (string) $value,
    };
}

/** `zend_zval_type_name`. */
function value_type(mixed $value): string
{
    return match (true) {
        $value === null => 'null',
        is_bool($value) => 'bool',
        is_int($value) => 'int',
        is_float($value) => 'float',
        is_string($value) => 'string',
        is_array($value) => 'array',
        is_object($value) => get_class($value),
        default => 'resource',
    };
}

function doc_line(string|false $doc, string $indent): string
{
    return $doc === false ? '' : "$indent$doc\n";
}

function visibility_word(int $modifiers): string
{
    return $modifiers & 4 ? 'private' : ($modifiers & 2 ? 'protected' : 'public');
}

function parameter_string(array $parameter, int $position, bool $internal): string
{
    $out = "Parameter #$position [ " . ($parameter['optional'] ? '<optional> ' : '<required> ');
    if ($parameter['type'] !== null) {
        $out .= $parameter['type']['text'] . ' ';
    }
    $out .= ($parameter['byRef'] ? '&' : '') . ($parameter['variadic'] ? '...' : '') . '$' . $parameter['name'];
    $default = $parameter['default'];
    if ($parameter['optional'] && !$parameter['variadic']) {
        if ($internal) {
            $out .= ' = ' . ($default['text'] ?? '<default>');
        } elseif ($default !== null) {
            $out .= ' = ' . default_text($default, $parameter['reference'], $position);
        }
    }
    return "$out ]";
}

/** A literal default shows its value, any other one its source. */
function default_text(array $default, mixed $reference, int $position): string
{
    return $default['literal'] ? format_value(parameter_default($reference, $position)) : $default['text'];
}

/** A function, method or closure; `$scope` is the class it is printed in. */
function function_string(array $f, ?string $scope, string $indent, mixed $reference): string
{
    $isMethod = $f['class'] !== null && !$f['closure'];
    $out = doc_line($f['doc'], $indent);
    $out .= $indent . ($f['closure'] ? 'Closure [ ' : ($isMethod ? 'Method [ ' : 'Function [ '));
    $out .= $f['internal'] ? '<internal' : '<user';
    if ($f['deprecated']) $out .= ', deprecated';
    if ($f['internal'] && $f['extension'] !== null) $out .= ':' . $f['extension'];
    if ($scope !== null && $isMethod) {
        if ($f['class'] !== $scope) {
            $out .= ", inherits {$f['class']}";
        } elseif ($f['overwrites'] !== null) {
            $out .= ", overwrites {$f['overwrites']}";
        }
    }
    if ($isMethod && $f['prototype'] !== null) $out .= ", prototype {$f['prototype']}";
    if ($isMethod && strcasecmp($f['name'], '__construct') === 0) $out .= ', ctor';
    $out .= '> ';
    $modifiers = $f['modifiers'];
    if ($modifiers & 64) $out .= 'abstract ';
    if ($modifiers & 32) $out .= 'final ';
    if ($modifiers & 16 || (!$isMethod && $f['static'])) $out .= 'static ';
    $out .= $f['class'] !== null ? visibility_word($modifiers) . ' method ' : 'function ';
    $out .= ($f['returnsRef'] ? '&' : '') . $f['name'] . " ] {\n";
    if (!$f['internal']) {
        $out .= "$indent  @@ {$f['file']} {$f['start']} - {$f['end']}\n";
    }
    if ($f['closure'] && !$f['internal']) {
        $variables = array_keys(static_variables($reference));
        if ($variables) {
            $out .= "\n$indent  - Bound Variables [" . count($variables) . "] {\n";
            foreach ($variables as $i => $name) {
                $out .= "$indent      Variable #$i [ \$$name ]\n";
            }
            $out .= "$indent  }\n";
        }
    }
    // A user function with no parameters and no return type says nothing here.
    $invoke = $f['class'] === 'Closure' && $f['name'] === '__invoke';
    if ($f['internal'] && !$invoke || $f['parameters'] || $f['return'] !== null || $f['tentative'] !== null) {
        $out .= "\n$indent  - Parameters [" . count($f['parameters']) . "] {\n";
        foreach ($f['parameters'] as $i => $parameter) {
            $parameter['reference'] = $reference;
            $out .= "$indent    " . parameter_string($parameter, $i, $f['internal']) . "\n";
        }
        $out .= "$indent  }\n";
    }
    if ($f['return'] !== null) {
        $out .= "$indent  - Return [ {$f['return']['text']} ]\n";
    } elseif ($f['tentative'] !== null) {
        $out .= "$indent  - Tentative return [ {$f['tentative']['text']} ]\n";
    }
    return "$out$indent}\n";
}

function property_string(\ReflectionProperty $property, string $indent): string
{
    $p = info($property);
    if ($p['dynamic']) {
        return "{$indent}Property [ <dynamic> public \$$property->name ]\n";
    }
    $modifiers = $p['modifiers'];
    $out = doc_line($p['doc'], $indent) . "{$indent}Property [ ";
    if ($modifiers & 64) $out .= 'abstract ';
    if ($modifiers & 32) $out .= 'final ';
    $out .= visibility_word($modifiers) . ' ';
    if ($modifiers & 4096) $out .= 'private(set) ';
    if ($modifiers & 2048) $out .= 'protected(set) ';
    if ($modifiers & 16) $out .= 'static ';
    if ($modifiers & 128) $out .= 'readonly ';
    if ($modifiers & 512) $out .= 'virtual ';
    if ($p['type'] !== null) $out .= $p['type']['text'] . ' ';
    $out .= '$' . $property->name;
    if ($p['hasDefault']) {
        $out .= ' = ' . format_value($property->getDefaultValue());
    }
    if ($p['getHook'] !== null || $p['setHook'] !== null) {
        $out .= ' {';
        if ($p['getHook'] !== null) $out .= $p['getHook'] ? ' final get;' : ' get;';
        if ($p['setHook'] !== null) $out .= $p['setHook'] ? ' final set;' : ' set;';
        $out .= ' }';
    }
    return "$out ]\n";
}

function class_constant_string(\ReflectionClassConstant $constant, string $indent): string
{
    $c = info($constant);
    $value = $constant->getValue();
    $type = $c['type']['text'] ?? value_type($value);
    $final = $c['modifiers'] & 32 ? 'final ' : '';
    return doc_line($c['doc'], $indent) . "{$indent}Constant [ $final" . visibility_word($c['modifiers'])
        . " $type {$constant->name} ] { " . constant_text($value) . " }\n";
}

function enum_case_string(\ReflectionClassConstant $case, string $indent): string
{
    $value = $case->getValue();
    $backing = $value instanceof \BackedEnum ? " = {$value->value}" : '';
    return doc_line(info($case)['doc'], $indent) . "{$indent}Case {$case->name}$backing\n";
}

/** A section of a class: `- Title [n] { ... }`. */
function section(string $title, array $items, string $indent, string $separator = ''): string
{
    $body = implode($separator, $items);
    return "\n$indent  - $title [" . count($items) . "] {" . $separator . "\n" . $body . "$indent  }\n";
}

function class_string(\ReflectionClass $class, ?object $object, string $indent): string
{
    $c = info($class);
    $name = $class->name;
    $sub = "$indent    ";
    $out = doc_line($c['doc'], $indent);
    if ($object !== null) {
        $out .= "{$indent}Object of class [ ";
    } else {
        $out .= $indent . ucfirst($c['kind']) . ' [ ';
    }
    $out .= $c['internal'] ? "<internal:{$c['extension']}> " : '<user> ';
    if ($name === 'Traversable' || in_array('Traversable', $c['interfaces'], true)
        || !$c['internal'] && array_filter((new \ReflectionClass($name))->getProperties(), fn ($p) => $p->getHooks() !== [])) $out .= '<iterateable> ';
    if ($c['kind'] === 'class') {
        if ($c['abstract']) $out .= 'abstract ';
        if ($c['final']) $out .= 'final ';
        if ($c['readonly']) $out .= 'readonly ';
    }
    $out .= "{$c['kind']} $name";
    if ($c['parent'] !== null) $out .= " extends {$c['parent']}";
    if ($c['backing'] !== null) $out .= ": {$c['backing']}";
    if ($c['interfaces']) {
        $out .= ($c['kind'] === 'interface' ? ' extends ' : ' implements ') . implode(', ', $c['interfaces']);
    }
    $out .= " ] {\n";
    if (!$c['internal']) {
        $out .= "$indent  @@ {$c['file']} {$c['start']}-{$c['end']}\n";
    }

    $cases = [];
    $constants = [];
    foreach ($class->getReflectionConstants() as $constant) {
        if ($constant->isEnumCase()) {
            $cases[] = enum_case_string($constant, $sub);
        } else {
            $constants[] = class_constant_string($constant, $sub);
        }
    }
    if ($cases) $out .= section('Enum cases', $cases, $indent);
    $out .= section('Constants', $constants, $indent);

    $static = [];
    $instance = [];
    foreach ($class->getProperties() as $property) {
        if (info($property)['dynamic']) continue;
        if ($property->isStatic()) {
            $static[] = property_string($property, $sub);
        } else {
            $instance[] = property_string($property, $sub);
        }
    }
    $staticMethods = [];
    $methods = [];
    foreach ($class->getMethods() as $method) {
        // Asked of this class, unless it is a parent's own: the prototype of
        // an inherited method may be an interface of this class.
        $asked = [$method->isPrivate() ? $method->class : $name, $method->name];
        $string = "\n" . function_string(function_info($asked), $name, $sub, [$method->class, $method->name]);
        if ($method->isStatic()) {
            $staticMethods[] = $string;
        } else {
            $methods[] = $string;
        }
    }

    $out .= section('Static properties', $static, $indent);
    $out .= "\n$indent  - Static methods [" . count($staticMethods) . "] {" . ($staticMethods ? implode('', $staticMethods) : "\n") . "$indent  }\n";
    $out .= section('Properties', $instance, $indent);
    if ($object !== null) {
        $dynamic = [];
        // A name a parent keeps to itself is left out here.
        $declared = \Reflection\Internal\properties($class->name);
        foreach ($class->getProperties() as $property) {
            if (info($property)['dynamic'] && !isset($declared[$property->name])) {
                $dynamic[] = property_string($property, $sub);
            }
        }
        $out .= section('Dynamic properties', $dynamic, $indent);
    }
    $out .= "\n$indent  - Methods [" . count($methods) . "] {" . ($methods ? implode('', $methods) : "\n") . "$indent  }\n";
    return "$out$indent}\n";
}

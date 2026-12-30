<?php
// The SPL classes keep their state in private properties. var_dump shows only
// the few that PHP shows, so each class hides the rest and names its own.

// The wrapping iterators mark their own state with two underscores.
function __spl_debug_iterator(object $iterator): array {
    $properties = get_mangled_object_vars($iterator);
    foreach (array_keys($properties) as $name) {
        if (str_contains($name, '__')) {
            unset($properties[$name]);
        }
    }
    return $properties;
}

function __spl_debug(object $object, string $class, array $hidden, array $shown): array {
    $properties = get_mangled_object_vars($object);
    foreach ($hidden as $name) {
        unset($properties["\0$class\0$name"], $properties["\0*\0$name"]);
    }
    foreach ($shown as $name => $value) {
        $properties["\0$class\0$name"] = $value;
    }
    return $properties;
}

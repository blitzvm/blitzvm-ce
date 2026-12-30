<?php
// ReflectionReference, ReflectionGenerator and ReflectionExtension.
//
// Follows the behaviour and messages of ext/reflection/php_reflection.c from
// php-src (PHP 8.6). Authors: Timm Friebe, George Schlossnagle, Andrei
// Zmievski, Marcus Boerger, Johannes Schlueter; Copyright © The PHP Group and
// Contributors. Licence: Modified BSD License (BSD-3-Clause).

final class ReflectionReference
{
    private function __construct() {}

    public static function fromArrayElement(array $array, string|int $key): ?ReflectionReference
    {
        if (!array_key_exists($key, $array)) {
            throw new ReflectionException('Array key not found');
        }
        $id = \Reflection\Internal\reference_id($array, $key);
        if ($id === null) {
            return null;
        }
        $reference = new ReflectionReference;
        \Reflection\Internal\set_state($reference, ['id' => $id]);
        return $reference;
    }

    public function getId(): string { return \Reflection\Internal\info($this)['id']; }
}

final class ReflectionFiber
{
    public function __construct(Fiber $fiber)
    {
        \Reflection\Internal\set_state($this, ['fiber' => $fiber]);
    }

    public function getFiber(): Fiber { return \Reflection\Internal\info($this)['fiber']; }

    public function getTrace(int $options = DEBUG_BACKTRACE_PROVIDE_OBJECT): array
    {
        $trace = $this->calls();
        foreach ($trace as &$frame) {
            if (!($options & DEBUG_BACKTRACE_PROVIDE_OBJECT)) {
                unset($frame['object']);
            }
            if ($options & DEBUG_BACKTRACE_IGNORE_ARGS) {
                unset($frame['args']);
            }
        }
        return $trace;
    }

    public function getExecutingFile(): ?string { return $this->executing('file'); }

    public function getExecutingLine(): ?int { return $this->executing('line'); }

    public function getCallable(): callable
    {
        $callable = \Reflection\Internal\fiber_callable($this->getFiber());
        if ($callable === null) {
            throw new Error('Cannot fetch the callable from a fiber that has terminated');
        }
        return $callable;
    }

    private function calls(): array
    {
        $trace = \Reflection\Internal\fiber_trace($this->getFiber());
        if ($trace === null) {
            throw new Error('Cannot fetch information from a fiber that has not been started or is terminated');
        }
        // Asked from inside the fiber, the question is a call of its own.
        if (strcasecmp($trace[0]['function'] ?? '', 'Reflection\\Internal\\fiber_trace') === 0) {
            array_shift($trace);
        }
        return $trace;
    }

    /** Where the innermost code of the script is: what the first call with a place says. */
    private function executing(string $key): mixed
    {
        foreach ($this->calls() as $frame) {
            if (isset($frame[$key])) {
                return $frame[$key];
            }
        }
        return null;
    }
}

final class ReflectionGenerator
{
    public function __construct(Generator $generator)
    {
        \Reflection\Internal\set_state($this, ['generator' => $generator]);
    }

    private function current(): array
    {
        return \Reflection\Internal\generator_info(\Reflection\Internal\info($this)['generator']);
    }

    /** The details that only a generator still running or suspended has. */
    private function live(): array
    {
        $current = $this->current();
        if ($current['finished']) {
            throw new ReflectionException('Cannot fetch information from a closed Generator');
        }
        return $current;
    }

    /** A call for each generator of a `yield from` chain, the innermost first. */
    public function getTrace(int $options = DEBUG_BACKTRACE_PROVIDE_OBJECT): array
    {
        $current = $this->live();
        $trace = [];
        // A generator is called from where the one delegating to it is.
        $caller = [];
        foreach ([$current, ...$current['delegated']] as $generator) {
            $frame = $caller;
            $function = $generator['function'];
            if ($function instanceof Closure) {
                $frame['function'] = (new ReflectionFunction($function))->name;
            } elseif (is_array($function)) {
                $frame['function'] = $function[1];
                $frame['class'] = $function[0];
                if ($generator['this'] !== null && $options & DEBUG_BACKTRACE_PROVIDE_OBJECT) {
                    $frame['object'] = $generator['this'];
                }
                $frame['type'] = $generator['this'] !== null ? '->' : '::';
            } else {
                $frame['function'] = $function;
            }
            if (!($options & DEBUG_BACKTRACE_IGNORE_ARGS)) {
                $frame['args'] = [];
            }
            array_unshift($trace, $frame);
            $caller = ['file' => $generator['file'], 'line' => $generator['line']];
        }
        return $trace;
    }

    public function getExecutingLine(): int { return $this->live()['line']; }
    public function getExecutingFile(): string { return $this->live()['file']; }
    public function getThis(): ?object { return $this->live()['this']; }
    public function getExecutingGenerator(): Generator { return $this->live()['leaf']; }
    public function isClosed(): bool { return $this->current()['finished']; }

    public function getFunction(): ReflectionFunctionAbstract
    {
        $function = $this->current()['function'];
        return is_array($function) ? new ReflectionMethod($function[0], $function[1]) : new ReflectionFunction($function);
    }
}

class ReflectionExtension implements Reflector
{
    public string $name;

    public function __construct(string $name)
    {
        foreach (get_loaded_extensions() as $extension) {
            if (strcasecmp($extension, $name) === 0) {
                $this->name = $extension;
                return;
            }
        }
        throw new ReflectionException("Extension \"$name\" does not exist");
    }

    public function getName(): string { return $this->name; }
    public function getVersion(): ?string { return PHP_VERSION; }
    public function isPersistent(): bool { return true; }
    public function isTemporary(): bool { return false; }

    /** @return list<string> */
    public function getClassNames(): array
    {
        $names = [];
        foreach ([...get_declared_classes(), ...get_declared_interfaces(), ...get_declared_traits()] as $class) {
            if ((new ReflectionClass($class))->getExtensionName() === $this->name) {
                $names[] = $class;
            }
        }
        if ($this->name === 'Reflection') {
            // The order `PHP_MINIT_FUNCTION(reflection)` registers them in.
            $names = array_values(array_intersect([
                'ReflectionException', 'Reflection', 'Reflector', 'ReflectionFunctionAbstract', 'ReflectionFunction',
                'ReflectionGenerator', 'ReflectionParameter', 'ReflectionType', 'ReflectionNamedType',
                'ReflectionUnionType', 'ReflectionIntersectionType', 'ReflectionMethod', 'ReflectionClass',
                'ReflectionObject', 'ReflectionProperty', 'ReflectionClassConstant', 'ReflectionExtension',
                'ReflectionZendExtension', 'ReflectionReference', 'ReflectionAttribute', 'ReflectionEnum',
                'ReflectionEnumUnitCase', 'ReflectionEnumBackedCase', 'ReflectionFiber', 'ReflectionConstant',
                'PropertyHookType',
            ], $names));
        }
        return $names;
    }

    public function getClasses(): array
    {
        $classes = [];
        foreach ($this->getClassNames() as $class) {
            $classes[$class] = \Reflection\Internal\class_reflector($class);
        }
        return $classes;
    }

    public function getFunctions(): array
    {
        $functions = [];
        foreach (get_extension_funcs($this->name) ?: [] as $function) {
            $functions[$function] = new ReflectionFunction($function);
        }
        return $functions;
    }

    public function getConstants(): array
    {
        return get_defined_constants(true)[$this->name] ?? [];
    }

    public function getDependencies(): array
    {
        $required = fn (string ...$names): array => array_fill_keys($names, 'Required');
        return match ($this->name) {
            'dom' => $required('libxml', 'lexbor') + ['domxml' => 'Conflicts'],
            'libxml', 'mysqlnd', 'openssl', 'sodium' => $required('standard'),
            'mbstring', 'pgsql', 'zip' => $required('pcre'),
            'mysqli' => $required('spl', 'mysqlnd'),
            'pdo', 'snmp' => $required('spl'),
            'pdo_sqlite', 'pdo_pgsql' => $required('pdo'),
            'pdo_mysql' => $required('pdo', 'mysqlnd'),
            'phar' => ['apc' => 'Optional', 'bz2' => 'Optional', 'openssl' => 'Optional', 'zlib' => 'Optional',
                'standard' => 'Optional'] + $required('hash', 'spl'),
            'simplexml' => $required('libxml', 'spl'),
            'soap' => $required('date', 'libxml') + ['session' => 'Optional'],
            'SPL' => $required('json'),
            'standard' => $required('random', 'uri') + ['session' => 'Optional'],
            'uri' => $required('lexbor'),
            'xml', 'xmlwriter' => $required('libxml'),
            'xmlreader', 'xsl' => $required('dom', 'libxml'),
            'exif' => $required('standard') + ['mbstring' => 'Optional'],
            default => [],
        };
    }

    public function getINIEntries(): array
    {
        $settings = @ini_get_all($this->name, false);
        return $settings ?: [];
    }

    public function info(): void
    {
        echo \Reflection\Internal\extension_section($this->name);
    }

    /** The head and the settings, as `_extension_string` begins. */
    public function __toString(): string
    {
        $settings = '';
        foreach (@ini_get_all($this->name) ?: [] as $name => $setting) {
            $access = $setting['access'] === INI_ALL ? 'ALL' : implode(',', array_keys(array_filter([
                'USER' => $setting['access'] & INI_USER,
                'PERDIR' => $setting['access'] & INI_PERDIR,
                'SYSTEM' => $setting['access'] & INI_SYSTEM,
            ])));
            $settings .= "    Entry [ $name <$access> ]\n      Current = '{$setting['local_value']}'\n";
            if ($setting['local_value'] !== $setting['global_value']) {
                $settings .= "      Default = '{$setting['global_value']}'\n";
            }
            $settings .= "    }\n";
        }
        if ($settings !== '') {
            $settings = "\n  - INI {\n$settings  }\n";
        }
        return "Extension [ <persistent> extension {$this->name} version " . ($this->getVersion() ?? '<no_version>') . " ] {\n$settings}\n";
    }
}

/**
 * `Zend OPcache` is the only Zend extension there can be, so what one says of
 * itself is written out here. Follows `ZEND_METHOD(ReflectionZendExtension, ...)`
 * and `_zend_extension_string` in php-src `ext/reflection/php_reflection.c`.
 */
class ReflectionZendExtension implements Reflector
{
    public string $name;

    public function __construct(string $name)
    {
        if (!in_array($name, get_loaded_extensions(true), true)) {
            throw new ReflectionException("Zend Extension \"$name\" does not exist");
        }
        $this->name = $name;
    }

    public function getName(): string { return $this->name; }
    public function getVersion(): string { return PHP_VERSION; }
    public function getAuthor(): string { return 'Zend by Perforce'; }
    public function getURL(): string { return 'https://www.zend.com/'; }
    public function getCopyright(): string { return 'Copyright ©'; }

    public function __toString(): string
    {
        return "Zend Extension [ {$this->getName()} {$this->getVersion()} {$this->getCopyright()} "
            . "by {$this->getAuthor()} <{$this->getURL()}> ]\n";
    }
}

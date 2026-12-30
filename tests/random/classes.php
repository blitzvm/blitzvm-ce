<?php
// Random classes and random operations on their properties, run by PHP and by
// blitz-core. A seed whose outputs differ is reported; the same seed always
// gives the same program.
//
//   tools/limit php8.6 -n tests/random/classes.php [first-seed [count [binary]]]
//   php8.6 -n tests/random/classes.php --show seed

const NAMES = ['p', 'q', 'r'];

function pick(array $choices): mixed
{
    return $choices[mt_rand(0, count($choices) - 1)];
}

function chance(int $percent): bool
{
    return mt_rand(1, 100) <= $percent;
}

/** One property declaration, and whether a subclass may declare the name again. */
function property(string $name, string $class): array
{
    $type = pick(['', '', 'int', 'string', '?int', 'array', 'mixed']);
    $default = match ($type) {
        '' => pick(['', ' = 1', ' = "s"', ' = [1]', ' = null']),
        'int', '?int' => pick(['', ' = 2']),
        'string' => pick(['', ' = "t"']),
        'array' => pick(['', ' = []']),
        'mixed' => pick(['', ' = 3']),
    };
    $visibility = pick(['public', 'public', 'protected', 'private', 'public private(set)', 'public protected(set)']);
    if ($type !== '' && str_contains($visibility, '(set)') === false && chance(12)) {
        return ["$visibility readonly $type \$$name;", $visibility === 'private'];
    }
    if ($type === '' && str_contains($visibility, '(set)')) {
        $type = 'mixed';
        $default = '';
    }
    if (chance(20)) {
        $hooks = pick([
            'get { echo "[get CLASS::NAME]"; return $this->NAME; } set { echo "[set CLASS::NAME]"; $this->NAME = $value; }',
            'get { echo "[get CLASS::NAME]"; return $this->NAME; }',
            'set { echo "[set CLASS::NAME]"; $this->NAME = $value; }',
            'get { echo "[virtual CLASS::NAME]"; return 7; }',
            '&get { echo "[ref get CLASS::NAME]"; return $this->NAME; }',
        ]);
        $hooks = str_replace(['CLASS', 'NAME'], [$class, $name], $hooks);
        if (str_contains($hooks, 'virtual') || str_contains($visibility, '(set)')) {
            $default = '';
        }
        return ["$visibility $type \$$name$default { $hooks }", $visibility === 'private'];
    }
    return ["$visibility $type \$$name$default;", $visibility === 'private'];
}

function magic(string $class): string
{
    $code = '';
    if (chance(30)) {
        $result = pick(['5', '"m"', '[2]', 'null', '$this->$n']);
        $code .= "    public function __get(\$n) { echo \"[__get $class \$n]\"; return $result; }\n";
    }
    if (chance(30)) {
        $body = pick(['', ' $this->$n = $v;']);
        $code .= "    public function __set(\$n, \$v) { echo \"[__set $class \$n]\";$body }\n";
    }
    if (chance(25)) {
        $result = pick(['true', 'false']);
        $code .= "    public function __isset(\$n) { echo \"[__isset $class \$n]\"; return $result; }\n";
    }
    if (chance(20)) {
        $body = pick(['', ' unset($this->$n);']);
        $code .= "    public function __unset(\$n) { echo \"[__unset $class \$n]\";$body }\n";
    }
    if (chance(20)) {
        $body = pick(['', ' $this->p = 16;', ' $this->q .= "c";', ' unset($this->r);']);
        $code .= "    public function __clone() { echo \"[__clone $class]\";$body }\n";
    }
    return $code;
}

/** One operation on \$o, a statement. */
function operation(): string
{
    $name = pick(NAMES);
    $place = "\$o->$name";
    return pick([
        "var_dump($place);",
        "$place = 4;",
        "$place = 'w';",
        "$place = null;",
        "var_dump(isset($place));",
        "var_dump(empty($place));",
        "var_dump(isset($place" . "[0]));",
        "unset($place);",
        "$place++;",
        "$place += 2;",
        "$place .= 'z';",
        "$place" . "[] = 6;",
        "$place" . "['k'] = 8;",
        "unset($place" . "[0]);",
        "\$x = &$place; \$x = 9; unset(\$x);",
        "var_dump($place ?? 'none');",
        "$place ??= 11;",
        "foreach (\$o as \$k => \$v) { echo \$k, '=', gettype(\$v), ' '; }",
        "var_dump(\$o);",
        "var_dump((array) \$o);",
        "var_dump(get_object_vars(\$o));",
        "echo json_encode(\$o), \"\\n\";",
        "\$o = clone \$o;",
        "var_dump(property_exists(\$o, '$name'));",
        "foreach ($place as \$v) { var_dump(\$v); }",
        "foreach ($place as &\$v) { \$v = 1; } unset(\$v);",
        "[$place] = [12];",
        "$place = &\$y; \$y = 13; unset(\$y);",
        "{$place}->z = 1;",
        "array_push($place, 5);",
        "sort($place); var_dump($place);",
        "preg_match('/./', 'ab', $place);",
        "\$a = [&$place]; \$a[0] = 14; unset(\$a);",
        "[&\$z] = $place; \$z = 15; unset(\$z);",
        "var_export(\$o); print_r(\$o); echo \"\\n\";",
        "\$o = unserialize(serialize(\$o));",
        "\$o = clone(\$o, ['$name' => 3]);",
        "var_dump(\$o == clone \$o, \$o?->$name);",
        "var_dump((new ReflectionProperty(get_class(\$o), '$name'))->isInitialized(\$o));",
        "var_dump(array_key_exists('$name', (array) \$o), count(get_object_vars(\$o)));",
    ]);
}

function program(int $seed): string
{
    mt_srand($seed);
    $code = "<?php\nerror_reporting(E_ALL);\n"
        . "set_error_handler(function (\$n, \$m) { echo \"(\$n: \$m)\\n\"; return true; });\n";
    $again = [];
    foreach (['A' => '', 'B' => ' extends A'] as $class => $extends) {
        $attribute = chance(20) ? "#[AllowDynamicProperties]\n" : '';
        $code .= "{$attribute}class $class$extends {\n";
        foreach (NAMES as $name) {
            if (chance(55) && ($again[$name] ?? true)) {
                [$declaration, $again[$name]] = property($name, $class);
                $code .= "    $declaration\n";
            }
        }
        $code .= magic($class);
        $code .= "    public function run$class(Closure \$f, \$o) { return \$f(\$o); }\n}\n";
    }
    $code .= '$o = new ' . pick(['A', 'B', 'B']) . ";\n";
    for ($i = 0, $count = mt_rand(4, 14); $i < $count; $i++) {
        $operation = operation();
        // From outside, or from the scope of one of the classes.
        $scope = pick(['', '', 'A', 'B']);
        $call = $scope === ''
            ? $operation
            : "\$o = Closure::bind(function (\$o) { $operation return \$o; }, null, '$scope')(\$o);";
        $code .= "echo \"#$i $scope\\n\"; try { $call } catch (Throwable \$e) { echo get_class(\$e), ': ', \$e->getMessage(), \"\\n\"; }\n";
    }
    return $code . "var_dump(\$o);\n";
}

/** What a program prints, with what differs between the two removed. */
function output(string $binary, string $file): string
{
    $command = 'timeout 10 ' . escapeshellarg($binary) . ' -n ' . escapeshellarg($file) . ' 2>&1';
    return (string) shell_exec($command);
}

if (($argv[1] ?? '') === '--show') {
    echo program((int) $argv[2]);
    exit;
}
$first = (int) ($argv[1] ?? 1);
$count = (int) ($argv[2] ?? 200);
$binary = $argv[3] ?? __DIR__ . '/../../target/debug/blitz-core';
$file = tempnam(sys_get_temp_dir(), 'classes');
$differing = [];
for ($seed = $first; $seed < $first + $count; $seed++) {
    file_put_contents($file, program($seed));
    if (output(PHP_BINARY, $file) !== output($binary, $file)) {
        $differing[] = $seed;
    }
}
unlink($file);
echo count($differing), " of $count differ", $differing ? ': ' . implode(' ', $differing) : '', "\n";

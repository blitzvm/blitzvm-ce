<?php
// Prints byte_tables.rs and case_tables.rs, the tables of this folder, from
// what the mbstring extension of the PHP that runs it does. Run it as
//
//     php8.6 -n -d extension=mbstring print_tables.php [folder]
//
// It writes both files into the folder, which is this one when none is given.

mb_substitute_character('none');

/** The lines of a list, a few items on each. */
function lines(array $items, int $perLine): string
{
    $out = '';
    foreach (array_chunk($items, $perLine) as $chunk) {
        $out .= '    ' . implode(', ', $chunk) . ",\n";
    }
    return $out;
}

/** The single-byte character sets: the code points of the bytes 0x80 to 0xFF. */
function byteTables(): string
{
    $sets = [
        'ISO-8859-2', 'ISO-8859-3', 'ISO-8859-4', 'ISO-8859-5', 'ISO-8859-6',
        'ISO-8859-7', 'ISO-8859-8', 'ISO-8859-9', 'ISO-8859-10', 'ISO-8859-13',
        'ISO-8859-14', 'ISO-8859-15', 'ISO-8859-16', 'Windows-1251',
        'Windows-1252', 'Windows-1254', 'CP866', 'CP850', 'KOI8-R', 'KOI8-U',
        'ArmSCII-8',
    ];
    $out = "//! The upper half of each single-byte character set: the code point of the\n"
        . "//! bytes 0x80 to 0xFF, 0 for a byte without one. Printed from PHP itself.\n"
        . "//! To print it again: `php8.6 -n -d extension=mbstring print_tables.php`.\n\n";
    foreach ($sets as $set) {
        $codes = [];
        for ($byte = 0x80; $byte <= 0xFF; $byte++) {
            $wide = mb_convert_encoding(chr($byte), 'UTF-32BE', $set);
            $codes[] = sprintf('0x%04X', $wide === '' ? 0 : unpack('N', $wide)[1]);
        }
        $name = strtoupper(str_replace('-', '_', $set));
        $out .= "pub const $name: [u16; 128] = [\n" . lines($codes, 8) . "];\n";
    }
    return $out;
}

/** Every code point that is a character, as its number and its UTF-8 bytes. */
function characters(): Generator
{
    for ($code = 0; $code <= 0x10FFFF; $code++) {
        if ($code < 0xD800 || $code > 0xDFFF) {
            yield $code => mb_chr($code, 'UTF-8');
        }
    }
}

/** A table of the characters that `$mode` does not convert as `$usual` does. */
function mappings(string $name, int $mode, int $usual, bool $simple): string
{
    $items = [];
    foreach (characters() as $code => $char) {
        $to = mb_convert_case($char, $mode, 'UTF-8');
        if ($to === mb_convert_case($char, $usual, 'UTF-8')) {
            continue;
        }
        if ($simple) {
            $value = sprintf('0x%X', mb_ord($to, 'UTF-8'));
        } else {
            $value = '"';
            foreach (mb_str_split($to, 1, 'UTF-8') as $part) {
                $value .= sprintf('\\u{%X}', mb_ord($part, 'UTF-8'));
            }
            $value .= '"';
        }
        $items[] = sprintf('(0x%X, %s)', $code, $value);
    }
    $type = $simple ? 'u32' : "&str";
    return "pub const $name: &[(u32, $type)] = &[\n" . lines($items, 4) . "];\n";
}

/** A table of the ranges of characters for which `$has` is true. */
function ranges(string $name, Closure $has): string
{
    $ranges = [];
    foreach (characters() as $code => $char) {
        if (!$has($char)) {
            continue;
        }
        $last = count($ranges) - 1;
        if ($last >= 0 && $ranges[$last][1] === $code - 1) {
            $ranges[$last][1] = $code;
        } else {
            $ranges[] = [$code, $code];
        }
    }
    $items = array_map(fn($range) => sprintf('(0x%X, 0x%X)', ...$range), $ranges);
    return "pub const $name: &[(u32, u32)] = &[\n" . lines($items, 4) . "];\n";
}

/** Whether title case leaves an `a` after `$before` small: the word goes on. */
function goesOn(string $before): bool
{
    return str_ends_with(mb_convert_case($before . 'a', MB_CASE_TITLE, 'UTF-8'), 'a');
}

function caseTables(): string
{
    return "//! Character properties and the case mappings the Rust library does not have,\n"
        . "//! printed from PHP itself.\n"
        . "//! To print it again: `php8.6 -n -d extension=mbstring print_tables.php`.\n\n"
        . mappings('TITLE', MB_CASE_TITLE, MB_CASE_UPPER, false)
        . mappings('FOLD', MB_CASE_FOLD, MB_CASE_LOWER, false)
        . mappings('SIMPLE_UPPER', MB_CASE_UPPER_SIMPLE, MB_CASE_UPPER, true)
        . mappings('SIMPLE_LOWER', MB_CASE_LOWER_SIMPLE, MB_CASE_LOWER, true)
        . mappings('SIMPLE_TITLE', MB_CASE_TITLE_SIMPLE, MB_CASE_UPPER_SIMPLE, true)
        . mappings('SIMPLE_FOLD', MB_CASE_FOLD_SIMPLE, MB_CASE_LOWER_SIMPLE, true)
        . "\n/// Characters two columns wide.\n"
        . ranges('WIDE', fn($char) => mb_strwidth($char, 'UTF-8') === 2)
        . "\n/// Characters after which a word goes on: title case does not start again.\n"
        . ranges('IN_WORD', fn($char) => goesOn('a' . $char))
        . "/// Letters that have a case.\n"
        . ranges('CASED', fn($char) => goesOn($char));
}

$folder = $argv[1] ?? __DIR__;
file_put_contents("$folder/byte_tables.rs", byteTables());
file_put_contents("$folder/case_tables.rs", caseTables());

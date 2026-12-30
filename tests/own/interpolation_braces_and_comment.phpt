--TEST--
${ } with space inside is an expression; an unclosed comment is named
--FILE--
<?php
$dir = 'd';
if ("$dir/*" !== 'd/*' || "$dir/**/x" !== 'd/**/x') {
    echo "lost\n";
}
set_error_handler(function ($level, $message) { echo $message, "\n"; });
foreach (['return "${a}";', 'return "${a[0]}";', 'return "${ a }";', 'return "${a }";', 'y&/*', 'y&/**'] as $code) {
    try {
        $a = 'b';
        defined('a') || define('a', 'a');
        eval($code);
    } catch (ParseError $e) {
        echo $e->getMessage(), "\n";
    }
}
trait T {
    private function f() {}
    public final function g() {}
}
eval('class C { use T { f as final; g as private; } }');
?>
--EXPECTF--
Using ${var} in strings is deprecated, use {$var} instead
Using ${var} in strings is deprecated, use {$var} instead
Using ${expr} (variable variables) in strings is deprecated, use {${expr}} instead
Using ${expr} (variable variables) in strings is deprecated, use {${expr}} instead
Unterminated comment starting line 1
Unterminated comment starting line 1

Warning: Private methods cannot be final as they are never overridden by other classes in %s on line %d

--TEST--
PhpToken::tokenize() is one call in a trace
--EXTENSIONS--
tokenizer
--FILE--
<?php
try {
    PhpToken::tokenize('<?php function', TOKEN_PARSE);
} catch (ParseError $e) {
    foreach ($e->getTrace() as $call) {
        echo $call['class'], $call['type'], $call['function'], "\n";
    }
}
var_dump(function_exists('__token_get_all'), in_array('__token_get_all', get_defined_functions()['internal']));
?>
--EXPECT--
PhpToken::tokenize
bool(false)
bool(false)

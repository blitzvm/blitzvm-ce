--TEST--
token_get_all, token_name and PhpToken
--FILE--
<?php
$code = '<?php /** d */ yield from $a; "x $b->c {$d[0]}"; (int) $e; A\\B::class; ?>t';
foreach (token_get_all($code) as $token) {
    echo is_array($token) ? token_name($token[0]) . ' ' . $token[1] : $token, '|';
}
echo "\n";
foreach (PhpToken::tokenize("<?php\necho 1;") as $token) {
    echo $token->getTokenName(), ':', $token->line, ':', $token->pos, ' ';
}
?>
--EXPECT--
T_OPEN_TAG <?php |T_DOC_COMMENT /** d */|T_WHITESPACE  |T_YIELD_FROM yield from|T_WHITESPACE  |T_VARIABLE $a|;|T_WHITESPACE  |"|T_ENCAPSED_AND_WHITESPACE x |T_VARIABLE $b|T_OBJECT_OPERATOR ->|T_STRING c|T_ENCAPSED_AND_WHITESPACE  |T_CURLY_OPEN {|T_VARIABLE $d|[|T_LNUMBER 0|]|}|"|;|T_WHITESPACE  |T_INT_CAST (int)|T_WHITESPACE  |T_VARIABLE $e|;|T_WHITESPACE  |T_NAME_QUALIFIED A\B|T_DOUBLE_COLON ::|T_CLASS class|;|T_WHITESPACE  |T_CLOSE_TAG ?>|T_INLINE_HTML t|
T_OPEN_TAG:1:0 T_ECHO:2:6 T_WHITESPACE:2:10 T_LNUMBER:2:11 ;:2:12

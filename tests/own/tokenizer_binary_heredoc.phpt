--TEST--
A heredoc may have an upper case binary prefix
--FILE--
<?php
foreach (PhpToken::tokenize("<?php B<<<'S'\nS;") as $token) {
    echo $token->getTokenName(), "\n";
}
--EXPECT--
T_OPEN_TAG
T_START_HEREDOC
T_END_HEREDOC
;

//! Each case is the message and line `php -l` gives for the source.

use blitz_syntax::{ErrorKind, parse};

#[track_caller]
fn rejects(source: &str, message: &str, line: u32) {
    let error = parse(source.as_bytes()).expect_err("PHP rejects this");
    assert_eq!(String::from_utf8_lossy(&error.message), message);
    assert_eq!(error.line, line);
}

#[track_caller]
fn accepts(source: &str) {
    if let Err(error) = parse(source.as_bytes()) {
        panic!("{source}: {error}");
    }
}

#[test]
fn unexpected_tokens_are_named_as_php_names_them() {
    rejects(
        "<?php echo 1 2;",
        "syntax error, unexpected integer \"2\", expecting \",\" or \";\"",
        1,
    );
    rejects(
        "<?php\n$a = 1\n$b = 2;",
        "syntax error, unexpected variable \"$b\"",
        3,
    );
    rejects(
        "<?php class { }",
        "syntax error, unexpected token \"{\", expecting identifier",
        1,
    );
    rejects(
        "<?php $x = [1 2];",
        "syntax error, unexpected integer \"2\", expecting \"]\"",
        1,
    );
}

#[test]
fn the_scanner_matches_brackets() {
    rejects("<?php {", "Unclosed '{'", 1);
    rejects("<?php }", "Unmatched '}'", 1);
    rejects("<?php $a = [1, 2) ;", "Unclosed '[' does not match ')'", 1);
    rejects("<?php if (1) {\n", "Unclosed '{' on line 1", 2);
}

#[test]
fn unterminated_comments_and_strings() {
    rejects("<?php /* abc", "Unterminated comment starting line 1", 1);
    rejects(
        "<?php $a = \"abc",
        "syntax error, unexpected end of file, expecting variable or \"${\" or \"{$\"",
        1,
    );
}

#[test]
fn heredoc_indentation() {
    rejects(
        "<?php echo <<<END\n a\n  END;\n",
        "Invalid body indentation level (expecting an indentation level of at least 2)",
        2,
    );
    accepts("<?php echo <<<END\n  a\n\n  {$b}\n  END;\n");
}

#[test]
fn rules_of_the_grammar() {
    rejects("<?php 1 = 2;", "syntax error, unexpected token \"=\"", 1);
    rejects("<?php isset();", "syntax error, unexpected token \")\"", 1);
    rejects(
        "<?php static $a, ;",
        "syntax error, unexpected token \";\", expecting variable",
        1,
    );
    rejects(
        "<?php const exit = 1;",
        "syntax error, unexpected token \"exit\", expecting identifier",
        1,
    );
    rejects(
        "<?php new A->b;",
        "syntax error, unexpected token \"->\"",
        1,
    );
    accepts("<?php new A()->b; new A::$b; new $a->b; list($a) = $b; [, $a] = $b; (void) f();");
    accepts("<?php function readonly() {} namespace\\f(); foreach ($a as &$v) {}");
}

#[test]
fn errors_php_raises_while_parsing_are_fatal() {
    let error = parse(b"<?php if (1) { __halt_compiler(); }").expect_err("not at the top");
    assert_eq!(error.kind, ErrorKind::Compile);
    accepts("<?php __halt_compiler(); {");
    rejects(
        "<?php namespace A {\n__halt_compiler();\n",
        "Unclosed '{' on line 1",
        2,
    );
}

#[test]
fn deprecated_casts_warn() {
    let program = parse(b"<?php\n(integer) $a;").expect("valid");
    assert_eq!(program.warnings.len(), 1);
    assert_eq!(program.warnings[0].line, 2);
}

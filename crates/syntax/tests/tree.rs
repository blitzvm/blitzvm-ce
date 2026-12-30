//! What the syntax tree keeps.

use blitz_syntax::ast::{ClassRef, ExprKind, FunctionDecl, NewClass, Stmt, StmtKind};
use blitz_syntax::parse;

fn statements(source: &str) -> Vec<Stmt> {
    parse(source.as_bytes()).expect("valid PHP").statements
}

fn functions(statements: &[Stmt]) -> Vec<&FunctionDecl> {
    statements
        .iter()
        .filter_map(|statement| match &statement.kind {
            StmtKind::Function(function) => Some(function.as_ref()),
            _ => None,
        })
        .collect()
}

/// The resolved name of each class made with `new`.
fn instantiated(statements: &[Stmt]) -> Vec<String> {
    statements
        .iter()
        .filter_map(|statement| {
            let StmtKind::Expression(expr) = &statement.kind else {
                return None;
            };
            let ExprKind::New {
                class: NewClass::Ref(ClassRef::Name(name)),
                ..
            } = &expr.kind
            else {
                return None;
            };
            Some(String::from_utf8_lossy(&name.resolved).into_owned())
        })
        .collect()
}

#[test]
fn class_names_are_resolved() {
    let tree = statements("<?php namespace A\\B; use X\\Y as Z; new Z\\W; new C; new \\D;");
    assert_eq!(instantiated(&tree), ["X\\Y\\W", "A\\B\\C", "D"]);
}

#[test]
fn lines_are_those_of_the_source() {
    let tree = statements("<?php\n\nfunction f() {\n}\n");
    assert_eq!((tree[0].span.line, tree[0].span.end_line), (3, 4));
}

#[test]
fn doc_comments_go_to_the_next_declaration() {
    let tree = statements(
        "<?php /** one */ function a() {} function b() {}
         if (1) { /** two */ } function c() {}",
    );
    let comments: Vec<Option<&[u8]>> = functions(&tree)
        .iter()
        .map(|f| f.doc_comment.as_deref())
        .collect();
    assert_eq!(comments, [Some(&b"/** one */"[..]), None, None]);
}

#[test]
fn strings_are_bytes_with_escapes_applied() {
    let tree = parse(b"<?php echo \"\\x41\xff\";")
        .expect("valid PHP")
        .statements;
    let StmtKind::Echo(values) = &tree[0].kind else {
        panic!("not an echo");
    };
    assert!(matches!(&values[0].kind, ExprKind::String(bytes) if bytes == b"A\xff"));
}

//! CSS selectors: \`querySelector\`, \`querySelectorAll\`, \`matches\` and \`closest\`.
//!
//! Which selectors there are, what each one matches and how a bad one is
//! reported follow PHP, whose ext/dom uses the Lexbor selector engine
//! (Apache-2.0, Copyright Alexander Borisov) as adapted for libxml2 by Nora
//! Dossche (ext/dom/lexbor/selectors-adapted). The code here is written anew.

use blitz_libxml::{Node, NodeType};

use crate::builtin::Args;
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::Value;

use super::super::collections::List;
use super::super::{DomError, Methods, settings, this_node, wrap, wrap_option};
use super::{folds_case, is_html_element, raise};

#[derive(Debug, PartialEq, Clone)]
enum Token {
    Ident(String),
    /// A name followed by \`(\`.
    Function(String),
    Hash(String),
    String(String),
    Number(String),
    /// Text that is a token of CSS but never part of a selector.
    Other(String),
    Delim(char),
    Space,
    End,
}

/// Why a selector list is refused.
enum Refusal {
    Unexpected(Token),
    Unsupported(String),
    Empty(String),
    /// A selector that is understood but cannot be matched against.
    Column,
    Blank,
    UnfinishedFunction,
}

type Parsed<T> = std::result::Result<T, Refusal>;

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic()
        || c == '_'
        || matches!(c as u32,
            0xB7 | 0xC0..=0xD6 | 0xD8..=0xF6 | 0xF8..=0x37D | 0x37F..=0x1FFF | 0x200C..=0x200D
            | 0x203F..=0x2040 | 0x2070..=0x218F | 0x2C00..=0x2FEF | 0x3001..=0xD7FF
            | 0xF900..=0xFDCF | 0xFDF0..=0xFFFD | 0x10000..)
}

fn is_name(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == '-'
}

struct Lexer {
    chars: Vec<char>,
    at: usize,
}

impl Lexer {
    fn peek(&self, offset: usize) -> char {
        self.chars.get(self.at + offset).copied().unwrap_or('\0')
    }

    fn escape_at(&self, offset: usize) -> bool {
        self.peek(offset) == '\\' && self.peek(offset + 1) != '\n'
    }

    fn starts_name(&self) -> bool {
        match self.peek(0) {
            '-' => is_name_start(self.peek(1)) || self.peek(1) == '-' || self.escape_at(1),
            c => is_name_start(c) || self.escape_at(0),
        }
    }

    /// The character an escape stands for; \`at\` is past the backslash.
    fn escaped(&mut self) -> char {
        let mut code = 0;
        let mut digits = 0;
        while digits < 6
            && let Some(digit) = self.peek(0).to_digit(16)
        {
            code = code * 16 + digit;
            digits += 1;
            self.at += 1;
        }
        if digits > 0 {
            if self.peek(0).is_ascii_whitespace() {
                self.at += 1;
            }
            return char::from_u32(code).filter(|&c| c != '\0').unwrap_or('\u{FFFD}');
        }
        let c = self.chars.get(self.at).copied().unwrap_or('\u{FFFD}');
        self.at += 1;
        c
    }

    fn name(&mut self) -> String {
        let mut name = String::new();
        loop {
            if self.escape_at(0) {
                self.at += 1;
                name.push(self.escaped());
            } else if is_name(self.peek(0)) {
                name.push(self.peek(0));
                self.at += 1;
            } else {
                return name;
            }
        }
    }

    fn number(&mut self) -> Option<String> {
        let sign = usize::from(matches!(self.peek(0), '+' | '-'));
        let digit = self.peek(sign).is_ascii_digit();
        let fraction = self.peek(sign) == '.' && self.peek(sign + 1).is_ascii_digit();
        if !digit && !fraction {
            return None;
        }
        let start = self.at;
        self.at += sign;
        while self.peek(0).is_ascii_digit() {
            self.at += 1;
        }
        if self.peek(0) == '.' && self.peek(1).is_ascii_digit() {
            self.at += 1;
            while self.peek(0).is_ascii_digit() {
                self.at += 1;
            }
        }
        let mut text: String = self.chars[start..self.at].iter().collect();
        if let Some(rest) = text.strip_prefix('.') {
            text = format!("0.{rest}");
        }
        if self.peek(0) == '%' {
            self.at += 1;
            text.push('%');
        } else if self.starts_name() {
            text.push_str(&self.name());
        }
        Some(text)
    }

    fn comment(&mut self) -> bool {
        if self.peek(0) != '/' || self.peek(1) != '*' {
            return false;
        }
        self.at += 2;
        while self.at < self.chars.len() && !(self.peek(0) == '*' && self.peek(1) == '/') {
            self.at += 1;
        }
        self.at = (self.at + 2).min(self.chars.len());
        true
    }

    fn token(&mut self) -> Token {
        while self.comment() {}
        if self.at >= self.chars.len() {
            return Token::End;
        }
        let c = self.peek(0);
        if c.is_ascii_whitespace() {
            while self.peek(0).is_ascii_whitespace() {
                self.at += 1;
            }
            return Token::Space;
        }
        if let Some(number) = self.number() {
            return Token::Number(number);
        }
        for marker in ["<!--", "-->"] {
            if marker.chars().enumerate().all(|(i, m)| self.peek(i) == m) {
                self.at += marker.len();
                return Token::Other(marker.to_string());
            }
        }
        if self.starts_name() {
            let name = self.name();
            if self.peek(0) != '(' {
                return Token::Ident(name);
            }
            self.at += 1;
            if !name.eq_ignore_ascii_case("url") {
                return Token::Function(name);
            }
            let start = self.at;
            while self.at < self.chars.len() && self.peek(0) != ')' {
                self.at += 1;
            }
            let inside: String = self.chars[start..self.at].iter().collect();
            self.at += 1;
            return Token::Other(format!("url({inside})"));
        }
        self.at += 1;
        match c {
            '"' | '\'' => {
                let mut text = String::new();
                loop {
                    match self.peek(0) {
                        _ if self.at >= self.chars.len() => break,
                        q if q == c => {
                            self.at += 1;
                            break;
                        }
                        '\\' => {
                            self.at += 1;
                            if self.peek(0) == '\n' {
                                self.at += 1;
                            } else {
                                text.push(self.escaped());
                            }
                        }
                        other => {
                            text.push(other);
                            self.at += 1;
                        }
                    }
                }
                Token::String(text)
            }
            '#' if is_name(self.peek(0)) || self.escape_at(0) => Token::Hash(self.name()),
            '@' if self.starts_name() => Token::Other(format!("@{}", self.name())),
            _ => Token::Delim(c),
        }
    }
}

fn tokens(text: &str) -> Vec<Token> {
    let mut lexer = Lexer { chars: text.chars().collect(), at: 0 };
    let mut tokens = Vec::new();
    loop {
        let token = lexer.token();
        let end = token == Token::End;
        tokens.push(token);
        if end {
            return tokens;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Combinator {
    Descendant,
    Child,
    Next,
    Following,
}

/// Compound selectors from left to right, each with what joins it to the one
/// before it. The first has a combinator only inside \`:has\`.
struct Complex(Vec<(Combinator, Vec<Simple>)>);

enum Test {
    Present,
    Equals,
    Includes,
    Dash,
    Prefix,
    Suffix,
    Substring,
}

enum Simple {
    Universal,
    Type(String),
    Id(String),
    Class(String),
    Attribute { name: String, test: Test, value: String, insensitive: bool },
    Pseudo(Pseudo),
}

enum Pseudo {
    Never,
    Blank,
    Checked,
    Disabled,
    Enabled,
    Empty,
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    Link,
    Optional,
    Required,
    PlaceholderShown,
    ReadOnly,
    ReadWrite,
    Root,
    Is(Vec<Complex>),
    Not(Vec<Complex>),
    Has(Vec<Complex>),
    Nth { a: i64, b: i64, from_end: bool, of_type: bool, of: Vec<Complex> },
}

/// Pseudo-classes and pseudo-elements CSS has but nothing here can answer.
const UNSUPPORTED: &[&str] = &[
    "default", "focus-visible", "focus-within", "fullscreen", "future", "in-range", "indeterminate",
    "invalid", "local-link", "out-of-range", "past", "scope", "target", "target-within",
    "user-invalid", "valid", "visited", "warning",
];

const PSEUDO_ELEMENTS: &[&str] = &[
    "after", "backdrop", "before", "first-letter", "first-line", "grammar-error",
    "inactive-selection", "marker", "placeholder", "selection", "spelling-error", "target-text",
];

struct Parser {
    tokens: Vec<Token>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.at.min(self.tokens.len() - 1)]
    }

    fn next(&mut self) -> Token {
        let token = self.peek().clone();
        self.at += 1;
        token
    }

    fn space(&mut self) -> bool {
        let mut any = false;
        while *self.peek() == Token::Space {
            self.at += 1;
            any = true;
        }
        any
    }

    fn eat(&mut self, c: char) -> bool {
        let found = *self.peek() == Token::Delim(c);
        if found {
            self.at += 1;
        }
        found
    }

    fn unexpected<T>(&self) -> Parsed<T> {
        Err(Refusal::Unexpected(self.peek().clone()))
    }

    /// Whether a list ends here: at the end of the text, which closes whatever
    /// is open, or at the \`)\` of the function the list is in.
    fn closes(&self, nested: bool) -> bool {
        match self.peek() {
            Token::End => true,
            Token::Delim(')') => nested,
            _ => false,
        }
    }

    fn list(&mut self, nested: bool, relative: bool) -> Parsed<Vec<Complex>> {
        let mut list = Vec::new();
        loop {
            list.push(self.complex(nested, relative)?);
            if !self.eat(',') {
                return Ok(list);
            }
        }
    }

    /// The list of \`:is\`, \`:where\` and \`:has\`, which drops what it cannot read.
    fn forgiving_list(&mut self, relative: bool) -> Parsed<Vec<Complex>> {
        if *self.peek() == Token::End {
            return self.unexpected();
        }
        let mut list = Vec::new();
        let mut first = None;
        loop {
            match self.complex(true, relative) {
                Ok(complex) => list.push(complex),
                Err(refusal @ (Refusal::Column | Refusal::Blank)) => return Err(refusal),
                Err(refusal) => {
                    // What is wrong with the first item is reported if none is good.
                    if !matches!(refusal, Refusal::Unexpected(Token::Delim(')'))) {
                        first.get_or_insert(refusal);
                    }
                    let mut depth = 0;
                    loop {
                        match self.peek() {
                            Token::End => break,
                            Token::Delim(',' | ')') if depth == 0 => break,
                            Token::Function(_) | Token::Delim('(' | '[') => depth += 1,
                            Token::Delim(')' | ']') => depth -= 1,
                            _ => {}
                        }
                        self.at += 1;
                    }
                }
            }
            if !self.eat(',') {
                return match first {
                    Some(refusal) if list.is_empty() => Err(refusal),
                    _ => Ok(list),
                };
            }
        }
    }

    fn complex(&mut self, nested: bool, relative: bool) -> Parsed<Complex> {
        let mut parts = Vec::new();
        self.space();
        let mut combinator = Combinator::Descendant;
        if relative {
            combinator = self.combinator().unwrap_or(Combinator::Descendant);
            self.space();
        }
        loop {
            parts.push((combinator, self.compound()?));
            let spaced = self.space();
            if self.closes(nested) || *self.peek() == Token::Delim(',') {
                return Ok(Complex(parts));
            }
            if *self.peek() == Token::Delim('|') && self.tokens.get(self.at + 1) == Some(&Token::Delim('|')) {
                return Err(Refusal::Column);
            }
            combinator = match self.combinator() {
                Some(combinator) => combinator,
                None if spaced => Combinator::Descendant,
                None => return self.unexpected(),
            };
            self.space();
        }
    }

    fn combinator(&mut self) -> Option<Combinator> {
        let combinator = match self.peek() {
            Token::Delim('>') => Combinator::Child,
            Token::Delim('+') => Combinator::Next,
            Token::Delim('~') => Combinator::Following,
            _ => return None,
        };
        self.at += 1;
        Some(combinator)
    }

    fn compound(&mut self) -> Parsed<Vec<Simple>> {
        let mut simples = Vec::new();
        // A type selector, with a namespace prefix that PHP disregards.
        match self.peek().clone() {
            Token::Ident(name) => {
                self.at += 1;
                simples.push(self.after_prefix(Simple::Type(name))?);
            }
            Token::Delim('*') => {
                self.at += 1;
                simples.push(self.after_prefix(Simple::Universal)?);
            }
            Token::Delim('|') => simples.push(self.after_prefix(Simple::Universal)?),
            _ => {}
        }
        loop {
            match self.peek().clone() {
                Token::Hash(name) => {
                    if name.starts_with(|c: char| !is_name(c)) {
                        return self.unexpected();
                    }
                    self.at += 1;
                    simples.push(Simple::Id(name));
                }
                Token::Delim('.') => {
                    self.at += 1;
                    match self.peek().clone() {
                        Token::Ident(name) => simples.push(Simple::Class(name)),
                        _ => return self.unexpected(),
                    }
                    self.at += 1;
                }
                Token::Delim('[') => {
                    self.at += 1;
                    simples.push(self.attribute()?);
                }
                Token::Delim(':') => {
                    self.at += 1;
                    simples.push(Simple::Pseudo(self.pseudo()?));
                }
                _ if simples.is_empty() => return self.unexpected(),
                _ => return Ok(simples),
            }
        }
    }

    fn after_prefix(&mut self, first: Simple) -> Parsed<Simple> {
        if *self.peek() != Token::Delim('|') {
            return Ok(first);
        }
        self.at += 1;
        match self.next() {
            Token::Ident(name) => Ok(Simple::Type(name)),
            Token::Delim('*') => Ok(Simple::Universal),
            other => Err(Refusal::Unexpected(other)),
        }
    }

    fn attribute(&mut self) -> Parsed<Simple> {
        self.space();
        self.eat('|');
        let Token::Ident(mut name) = self.peek().clone() else {
            return self.unexpected();
        };
        self.at += 1;
        if *self.peek() == Token::Delim('|') && matches!(self.tokens.get(self.at + 1), Some(Token::Ident(_))) {
            self.at += 1;
            if let Token::Ident(local) = self.next() {
                name = local;
            }
        }
        self.space();
        let test = match self.peek() {
            Token::Delim(']') | Token::End => Test::Present,
            Token::Delim('=') => Test::Equals,
            Token::Delim('~') => Test::Includes,
            Token::Delim('|') => Test::Dash,
            Token::Delim('^') => Test::Prefix,
            Token::Delim('$') => Test::Suffix,
            Token::Delim('*') => Test::Substring,
            _ => return self.unexpected(),
        };
        let mut value = String::new();
        let mut insensitive = false;
        if !matches!(test, Test::Present) {
            if !matches!(test, Test::Equals) {
                self.at += 1;
                if *self.peek() != Token::Delim('=') {
                    return self.unexpected();
                }
            }
            self.at += 1;
            self.space();
            value = match self.peek().clone() {
                Token::Ident(text) | Token::String(text) => text,
                _ => return self.unexpected(),
            };
            self.at += 1;
            self.space();
            if let Token::Ident(flag) = self.peek()
                && (flag == "i" || flag == "s")
            {
                insensitive = flag == "i";
                self.at += 1;
                self.space();
            }
        }
        // Unlike a function, an open bracket is not closed by the end of the text.
        if !self.eat(']') {
            return self.unexpected();
        }
        Ok(Simple::Attribute { name, test, value, insensitive })
    }

    fn close(&mut self) -> Parsed<()> {
        self.space();
        if *self.peek() == Token::End || self.eat(')') { Ok(()) } else { self.unexpected() }
    }

    fn pseudo(&mut self) -> Parsed<Pseudo> {
        if self.eat(':') {
            let Token::Ident(name) = self.peek().clone() else {
                return self.unexpected();
            };
            let lower = name.to_ascii_lowercase();
            return match PSEUDO_ELEMENTS.contains(&lower.as_str()) {
                true => Err(Refusal::Unsupported(name)),
                false => self.unexpected(),
            };
        }
        match self.peek().clone() {
            Token::Ident(name) => {
                let pseudo = match name.to_ascii_lowercase().as_str() {
                    "active" | "current" | "focus" | "hover" => Pseudo::Never,
                    "blank" => Pseudo::Blank,
                    "checked" => Pseudo::Checked,
                    "disabled" => Pseudo::Disabled,
                    "enabled" => Pseudo::Enabled,
                    "empty" => Pseudo::Empty,
                    "first-child" => Pseudo::FirstChild,
                    "last-child" => Pseudo::LastChild,
                    "only-child" => Pseudo::OnlyChild,
                    "first-of-type" => Pseudo::FirstOfType,
                    "last-of-type" => Pseudo::LastOfType,
                    "only-of-type" => Pseudo::OnlyOfType,
                    "any-link" | "link" => Pseudo::Link,
                    "optional" => Pseudo::Optional,
                    "required" => Pseudo::Required,
                    "placeholder-shown" => Pseudo::PlaceholderShown,
                    "read-only" => Pseudo::ReadOnly,
                    "read-write" => Pseudo::ReadWrite,
                    "root" => Pseudo::Root,
                    lower if UNSUPPORTED.contains(&lower) => return Err(Refusal::Unsupported(name)),
                    _ => return self.unexpected(),
                };
                self.at += 1;
                Ok(pseudo)
            }
            Token::Function(name) => self.function(&name),
            _ => self.unexpected(),
        }
    }

    fn function(&mut self, name: &str) -> Parsed<Pseudo> {
        let lower = name.to_ascii_lowercase();
        let known = matches!(
            lower.as_str(),
            "current" | "is" | "where" | "not" | "has" | "nth-child" | "nth-last-child" | "nth-of-type"
                | "nth-last-of-type" | "lexbor-contains" | "dir" | "lang" | "nth-col" | "nth-last-col"
        );
        if !known {
            return self.unexpected();
        }
        self.at += 1;
        self.space();
        if *self.peek() == Token::Delim(')') {
            return Err(Refusal::Empty(lower));
        }
        let pseudo = match lower.as_str() {
            "dir" | "lang" | "nth-col" | "nth-last-col" => return Err(Refusal::Unsupported(lower)),
            "is" | "where" | "current" | "has" => {
                let has = lower == "has";
                let list = self.forgiving_list(has)?;
                if list.is_empty() {
                    return Err(Refusal::Empty(lower));
                }
                if has { Pseudo::Has(list) } else { Pseudo::Is(list) }
            }
            "not" => match self.list(true, false) {
                Err(Refusal::Unexpected(Token::Delim(')'))) => return Err(Refusal::Empty(lower)),
                list => Pseudo::Not(list?),
            },
            "lexbor-contains" => {
                while !matches!(self.peek(), Token::Delim(')') | Token::End) {
                    self.at += 1;
                }
                Pseudo::Never
            }
            _ => self.nth(&lower)?,
        };
        self.close()?;
        Ok(pseudo)
    }

    /// \`An+B\`, with \`of S\` for the two that count children.
    fn nth(&mut self, name: &str) -> Parsed<Pseudo> {
        let of_type = name.ends_with("of-type");
        let mut text = String::new();
        let mut of = Vec::new();
        let first = self.peek().clone();
        loop {
            match self.peek().clone() {
                Token::Delim(')') => break,
                Token::End => return Err(Refusal::UnfinishedFunction),
                Token::Ident(word) if word.eq_ignore_ascii_case("of") => {
                    self.at += 1;
                    self.space();
                    if matches!(self.peek(), Token::End | Token::Delim(')')) {
                        return Err(Refusal::UnfinishedFunction);
                    }
                    of = self.list(true, false)?;
                    break;
                }
                Token::Ident(word) => text.push_str(&word),
                Token::Number(number) => text.push_str(&number),
                Token::Delim(c @ ('+' | '-')) => text.push(c),
                Token::Space => text.push(' '),
                other => return Err(Refusal::Unexpected(other)),
            }
            self.at += 1;
            if *self.peek() == Token::End {
                break;
            }
        }
        let Some((a, b)) = parse_nth(&text) else {
            return Err(Refusal::Unexpected(first));
        };
        Ok(Pseudo::Nth { a, b, from_end: name.starts_with("nth-last"), of_type, of })
    }
}

/// The \`a\` and \`b\` of an \`An+B\` argument.
fn parse_nth(text: &str) -> Option<(i64, i64)> {
    let text: String = text.split_ascii_whitespace().collect::<String>().to_ascii_lowercase();
    match text.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    let Some((a, b)) = text.split_once('n') else {
        return Some((0, text.parse().ok()?));
    };
    let a = match a {
        "" | "+" => 1,
        "-" => -1,
        a => a.parse().ok()?,
    };
    let b = match b {
        "" => 0,
        b if b.starts_with(['+', '-']) => b.parse().ok()?,
        _ => return None,
    };
    Some((a, b))
}

fn parse(text: &[u8]) -> Parsed<Vec<Complex>> {
    let text = String::from_utf8_lossy(text);
    let mut parser = Parser { tokens: tokens(&text), at: 0 };
    let list = parser.list(false, false)?;
    match parser.peek() {
        Token::End => Ok(list),
        _ => parser.unexpected(),
    }
}

fn describe(token: &Token) -> String {
    match token {
        Token::Ident(text) | Token::Number(text) | Token::Other(text) => text.clone(),
        Token::Function(name) => format!("{name}("),
        Token::Hash(name) => format!("#{name}"),
        Token::String(text) => format!("\"{text}\""),
        Token::Delim(c) => c.to_string(),
        Token::Space => " ".to_string(),
        Token::End => "END-OF-FILE".to_string(),
    }
}

/// What the matching of one call goes by.
struct Matcher {
    /// Ids and classes are without regard to case in a document in quirks mode.
    quirks: bool,
    /// \`:blank\` was asked of an element.
    blank: std::cell::Cell<bool>,
}

fn parent_element(node: &Node) -> Option<Node> {
    node.parent().filter(|p| p.kind() == NodeType::Element)
}

fn previous_element(node: &Node) -> Option<Node> {
    std::iter::successors(node.previous_sibling(), Node::previous_sibling).find(|n| n.kind() == NodeType::Element)
}

fn next_element(node: &Node) -> Option<Node> {
    std::iter::successors(node.next_sibling(), Node::next_sibling).find(|n| n.kind() == NodeType::Element)
}

/// The elements below \`root\`, in document order.
fn descendants(root: &Node, found: &mut Vec<Node>) {
    for child in root.children() {
        if child.kind() == NodeType::Element {
            found.push(child.clone());
            descendants(&child, found);
        }
    }
}

fn same_type(a: &Node, b: &Node) -> bool {
    a.name() == b.name() && a.ns().map(|ns| ns.href) == b.ns().map(|ns| ns.href)
}

fn named(element: &Node, name: &str) -> bool {
    element.name() == name.as_bytes()
}

/// The attribute in no namespace that a selector calls \`name\`.
fn attribute(element: &Node, name: &str) -> Option<Vec<u8>> {
    let name = match folds_case(element) {
        true => name.to_ascii_lowercase(),
        false => name.to_string(),
    };
    let found = element.attributes().into_iter().find(|a| a.name() == name.as_bytes() && a.ns().is_none())?;
    Some(found.content())
}

fn has(element: &Node, name: &str) -> bool {
    attribute(element, name).is_some()
}

/// The attributes whose values HTML compares without regard to case.
fn folds_value(name: &str) -> bool {
    const NAMES: &str = " accept accept-charset align alink axis bgcolor charset checked clear codetype color \
        compact declare defer dir direction disabled enctype face frame hreflang http-equiv lang language link \
        media method multiple nohref noresize noshade nowrap readonly rel rev rules scope scrolling selected \
        shape target text type valign valuetype vlink ";
    NAMES.contains(&format!(" {} ", name.to_ascii_lowercase()))
}

fn test_value(test: &Test, actual: &[u8], wanted: &[u8], insensitive: bool) -> bool {
    let fold = |bytes: &[u8]| if insensitive { bytes.to_ascii_lowercase() } else { bytes.to_vec() };
    let (actual, wanted) = (fold(actual), fold(wanted));
    match test {
        Test::Present => true,
        Test::Equals => actual == wanted,
        Test::Includes => !wanted.is_empty() && actual.split(u8::is_ascii_whitespace).any(|w| w == wanted),
        Test::Dash => actual.strip_prefix(&wanted[..]).is_some_and(|rest| rest.is_empty() || rest[0] == b'-'),
        Test::Prefix => !wanted.is_empty() && actual.starts_with(&wanted),
        Test::Suffix => !wanted.is_empty() && actual.ends_with(&wanted),
        Test::Substring => !wanted.is_empty() && actual.windows(wanted.len()).any(|w| w == wanted),
    }
}

/// An HTML element named one of \`names\`.
fn html_named(element: &Node, names: &[&str]) -> bool {
    is_html_element(element) && names.iter().any(|name| named(element, name))
}

/// HTML's idea of a disabled element.
fn disabled(element: &Node) -> bool {
    if !is_html_element(element) {
        return false;
    }
    if has(element, "disabled")
        && html_named(element, &["button", "input", "select", "textarea", "optgroup", "fieldset"])
    {
        return true;
    }
    if !named(element, "fieldset") {
        return false;
    }
    // Inside a disabled fieldset, outside that one's first legend.
    let mut above = parent_element(element);
    while let Some(fieldset) = above {
        if html_named(&fieldset, &["fieldset"]) && has(&fieldset, "disabled") {
            let legend = fieldset.children().into_iter().find(|c| html_named(c, &["legend"]));
            if let Some(legend) = legend {
                return !legend.contains(element);
            }
        }
        above = parent_element(&fieldset);
    }
    false
}

fn read_write(element: &Node) -> bool {
    if !is_html_element(element) {
        return false;
    }
    if named(element, "input") || named(element, "textarea") {
        return !has(element, "readonly") && !has(element, "disabled");
    }
    attribute(element, "contenteditable").is_some_and(|value| value != b"false")
}

impl Matcher {
    fn new(context: &Node) -> Matcher {
        Matcher { quirks: settings(context).quirks.get(), blank: Default::default() }
    }

    fn any(&self, element: &Node, list: &[Complex]) -> bool {
        list.iter().any(|complex| self.complex(element, &complex.0, None))
    }

    /// Whether \`element\` matches \`parts\`; with an \`anchor\`, the first of them
    /// must also be joined to it.
    fn complex(&self, element: &Node, parts: &[(Combinator, Vec<Simple>)], anchor: Option<&Node>) -> bool {
        let Some(((combinator, compound), before)) = parts.split_last() else {
            return false;
        };
        if !compound.iter().all(|simple| self.simple(element, simple)) {
            return false;
        }
        // What stands to the left of \`element\` under the combinator.
        let step = match combinator {
            Combinator::Descendant | Combinator::Child => parent_element,
            Combinator::Next | Combinator::Following => previous_element,
        };
        let once = matches!(combinator, Combinator::Child | Combinator::Next);
        if before.is_empty() {
            let Some(anchor) = anchor else {
                return true;
            };
            let mut candidate = step(element);
            while let Some(other) = candidate {
                if other == *anchor {
                    return true;
                }
                candidate = if once { None } else { step(&other) };
            }
            return false;
        }
        let mut candidate = step(element);
        while let Some(other) = candidate {
            if self.complex(&other, before, anchor) {
                return true;
            }
            candidate = if once { None } else { step(&other) };
        }
        false
    }

    fn has(&self, anchor: &Node, complex: &Complex) -> bool {
        let mut candidates = Vec::new();
        descendants(anchor, &mut candidates);
        if matches!(complex.0.first(), Some((Combinator::Next | Combinator::Following, _))) {
            let mut sibling = next_element(anchor);
            while let Some(element) = sibling {
                candidates.push(element.clone());
                descendants(&element, &mut candidates);
                sibling = next_element(&element);
            }
        }
        candidates.iter().any(|c| self.complex(c, &complex.0, Some(anchor)))
    }

    fn equal(&self, a: &[u8], b: &[u8]) -> bool {
        if self.quirks { a.eq_ignore_ascii_case(b) } else { a == b }
    }

    fn simple(&self, element: &Node, simple: &Simple) -> bool {
        match simple {
            Simple::Universal => true,
            Simple::Type(name) => match folds_case(element) {
                true => element.name() == name.to_ascii_lowercase().as_bytes(),
                false => named(element, name),
            },
            Simple::Id(id) => attribute(element, "id").is_some_and(|v| self.equal(&v, id.as_bytes())),
            Simple::Class(class) => attribute(element, "class")
                .is_some_and(|v| v.split(u8::is_ascii_whitespace).any(|w| self.equal(w, class.as_bytes()))),
            Simple::Attribute { name, test, value, insensitive } => attribute(element, name).is_some_and(|actual| {
                let insensitive = *insensitive || folds_value(name) && folds_case(element);
                test_value(test, &actual, value.as_bytes(), insensitive)
            }),
            Simple::Pseudo(pseudo) => self.pseudo(element, pseudo),
        }
    }

    fn pseudo(&self, element: &Node, pseudo: &Pseudo) -> bool {
        let first = || previous_element(element).is_none();
        let last = || next_element(element).is_none();
        let first_of_type =
            || !std::iter::successors(previous_element(element), previous_element).any(|e| same_type(element, &e));
        let last_of_type =
            || !std::iter::successors(next_element(element), next_element).any(|e| same_type(element, &e));
        match pseudo {
            Pseudo::Never => false,
            Pseudo::Blank => {
                self.blank.set(true);
                false
            }
            Pseudo::Checked => {
                if html_named(element, &["input"]) {
                    let kind = attribute(element, "type").unwrap_or_default().to_ascii_lowercase();
                    (kind == b"checkbox" || kind == b"radio") && has(element, "checked")
                } else {
                    html_named(element, &["option"]) && has(element, "selected")
                }
            }
            Pseudo::Disabled => disabled(element),
            Pseudo::Enabled => !disabled(element),
            Pseudo::Empty => {
                element.children().iter().all(|c| matches!(c.kind(), NodeType::Comment | NodeType::Pi))
            }
            Pseudo::FirstChild => first(),
            Pseudo::LastChild => last(),
            Pseudo::OnlyChild => first() && last(),
            Pseudo::FirstOfType => first_of_type(),
            Pseudo::LastOfType => last_of_type(),
            Pseudo::OnlyOfType => first_of_type() && last_of_type(),
            Pseudo::Link => html_named(element, &["a", "area"]) && has(element, "href"),
            Pseudo::Optional => html_named(element, &["input", "select", "textarea"]) && !has(element, "required"),
            Pseudo::Required => html_named(element, &["input", "select", "textarea"]) && has(element, "required"),
            Pseudo::PlaceholderShown => {
                html_named(element, &["input", "textarea"]) && has(element, "placeholder")
            }
            Pseudo::ReadOnly => !read_write(element),
            Pseudo::ReadWrite => read_write(element),
            Pseudo::Root => element.parent().is_some_and(|p| {
                matches!(p.kind(), NodeType::Fragment | NodeType::Document | NodeType::HtmlDocument)
            }),
            Pseudo::Is(list) => self.any(element, list),
            Pseudo::Not(list) => !self.any(element, list),
            Pseudo::Has(list) => list.iter().any(|complex| self.has(element, complex)),
            Pseudo::Nth { a, b, from_end, of_type, of } => {
                let counts = |other: &Node| match of_type {
                    true => same_type(element, other),
                    false => of.is_empty() || self.any(other, of),
                };
                if !counts(element) {
                    return false;
                }
                let step = if *from_end { next_element } else { previous_element };
                let index = 1 + std::iter::successors(step(element), step).filter(|e| counts(e)).count() as i64;
                // Is there an n from 0 on with index = a*n + b?
                let rest = index.saturating_sub(*b);
                match *a {
                    0 => rest == 0,
                    a => rest % a == 0 && rest / a >= 0,
                }
            }
        }
    }
}

/// The selector list of a call's first argument, or the exception it earns.
fn selectors(interp: &Interp, args: &Args) -> Result<Vec<Complex>> {
    parse(&args.str(0)).map_err(|refusal| refused(interp, args, refusal))
}

fn refused(interp: &Interp, args: &Args, refusal: Refusal) -> Unwind {
    let message = match refusal {
        Refusal::Unexpected(token) => format!("Unexpected token: {}", describe(&token)),
        Refusal::Unsupported(name) => format!("Not supported: {name}"),
        Refusal::Empty(name) => format!("Pseudo function can't be empty: {name}()"),
        Refusal::UnfinishedFunction => "End Of File in pseudo function".to_string(),
        Refusal::Column => {
            let function = &args.function.name;
            return interp.value_error(format!(
                "{function}(): Argument #1 ($selectors) contains an unsupported selector"
            ));
        }
        Refusal::Blank => {
            return raise(
                interp,
                DomError::NotSupported,
                ":blank selector is not implemented because CSSWG has not yet decided its semantics \
                 (https://github.com/w3c/csswg-drafts/issues/1967)",
            );
        }
    };
    raise(interp, DomError::Syntax, &format!("Invalid selector (Selectors. {message})"))
}

/// The elements below \`root\` that match, the first only if \`one\`.
fn find(interp: &Interp, args: &Args, root: &Node, one: bool) -> Result<Vec<Node>> {
    let list = selectors(interp, args)?;
    let matcher = Matcher::new(root);
    let mut candidates = Vec::new();
    descendants(root, &mut candidates);
    let mut found = Vec::new();
    for element in candidates {
        let matched = matcher.any(&element, &list);
        if matcher.blank.get() {
            return Err(refused(interp, args, Refusal::Blank));
        }
        if matched {
            found.push(element);
            if one {
                break;
            }
        }
    }
    Ok(found)
}

fn query_selector(interp: &Interp, args: &mut Args) -> Result<Value> {
    let root = this_node(interp, args)?;
    let found = find(interp, args, &root, true)?;
    wrap_option(interp, found.into_iter().next())
}

fn query_selector_all(interp: &Interp, args: &mut Args) -> Result<Value> {
    let root = this_node(interp, args)?;
    let found = find(interp, args, &root, false)?;
    let values = found.iter().map(|node| wrap(interp, node)).collect::<Result<Vec<_>>>()?;
    List::object_as(interp, List::Fixed(values), b"Dom\\NodeList")
}

/// The nearest of the element and its ancestors that matches.
fn nearest(interp: &Interp, args: &Args, element: Node, itself_only: bool) -> Result<Option<Node>> {
    let list = selectors(interp, args)?;
    let matcher = Matcher::new(&element);
    let mut next = Some(element);
    while let Some(element) = next {
        let matched = matcher.any(&element, &list);
        if matcher.blank.get() {
            return Err(refused(interp, args, Refusal::Blank));
        }
        if matched {
            return Ok(Some(element));
        }
        next = if itself_only { None } else { parent_element(&element) };
    }
    Ok(None)
}

fn matches_selector(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    Ok(Value::Bool(nearest(interp, args, element, true)?.is_some()))
}

fn closest(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let found = nearest(interp, args, element, false)?;
    wrap_option(interp, found)
}

pub(super) fn methods(table: &mut Methods) {
    let parents: &[&str] = &["Dom\\Element", "Dom\\Document", "Dom\\DocumentFragment"];
    table.add(parents, "querySelector", query_selector);
    table.add(parents, "querySelectorAll", query_selector_all);
    let element: &[&str] = &["Dom\\Element"];
    table.add(element, "matches", matches_selector);
    table.add(element, "closest", closest);
}

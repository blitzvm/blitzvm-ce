//! The declarations of C that `FFI::cdef` and `FFI::type` take.
//!
//! Follows the grammar of php-src ext/ffi/ffi.g and the type rules of ffi.c
//! (BSD-3-Clause, The PHP Group and Contributors; see
//! THIRD_PARTY_NOTICES.md).

use super::types::{self, Body, CType, Field, Function, Integer, Kind, Record, Type};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone)]
pub enum Symbol {
    /// An enumerator.
    Constant(i64),
    Variable(Type),
    Function(Type),
}

#[derive(Clone)]
pub enum Tag {
    Struct(Rc<Record>),
    Union(Rc<Record>),
    Enum(Type),
}

/// What has been declared so far.
#[derive(Clone, Default)]
pub struct Declarations {
    pub typedefs: IndexMap<String, Type>,
    pub tags: IndexMap<String, Tag>,
    pub symbols: IndexMap<String, Symbol>,
    /// The names `__asm__` gives in the library.
    pub aliases: IndexMap<String, String>,
}

/// Why the text is not a declaration.
pub struct Error(pub String);

type Parsed<T> = Result<T, Error>;

#[derive(Clone, PartialEq, Debug)]
enum Token {
    Name(String),
    Number(i64),
    Text(String),
    Punct(&'static str),
    End,
}

const PUNCTUATION: &[&str] = &[
    "...", "<<", ">>", "<=", ">=", "==", "!=", "&&", "||", "(", ")", "[", "]", "{", "}", ",", ";", ":", "*", "=",
    "+", "-", "/", "%", "<", ">", "&", "|", "^", "~", "!", "?", ".",
];

fn tokens(code: &[u8]) -> Parsed<Vec<(Token, usize)>> {
    let mut list = Vec::new();
    let (mut at, mut line) = (0, 1);
    while at < code.len() {
        let byte = code[at];
        let rest = &code[at..];
        if byte == b'\n' {
            line += 1;
            at += 1;
        } else if byte.is_ascii_whitespace() {
            at += 1;
        } else if rest.starts_with(b"//") || byte == b'#' {
            // A line of the preprocessor is passed over like a comment.
            while at < code.len() && code[at] != b'\n' {
                at += 1;
            }
        } else if rest.starts_with(b"/*") {
            at += 2;
            while at < code.len() && !code[at..].starts_with(b"*/") {
                line += (code[at] == b'\n') as usize;
                at += 1;
            }
            at += 2;
        } else if byte.is_ascii_alphabetic() || byte == b'_' {
            let length = rest.iter().take_while(|&&b| b.is_ascii_alphanumeric() || b == b'_').count();
            list.push((Token::Name(String::from_utf8_lossy(&rest[..length]).into_owned()), line));
            at += length;
        } else if byte.is_ascii_digit() {
            let length = rest.iter().take_while(|&&b| b.is_ascii_alphanumeric() || b == b'.').count();
            let text = String::from_utf8_lossy(&rest[..length]).to_ascii_lowercase();
            let digits = text.trim_end_matches(['u', 'l']);
            let value = if let Some(hex) = digits.strip_prefix("0x") {
                u64::from_str_radix(hex, 16)
            } else if let Some(binary) = digits.strip_prefix("0b") {
                u64::from_str_radix(binary, 2)
            } else if digits.len() > 1 && digits.starts_with('0') {
                u64::from_str_radix(&digits[1..], 8)
            } else {
                digits.parse()
            };
            let value = value.map_err(|_| Error(format!("Unsupported number '{text}' at line {line}")))?;
            list.push((Token::Number(value as i64), line));
            at += length;
        } else if byte == b'"' || byte == b'\'' {
            let mut text = Vec::new();
            at += 1;
            while at < code.len() && code[at] != byte {
                if code[at] == b'\\' && at + 1 < code.len() {
                    at += 1;
                    text.push(match code[at] {
                        b'n' => b'\n',
                        b't' => b'\t',
                        b'r' => b'\r',
                        b'0' => 0,
                        other => other,
                    });
                } else {
                    text.push(code[at]);
                }
                at += 1;
            }
            at += 1;
            if byte == b'"' {
                list.push((Token::Text(String::from_utf8_lossy(&text).into_owned()), line));
            } else {
                list.push((Token::Number(text.first().map_or(0, |&b| b as i8 as i64)), line));
            }
        } else {
            let Some(punct) = PUNCTUATION.iter().find(|p| rest.starts_with(p.as_bytes())) else {
                return Err(Error(format!("unexpected character '{}' at line {line}", byte as char)));
            };
            list.push((Token::Punct(punct), line));
            at += punct.len();
        }
    }
    list.push((Token::End, line));
    Ok(list)
}

/// What the specifiers before the declarators said.
struct Specifiers {
    type_: Type,
    typedef: bool,
    packed: bool,
    align: Option<usize>,
    /// `static`, `auto` or `register`: names no symbol of the library.
    local: bool,
    /// `extern`: a variable may be of a type not yet complete.
    external: bool,
}

struct Parser<'a> {
    tokens: Vec<(Token, usize)>,
    at: usize,
    declarations: &'a mut Declarations,
    depth: usize,
    /// The size `__attribute__((mode(...)))` asks of the declaration's type.
    mode: Option<usize>,
}

fn builtin(name: &str) -> Option<Type> {
    Some(match name {
        "int8_t" => types::integer(1, true),
        "uint8_t" => types::integer(1, false),
        "int16_t" => types::integer(2, true),
        "uint16_t" => types::integer(2, false),
        "int32_t" => types::integer(4, true),
        "uint32_t" => types::integer(4, false),
        "int64_t" | "intptr_t" | "ssize_t" | "ptrdiff_t" | "off_t" => types::integer(8, true),
        "uint64_t" | "uintptr_t" | "size_t" => types::integer(8, false),
        "va_list" | "__builtin_va_list" | "__gnuc_va_list" => types::pointer(types::of(Kind::Void)),
        _ => return None,
    })
}

const IGNORED: &[&str] = &[
    "volatile", "__volatile__", "restrict", "__restrict", "__restrict__", "inline", "__inline", "__inline__",
    "__extension__", "extern", "static", "auto", "register", "_Noreturn", "__cdecl", "__stdcall", "__fastcall",
    "__thiscall", "__vectorcall", "_Nonnull", "_Nullable",
];

const TYPE_WORDS: &[&str] = &[
    "void", "char", "short", "int", "long", "signed", "__signed__", "unsigned", "float", "double", "bool", "_Bool",
    "struct", "union", "enum", "const", "__const", "__const__", "typedef", "__attribute__", "__attribute",
    "__declspec", "_Complex",
];

impl Parser<'_> {
    fn peek(&self) -> &Token {
        &self.tokens[self.at].0
    }

    fn line(&self) -> usize {
        self.tokens[self.at].1
    }

    fn next(&mut self) -> Token {
        let token = self.tokens[self.at].0.clone();
        if self.at + 1 < self.tokens.len() {
            self.at += 1;
        }
        token
    }

    fn eat(&mut self, punct: &str) -> bool {
        if matches!(self.peek(), Token::Punct(p) if *p == punct) {
            self.next();
            return true;
        }
        false
    }

    fn found(&self) -> String {
        match self.peek() {
            Token::Name(name) => name.clone(),
            Token::Number(n) => n.to_string(),
            Token::Text(text) => format!("\"{text}\""),
            Token::Punct(p) => p.to_string(),
            Token::End => "<EOF>".to_string(),
        }
    }

    fn expected(&self, what: &str) -> Error {
        Error(format!("{what} expected, got '{}' at line {}", self.found(), self.line()))
    }

    fn fail<T>(&self, message: &str) -> Parsed<T> {
        Err(Error(format!("{message} at line {}", self.line())))
    }

    fn expect(&mut self, punct: &str) -> Parsed<()> {
        if self.eat(punct) { Ok(()) } else { Err(self.expected(&format!("'{punct}'"))) }
    }

    fn is_type_name(&self, name: &str) -> bool {
        TYPE_WORDS.contains(&name)
            || IGNORED.contains(&name)
            || self.declarations.typedefs.contains_key(name)
            || builtin(name).is_some()
    }

    fn starts_type(&self) -> bool {
        matches!(self.peek(), Token::Name(name) if self.is_type_name(name))
    }

    /// Passes over a parenthesised group.
    fn skip_group(&mut self) -> Parsed<()> {
        self.expect("(")?;
        let mut depth = 1;
        while depth > 0 {
            match self.next() {
                Token::Punct("(") => depth += 1,
                Token::Punct(")") => depth -= 1,
                Token::End => return Err(self.expected("')'")),
                _ => {}
            }
        }
        Ok(())
    }

    /// `__attribute__`, `__declspec` and `__asm__`: notes the ones that
    /// change a layout or a name.
    fn attributes(&mut self, packed: &mut bool, align: &mut Option<usize>, alias: &mut Option<String>) -> Parsed<()> {
        loop {
            let Token::Name(name) = self.peek() else { return Ok(()) };
            match name.as_str() {
                "__attribute__" | "__attribute" => {
                    self.next();
                    self.expect("(")?;
                    self.expect("(")?;
                    while !self.eat(")") {
                        match self.next() {
                            Token::Name(word) => match word.trim_matches('_') {
                                "packed" => *packed = true,
                                "mode" => {
                                    self.expect("(")?;
                                    let Token::Name(mode) = self.next() else {
                                        return Err(self.expected("<identifier>"));
                                    };
                                    self.mode = Some(match mode.trim_matches('_') {
                                        "QI" => 1,
                                        "HI" => 2,
                                        "SI" | "SF" => 4,
                                        "DI" | "DF" => 8,
                                        _ => return self.fail("Unsupported attribute mode"),
                                    });
                                    self.expect(")")?;
                                }
                                "aligned" => {
                                    if self.eat("(") {
                                        *align = Some(self.expression()? as usize);
                                        self.expect(")")?;
                                    } else {
                                        *align = Some(16);
                                    }
                                }
                                _ => {
                                    if matches!(self.peek(), Token::Punct("(")) {
                                        self.skip_group()?;
                                    }
                                }
                            },
                            Token::End => return Err(self.expected("')'")),
                            _ => {}
                        }
                    }
                    self.expect(")")?;
                }
                "__declspec" => {
                    self.next();
                    self.expect("(")?;
                    while !self.eat(")") {
                        match self.next() {
                            Token::Name(word) if word == "align" => {
                                self.expect("(")?;
                                *align = Some(self.expression()? as usize);
                                self.expect(")")?;
                            }
                            Token::End => return Err(self.expected("')'")),
                            _ => {
                                if matches!(self.peek(), Token::Punct("(")) {
                                    self.skip_group()?;
                                }
                            }
                        }
                    }
                }
                "__asm__" | "__asm" | "asm" => {
                    self.next();
                    self.expect("(")?;
                    let mut text = String::new();
                    while let Token::Text(part) = self.peek() {
                        text.push_str(part);
                        self.next();
                    }
                    self.expect(")")?;
                    *alias = Some(text);
                }
                _ => return Ok(()),
            }
        }
    }

    fn specifiers(&mut self) -> Parsed<Specifiers> {
        let (mut typedef, mut is_const, mut packed, mut align) = (false, false, false, None);
        let (mut local, mut external) = (false, false);
        let mut named: Option<Type> = None;
        let (mut shorts, mut longs) = (0, 0);
        let mut sign = None;
        let mut base: Option<&str> = None;
        loop {
            let Token::Name(name) = self.peek().clone() else { break };
            let counted = shorts + longs > 0 || sign.is_some() || base.is_some() || named.is_some();
            match name.as_str() {
                "typedef" => typedef = true,
                "static" | "auto" | "register" => local = true,
                "extern" => external = true,
                "_Atomic" => {}
                "_Alignas" => {
                    self.next();
                    let asked = self.alignment_of_group()?;
                    align = align.max(Some(asked));
                    continue;
                }
                "const" | "__const" | "__const__" => is_const = true,
                "__attribute__" | "__attribute" | "__declspec" => {
                    self.attributes(&mut packed, &mut align, &mut None)?;
                    continue;
                }
                "void" | "char" | "int" | "float" | "double" | "bool" | "_Bool" => {
                    if base.is_some() || named.is_some() {
                        return self.fail("Unsupported type specifier combination");
                    }
                    base = Some(match name.as_str() {
                        "void" => "void",
                        "char" => "char",
                        "int" => "int",
                        "float" => "float",
                        "double" => "double",
                        _ => "bool",
                    });
                }
                "short" => shorts += 1,
                "long" => longs += 1,
                "signed" | "__signed__" => sign = Some(true),
                "unsigned" => sign = Some(false),
                "_Complex" => return self.fail("Unsupported type _Complex"),
                "struct" | "union" => {
                    if counted {
                        return self.fail("Unsupported type specifier combination");
                    }
                    self.next();
                    named = Some(self.record(name == "union")?);
                    continue;
                }
                "enum" => {
                    if counted {
                        return self.fail("Unsupported type specifier combination");
                    }
                    self.next();
                    named = Some(self.enumeration()?);
                    continue;
                }
                word if IGNORED.contains(&word) => {}
                word => {
                    if counted {
                        break;
                    }
                    let Some(type_) = self.declarations.typedefs.get(word).cloned().or_else(|| builtin(word)) else {
                        break;
                    };
                    named = Some(self.completed(type_));
                }
            }
            self.next();
        }
        let numeric = shorts + longs > 0 || sign.is_some();
        let type_ = match (named, base) {
            (Some(type_), None) if !numeric => type_,
            (Some(_), _) => return self.fail("Unsupported type specifier combination"),
            (None, None) if !numeric => match self.peek() {
                Token::Name(name) => return self.fail(&format!("Undefined C type \"{name}\"")),
                _ => return Err(self.expected("<type>")),
            },
            (None, base) => match (base.unwrap_or("int"), shorts, longs) {
                ("void", 0, 0) if sign.is_none() => types::of(Kind::Void),
                ("bool", 0, 0) if sign.is_none() => types::of(Kind::Bool),
                ("float", 0, 0) if sign.is_none() => types::of(Kind::Float),
                ("double", 0, 0) if sign.is_none() => types::of(Kind::Double),
                ("double", 0, 1) if sign.is_none() => types::of(Kind::LongDouble),
                ("char", 0, 0) => match sign {
                    None => types::of(Kind::Char),
                    Some(signed) => types::integer(1, signed),
                },
                ("int", 1, 0) => types::integer(2, sign.unwrap_or(true)),
                ("int", 0, 0) => types::integer(4, sign.unwrap_or(true)),
                ("int", 0, 1 | 2) => types::integer(8, sign.unwrap_or(true)),
                _ => return self.fail("Unsupported type specifier combination"),
            },
        };
        let type_ = if is_const { types::constant(&type_) } else { type_ };
        Ok(Specifiers { type_, typedef, packed, align, local, external })
    }

    /// What `_Alignas(...)` asks: a type's alignment, or that of the integer
    /// the value is held in (`zend_ffi_align_as_type`, `zend_ffi_align_as_val`).
    fn alignment_of_group(&mut self) -> Parsed<usize> {
        self.expect("(")?;
        let align = if self.starts_type() {
            self.type_name()?.align()
        } else if i32::try_from(self.expression()?).is_ok() {
            4
        } else {
            8
        };
        self.expect(")")?;
        Ok(align)
    }

    /// The enum a name stands for may have got its values since.
    fn completed(&self, type_: Type) -> Type {
        if let Kind::Enum { tag: Some(tag), base: Integer { size: 0, .. } } = &type_.kind
            && let Some(Tag::Enum(defined)) = self.declarations.tags.get(tag)
        {
            return defined.clone();
        }
        type_
    }

    fn record(&mut self, union: bool) -> Parsed<Type> {
        let (mut packed, mut align) = (false, None);
        self.attributes(&mut packed, &mut align, &mut None)?;
        let tag = match self.peek() {
            Token::Name(name) => Some(name.clone()),
            _ => None,
        };
        if tag.is_some() {
            self.next();
        }
        let defines = matches!(self.peek(), Token::Punct("{"));
        let known = tag.as_ref().and_then(|t| self.declarations.tags.get(t)).cloned();
        let record = match known {
            Some(Tag::Struct(record)) if !union => record,
            Some(Tag::Union(record)) if union => record,
            Some(_) => return self.fail(&format!("\"{}\" defined as wrong kind of tag", tag.unwrap_or_default())),
            None => {
                let record = Rc::new(Record { tag: tag.clone(), union, body: RefCell::new(None) });
                if let Some(tag) = &tag {
                    let entry = if union { Tag::Union(record.clone()) } else { Tag::Struct(record.clone()) };
                    self.declarations.tags.insert(tag.clone(), entry);
                } else if !defines {
                    return Err(self.expected("'{'"));
                }
                record
            }
        };
        if defines {
            if record.body.borrow().is_some() {
                let word = if union { "union" } else { "struct" };
                return self.fail(&format!("Redefinition of \"{word} {}\"", record.tag.as_deref().unwrap_or_default()));
            }
            self.next();
            let body = self.body(&record, packed, align)?;
            *record.body.borrow_mut() = Some(body);
        }
        Ok(types::of(Kind::Record(record)))
    }

    /// The fields up to `}`, laid out as the C compiler lays them
    /// (`zend_ffi_add_field`, `zend_ffi_add_bit_field`).
    fn body(&mut self, own: &Rc<Record>, mut packed: bool, mut align: Option<usize>) -> Parsed<Body> {
        let union = own.union;
        let mut members: Vec<(Option<String>, Type, Option<usize>, bool, Option<usize>)> = Vec::new();
        while !self.eat("}") {
            let specifiers = self.specifiers()?;
            if self.eat(";") {
                // An unnamed struct or union lends its fields.
                if !matches!(specifiers.type_.kind, Kind::Record(_)) {
                    return self.fail("Declaration does not declare anything");
                }
                members.push((None, specifiers.type_, None, specifiers.packed, specifiers.align));
                continue;
            }
            loop {
                let (name, type_) = match self.peek() {
                    Token::Punct(":") => (None, specifiers.type_.clone()),
                    _ => self.declarator(specifiers.type_.clone())?,
                };
                let bits = if self.eat(":") { Some(self.expression()? as usize) } else { None };
                let (mut field_packed, mut field_align) = (specifiers.packed, specifiers.align);
                self.attributes(&mut field_packed, &mut field_align, &mut None)?;
                if bits.is_none() && name.is_none() {
                    return Err(self.expected("<identifier>"));
                }
                members.push((name, type_, bits, field_packed, field_align));
                if !self.eat(",") {
                    break;
                }
            }
            // The last member may go without its semicolon.
            if !matches!(self.peek(), Token::Punct("}")) {
                self.expect(";")?;
            }
        }
        self.attributes(&mut packed, &mut align, &mut None)?;

        let mut fields: Vec<Field> = Vec::new();
        // The end so far, in bits.
        let (mut end, mut size, mut alignment) = (0usize, 0usize, 1usize);
        let count = members.len();
        for (index, (name, type_, bits, field_packed, field_align)) in members.into_iter().enumerate() {
            let flexible = matches!(type_.kind, Kind::Array { length: None, .. });
            if flexible && union {
                return self.fail("Flexible array member in union");
            }
            if flexible && index + 1 != count {
                return self.fail("Flexible array member not at end of struct");
            }
            if let Kind::Record(inner) = &type_.kind
                && Rc::ptr_eq(inner, own)
            {
                return self.fail("Struct/union can't contain an instance of itself");
            }
            match type_.kind {
                Kind::Function(_) => return self.fail("function type is not allowed"),
                Kind::Void => return self.fail("void type is not allowed"),
                _ if type_.incomplete() && !flexible => return self.fail("Incomplete type"),
                _ => {}
            }
            let wanted = if packed || field_packed { 1 } else { type_.align().max(1) };
            let wanted = wanted.max(field_align.unwrap_or(1));
            // An unnamed struct may have brought a flexible member with it.
            if !union && fields.last().is_some_and(|f| matches!(f.type_.kind, Kind::Array { length: None, .. })) {
                return self.fail("Flexible array member not at end of struct");
            }
            if union {
                end = 0;
            }
            if let Some(width) = bits {
                let unit = type_.size() * 8;
                if !type_.is_integer() {
                    return self.fail("Wrong type of bit field");
                }
                if width > unit {
                    return self.fail("Width of bit-field exceeds its type");
                }
                if width == 0 {
                    end = end.next_multiple_of(unit);
                    continue;
                }
                if !(packed || field_packed) && end / unit != (end + width - 1) / unit {
                    end = end.next_multiple_of(unit);
                }
                if let Some(name) = name {
                    alignment = alignment.max(wanted);
                    fields.push(Field { name, type_, offset: end / 8, bits: Some((end % 8, width)) });
                }
                end += width;
            } else {
                alignment = alignment.max(wanted);
                let offset = end.div_ceil(8).next_multiple_of(wanted);
                end = (offset + type_.size()) * 8;
                match (name, &type_.kind) {
                    (Some(name), _) => {
                        if fields.iter().any(|f| f.name == name) {
                            return self.fail(&format!("Duplicate field name \"{name}\""));
                        }
                        fields.push(Field { name, type_, offset, bits: None });
                    }
                    (None, Kind::Record(inner)) => {
                        for field in inner.body.borrow().iter().flat_map(|b| &b.fields) {
                            if fields.iter().any(|f| f.name == field.name) {
                                return self.fail(&format!("Duplicate field name \"{}\"", field.name));
                            }
                            fields.push(Field { offset: offset + field.offset, ..field.clone() });
                        }
                    }
                    (None, _) => {}
                }
            }
            size = size.max(end.div_ceil(8));
        }
        let alignment = alignment.max(align.unwrap_or(1));
        Ok(Body { fields, size: size.next_multiple_of(alignment), align: alignment, packed })
    }

    fn enumeration(&mut self) -> Parsed<Type> {
        let (mut packed, mut align) = (false, None);
        self.attributes(&mut packed, &mut align, &mut None)?;
        let tag = match self.peek() {
            Token::Name(name) => Some(name.clone()),
            _ => None,
        };
        if tag.is_some() {
            self.next();
        }
        if !self.eat("{") {
            let Some(tag) = tag else { return Err(self.expected("'{'")) };
            return match self.declarations.tags.get(&tag) {
                Some(Tag::Enum(type_)) => Ok(type_.clone()),
                Some(_) => self.fail(&format!("\"{tag}\" defined as wrong kind of tag")),
                None => {
                    let base = Integer { size: 0, signed: true };
                    let type_ = types::of(Kind::Enum { tag: Some(tag.clone()), base });
                    self.declarations.tags.insert(tag, Tag::Enum(type_.clone()));
                    Ok(type_)
                }
            };
        }
        let mut values = Vec::new();
        let mut value = 0i64;
        while !self.eat("}") {
            let Token::Name(name) = self.next() else { return Err(self.expected("<identifier>")) };
            if self.eat("=") {
                value = self.expression()?;
            }
            if self.declarations.symbols.contains_key(&name) {
                return self.fail(&format!("Redeclaration of \"{name}\""));
            }
            self.declarations.symbols.insert(name, Symbol::Constant(value));
            values.push(value);
            value = value.wrapping_add(1);
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        self.attributes(&mut packed, &mut align, &mut None)?;
        let (min, max) = values.iter().fold((0, 0), |(a, b), &v| (v.min(a), v.max(b)));
        let signed = min < 0;
        let fits = |bits: u32| {
            if signed { min >= -(1i64 << (bits - 1)) && max < (1i64 << (bits - 1)) } else { max < (1i64 << bits) }
        };
        let size = if packed && fits(8) {
            1
        } else if packed && fits(16) {
            2
        } else if fits(32) {
            4
        } else {
            8
        };
        let type_ = types::of(Kind::Enum { tag: tag.clone(), base: Integer { size, signed } });
        if let Some(tag) = tag {
            match self.declarations.tags.get(&tag) {
                Some(Tag::Enum(old)) if old.incomplete() => {}
                Some(_) => return self.fail(&format!("Redefinition of \"enum {tag}\"")),
                None => {}
            }
            self.declarations.tags.insert(tag, Tag::Enum(type_.clone()));
        }
        Ok(type_)
    }

    /// One declarator around `type_`; the name is missing in an abstract one.
    fn declarator(&mut self, mut type_: Type) -> Parsed<(Option<String>, Type)> {
        self.depth += 1;
        if self.depth > 200 {
            return self.fail("Declaration nested too deeply");
        }
        let (mut packed, mut align, mut alias) = (false, None, None);
        loop {
            self.attributes(&mut packed, &mut align, &mut alias)?;
            match self.peek() {
                Token::Punct("*") => {
                    self.next();
                    type_ = types::pointer(type_);
                }
                Token::Name(n) if matches!(n.as_str(), "const" | "__const" | "__const__") => {
                    self.next();
                    type_ = types::constant(&type_);
                }
                Token::Name(n) if IGNORED.contains(&n.as_str()) => {
                    self.next();
                }
                _ => break,
            }
        }
        let nested = matches!(self.peek(), Token::Punct("("))
            && match &self.tokens[self.at + 1].0 {
                Token::Punct("*" | "(" | "[") => true,
                Token::Name(name) => !self.is_type_name(name) || IGNORED.contains(&name.as_str()) || name.starts_with("__attribute"),
                _ => false,
            };
        let result = if nested {
            let start = self.at + 1;
            self.skip_group()?;
            type_ = self.suffixes(type_)?;
            let end = self.at;
            self.at = start;
            let result = self.declarator(type_)?;
            self.expect(")")?;
            self.at = end;
            result
        } else {
            let name = match self.peek() {
                Token::Name(name) if !matches!(name.as_str(), "__asm__" | "__asm" | "asm" | "__attribute__") => {
                    Some(name.clone())
                }
                _ => None,
            };
            if name.is_some() {
                self.next();
            }
            (name, self.suffixes(type_)?)
        };
        self.depth -= 1;
        Ok(result)
    }

    /// The `[...]` and `(...)` after a name, the first one outermost.
    fn suffixes(&mut self, type_: Type) -> Parsed<Type> {
        if self.eat("[") {
            while matches!(self.peek(), Token::Name(n) if matches!(n.as_str(), "static" | "const" | "restrict" | "__restrict" | "volatile")) {
                self.next();
            }
            let (mut length, mut variable) = (None, false);
            if matches!(self.peek(), Token::Punct("*")) && self.tokens[self.at + 1].0 == Token::Punct("]") {
                self.next();
                variable = true;
            } else if !matches!(self.peek(), Token::Punct("]")) {
                let n = self.expression()?;
                if n < 0 {
                    return self.fail("Negative array index");
                }
                length = Some(n as u64);
            }
            self.expect("]")?;
            let of = self.suffixes(type_)?;
            match of.kind {
                Kind::Function(_) => return self.fail("Array of functions is not allowed"),
                Kind::Void => return self.fail("void type is not allowed"),
                Kind::Array { length: None, variable: false, .. } => {
                    return self.fail("Only the leftmost array can be undimensioned");
                }
                // `[*][*]` of a prototype's parameter.
                Kind::Array { variable: true, .. } => {}
                _ if of.incomplete() => {
                    if let Some(name) = missing_body(&of) {
                        return self.fail(&format!("Incomplete {name}"));
                    }
                    return self.fail("Array of incomplete type is not allowed");
                }
                _ => {}
            }
            if length.is_some_and(|n| n.checked_mul(of.size() as u64).is_none_or(|total| total > i64::MAX as u64)) {
                return self.fail("Array size is too large");
            }
            return Ok(types::of(Kind::Array { of, length, variable }));
        }
        if self.eat("(") {
            let (mut params, mut variadic) = (Vec::new(), false);
            while !self.eat(")") {
                if self.eat("...") {
                    variadic = true;
                    self.expect(")")?;
                    break;
                }
                let specifiers = self.specifiers()?;
                let (_, param) = self.declarator(specifiers.type_)?;
                let (mut packed, mut align) = (false, None);
                self.attributes(&mut packed, &mut align, &mut None)?;
                let param = adjusted(param);
                if matches!(param.kind, Kind::Void) {
                    if !params.is_empty() || !matches!(self.peek(), Token::Punct(")")) {
                        return self.fail("void type is not allowed");
                    }
                } else {
                    params.push(param);
                }
                if !self.eat(",") {
                    self.expect(")")?;
                    break;
                }
            }
            let result = self.suffixes(type_)?;
            match result.kind {
                Kind::Function(_) => return self.fail("Function returning function is not allowed"),
                Kind::Array { .. } => return self.fail("Function returning array is not allowed"),
                _ => {}
            }
            return Ok(types::of(Kind::Function(Rc::new(Function { result, params, variadic }))));
        }
        Ok(type_)
    }

    /// A constant expression.
    fn expression(&mut self) -> Parsed<i64> {
        let condition = self.binary(0)?;
        if !self.eat("?") {
            return Ok(condition);
        }
        let yes = self.expression()?;
        self.expect(":")?;
        let no = self.expression()?;
        Ok(if condition != 0 { yes } else { no })
    }

    fn binary(&mut self, level: usize) -> Parsed<i64> {
        const LEVELS: &[&[&str]] = &[
            &["||"],
            &["&&"],
            &["|"],
            &["^"],
            &["&"],
            &["==", "!="],
            &["<", ">", "<=", ">="],
            &["<<", ">>"],
            &["+", "-"],
            &["*", "/", "%"],
        ];
        let Some(operators) = LEVELS.get(level) else { return self.unary() };
        let mut left = self.binary(level + 1)?;
        while let Token::Punct(p) = *self.peek()
            && operators.contains(&p)
        {
            self.next();
            let right = self.binary(level + 1)?;
            left = match p {
                "||" => (left != 0 || right != 0) as i64,
                "&&" => (left != 0 && right != 0) as i64,
                "|" => left | right,
                "^" => left ^ right,
                "&" => left & right,
                "==" => (left == right) as i64,
                "!=" => (left != right) as i64,
                "<" => (left < right) as i64,
                ">" => (left > right) as i64,
                "<=" => (left <= right) as i64,
                ">=" => (left >= right) as i64,
                "<<" => left.wrapping_shl(right as u32),
                ">>" => left.wrapping_shr(right as u32),
                "+" => left.wrapping_add(right),
                "-" => left.wrapping_sub(right),
                "*" => left.wrapping_mul(right),
                "/" => left.checked_div(right).unwrap_or(0),
                _ => left.checked_rem(right).unwrap_or(0),
            };
        }
        Ok(left)
    }

    fn unary(&mut self) -> Parsed<i64> {
        self.depth += 1;
        if self.depth > 200 {
            return self.fail("Expression nested too deeply");
        }
        let value = self.primary();
        self.depth -= 1;
        value
    }

    fn primary(&mut self) -> Parsed<i64> {
        if self.eat("-") {
            return Ok(self.unary()?.wrapping_neg());
        }
        if self.eat("+") {
            return self.unary();
        }
        if self.eat("~") {
            return Ok(!self.unary()?);
        }
        if self.eat("!") {
            return Ok((self.unary()? == 0) as i64);
        }
        if self.eat("(") {
            if self.starts_type() {
                let type_ = self.type_name()?;
                self.expect(")")?;
                let value = self.unary()?;
                let size = type_.size().min(8) as u32;
                return Ok(match type_.kind {
                    Kind::Int(Integer { signed: false, .. }) if size < 8 => value & ((1i64 << (size * 8)) - 1),
                    _ if size > 0 && size < 8 => (value << (64 - size * 8)) >> (64 - size * 8),
                    _ => value,
                });
            }
            let value = self.expression()?;
            self.expect(")")?;
            return Ok(value);
        }
        match self.peek().clone() {
            Token::Number(n) => {
                self.next();
                Ok(n)
            }
            Token::Name(name) if name == "sizeof" || name == "_Alignof" || name == "__alignof__" => {
                self.next();
                self.expect("(")?;
                let type_ = self.type_name()?;
                self.expect(")")?;
                Ok(if name == "sizeof" { type_.size() } else { type_.align() } as i64)
            }
            Token::Name(name) => match self.declarations.symbols.get(&name) {
                Some(Symbol::Constant(value)) => {
                    let value = *value;
                    self.next();
                    Ok(value)
                }
                _ => self.fail(&format!("Unsupported identifier '{name}' in a constant expression")),
            },
            _ => Err(self.expected("<constant>")),
        }
    }

    fn type_name(&mut self) -> Parsed<Type> {
        let specifiers = self.specifiers()?;
        let (name, type_) = self.declarator(specifiers.type_)?;
        if name.is_some() {
            return Err(Error(format!("Unexpected identifier in a type at line {}", self.line())));
        }
        Ok(type_)
    }

    fn declaration(&mut self) -> Parsed<()> {
        let specifiers = self.specifiers()?;
        if self.eat(";") {
            return Ok(());
        }
        loop {
            let (name, type_) = self.declarator(specifiers.type_.clone())?;
            let Some(name) = name else { return Err(self.expected("<identifier>")) };
            let (mut packed, mut align, mut alias) = (specifiers.packed, specifiers.align, None);
            self.attributes(&mut packed, &mut align, &mut alias)?;
            let type_ = match self.mode.take() {
                Some(size) => sized(type_, size),
                None => type_,
            };
            if variable_length(&type_) {
                return self.fail("\"[*]\" is not allowed in other than function prototype scope");
            }
            if specifiers.typedef {
                match self.declarations.typedefs.get(&name) {
                    Some(old) if !same(old, &type_) => return self.fail(&format!("Redeclaration of \"{name}\"")),
                    _ => {}
                }
                self.declarations.typedefs.insert(name, types::aligned(type_, align));
            } else {
                if matches!(type_.kind, Kind::Void) {
                    return self.fail("void type is not allowed");
                }
                if !specifiers.external
                    && let Some(missing) = missing_body(&type_)
                {
                    return self.fail(&format!("Incomplete {missing}"));
                }
                let symbol = if matches!(type_.kind, Kind::Function(_)) {
                    Symbol::Function(type_)
                } else {
                    Symbol::Variable(type_)
                };
                if matches!(self.declarations.symbols.get(&name), Some(Symbol::Constant(_))) {
                    return self.fail(&format!("Redeclaration of \"{name}\""));
                }
                if specifiers.local {
                    if !self.eat(",") {
                        break;
                    }
                    continue;
                }
                if let Some(alias) = alias {
                    self.declarations.aliases.insert(name.clone(), alias);
                }
                self.declarations.symbols.insert(name, symbol);
            }
            // A body after a function's declaration is not one.
            if !self.eat(",") {
                break;
            }
        }
        // The last declaration may go without its semicolon.
        if *self.peek() != Token::End {
            self.expect(";")?;
        }
        Ok(())
    }
}

/// The struct, union or enum without a body that the type is, as messages
/// name it.
fn missing_body(type_: &Type) -> Option<String> {
    let (word, tag) = match &type_.kind {
        Kind::Record(record) if record.body.borrow().is_none() => {
            (if record.union { "union" } else { "struct" }, record.tag.as_deref())
        }
        Kind::Enum { tag, base: Integer { size: 0, .. } } => ("enum", tag.as_deref()),
        _ => return None,
    };
    Some(format!("{word} \"{}\"", tag.unwrap_or_default()))
}

/// Whether a `[*]` is in the type, leaving a function's parameters aside.
fn variable_length(type_: &Type) -> bool {
    match &type_.kind {
        Kind::Array { variable: true, .. } => true,
        Kind::Array { of, .. } | Kind::Pointer(of) => variable_length(of),
        _ => false,
    }
}

/// A number type in the size a `mode` attribute gives.
fn sized(type_: Type, size: usize) -> Type {
    match type_.kind {
        Kind::Int(Integer { signed, .. }) => types::integer(size, signed),
        Kind::Float | Kind::Double if size == 8 => types::of(Kind::Double),
        Kind::Float | Kind::Double => types::of(Kind::Float),
        _ => type_,
    }
}

fn same(a: &CType, b: &CType) -> bool {
    a.name() == b.name() && a.size() == b.size()
}

/// A parameter of array or function type is a pointer.
fn adjusted(type_: Type) -> Type {
    match &type_.kind {
        Kind::Array { of, .. } => types::pointer(of.clone()),
        Kind::Function(_) => types::pointer(type_),
        _ => type_,
    }
}

/// Adds what `code` declares.
pub fn declare(code: &[u8], declarations: &mut Declarations) -> Parsed<()> {
    let mut parser = Parser { tokens: tokens(code)?, at: 0, declarations, depth: 0, mode: None };
    while *parser.peek() != Token::End {
        if !parser.eat(";") {
            parser.declaration()?;
        }
    }
    Ok(())
}

/// The type a name such as `int[4]` stands for.
pub fn type_name(code: &[u8], declarations: &mut Declarations) -> Parsed<Type> {
    let mut parser = Parser { tokens: tokens(code)?, at: 0, declarations, depth: 0, mode: None };
    let type_ = parser.type_name()?;
    if *parser.peek() != Token::End {
        return Err(parser.expected("<EOF>"));
    }
    if let Some(name) = missing_body(&type_) {
        return parser.fail(&format!("Incomplete {name}"));
    }
    if variable_length(&type_) {
        return parser.fail("\"[*]\" is not allowed in other than function prototype scope");
    }
    match &type_.kind {
        Kind::Void => parser.fail("void type is not allowed"),
        Kind::Function(_) => parser.fail("function type is not allowed"),
        Kind::Array { length: None, .. } => parser.fail("\"[]\" is not allowed"),
        _ => Ok(type_),
    }
}

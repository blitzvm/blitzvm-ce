//! PHP source text to syntax tree.
//!
//! [`parse`] turns the bytes of a PHP file into a [`Program`]: a plain tree
//! that owns all its data, with class, function and constant names already
//! resolved against the file's namespace and `use` declarations. A file PHP
//! would refuse to parse gives a [`ParseError`] with PHP's message and line.
//!
//! The parsing itself is done by the `mago-syntax` crate.

pub mod ast;
mod diagnose;
mod error;
mod escapes;
mod lower;
mod unparse;

pub use unparse::program as unparse;
mod source;

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_syntax::parser::parse_file_content_with_settings;
use mago_syntax::settings::{LexerSettings, ParserSettings};

pub use ast::Program;
pub use error::{ErrorKind, ParseError};

/// Parses the content of a PHP file.
pub fn parse(bytes: &[u8]) -> Result<Program, ParseError> {
    parse_with(bytes, true)
}

/// [`parse`], with the setting `short_open_tag`: when off, `<?` opens no code.
pub fn parse_with(bytes: &[u8], short_tags: bool) -> Result<Program, ParseError> {
    let newlines = source::newline_offsets(bytes);
    let source = source::Source::new(bytes, &newlines);
    // What PHP's scanner would have complained about, and its doc comments.
    let lexer = LexerSettings { enable_short_tags: short_tags };
    let scan = diagnose::scan(source, lexer);
    if let Some(reordered) = final_before_ampersand(bytes, &scan.lexemes) {
        return parse_with(&reordered, short_tags);
    }
    // Data after `__halt_compiler();` is not parsed.
    let code = &bytes[..scan.halt.map_or(bytes.len(), |end| end as usize)];
    let arena = LocalArena::new();
    let settings = ParserSettings { lexer, ..ParserSettings::default() };
    let parsed = parse_file_content_with_settings(&arena, FileId::zero(), code, settings);
    if let Some(error) = diagnose::first_error(source, &scan.lexemes, scan.error, parsed) {
        return Err(error);
    }
    let doc_comments = lower::DocComments::new(scan.doc_events);
    let mut program = lower::lower(source, doc_comments, parsed)?;
    program.warnings = scan.warnings;
    Ok(program)
}

/// PHP writes a hook that returns a reference as `final &get`; mago reads
/// only `&final get`, so the two change places, which keeps every line.
fn final_before_ampersand(bytes: &[u8], lexemes: &[diagnose::Lexeme]) -> Option<Vec<u8>> {
    let is = |lexeme: &diagnose::Lexeme, word: &[u8]| {
        bytes[lexeme.start as usize..lexeme.end as usize].eq_ignore_ascii_case(word)
    };
    let (first, ampersand) = lexemes.windows(4).find_map(|window| {
        let [before, final_, ampersand, name] = window else { return None };
        let hook = !is(before, b"::")
            && !is(before, b"->")
            && is(final_, b"final")
            && is(ampersand, b"&")
            && (is(name, b"get") || is(name, b"set"));
        hook.then_some((final_.start as usize, ampersand.start as usize))
    })?;
    let mut reordered = bytes.to_vec();
    reordered[first..=ampersand].rotate_right(1);
    Some(reordered)
}

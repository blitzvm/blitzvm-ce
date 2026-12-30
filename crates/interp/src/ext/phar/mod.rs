//! The Phar extension: phar, tar and zip archives, the \`phar://\` wrapper and the
//! classes over them.
//! Follows php-src 8.6 ext/phar (BSD-3-Clause, The PHP Group and Contributors).

mod archive;
mod build;
mod classes;
mod convert;
mod entry;
mod extract;
mod format;
mod info;
pub mod names;
mod registry;
pub use registry::set_writeable;
mod signature;
mod tar;
mod web;
pub mod wrapper;
mod zip;

use crate::builtin::{declared, Builtin, Handler};
use indexmap::IndexMap;
use std::rc::Rc;

pub const PRELUDE: &str = include_str!("phar.php");

pub use registry::{intercepting, intercepting_directory};

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let archive: [(&str, Handler); 54] = [
        ("__open", classes::open),
        ("__exists", classes::exists),
        ("__url", classes::url_of),
        ("count", classes::count),
        ("getAlias", classes::get_alias),
        ("getPath", classes::get_path),
        ("getVersion", classes::get_version),
        ("getStub", classes::get_stub),
        ("getModified", classes::get_modified),
        ("getSignature", classes::get_signature),
        ("isFileFormat", classes::is_file_format),
        ("isCompressed", classes::is_compressed),
        ("isWritable", classes::is_writable),
        ("isBuffering", classes::is_buffering),
        ("startBuffering", classes::start_buffering),
        ("stopBuffering", classes::stop_buffering),
        ("setStub", classes::set_stub),
        ("setDefaultStub", classes::set_default_stub),
        ("setAlias", classes::set_alias),
        ("setSignatureAlgorithm", classes::set_signature_algorithm),
        ("hasMetadata", classes::has_metadata),
        ("getMetadata", classes::get_metadata),
        ("setMetadata", classes::set_metadata),
        ("delMetadata", classes::del_metadata),
        ("addEmptyDir", classes::add_empty_dir),
        ("addFile", classes::add_file),
        ("addFromString", classes::add_from_string),
        ("offsetSet", classes::offset_set),
        ("offsetUnset", classes::offset_unset),
        ("copy", classes::copy),
        ("delete", classes::delete),
        ("compressFiles", classes::compress_files),
        ("decompressFiles", classes::decompress_files),
        ("compress", convert::compress),
        ("decompress", convert::decompress),
        ("convertToExecutable", convert::convert_to_executable),
        ("convertToData", convert::convert_to_data),
        ("extractTo", extract::extract_to),
        ("buildFromIterator", build::build_from_iterator),
        ("mapPhar", classes::map_phar),
        ("loadPhar", classes::load_phar),
        ("running", classes::running),
        ("mount", classes::mount),
        ("unlinkArchive", classes::unlink_archive),
        ("createDefaultStub", classes::create_default_stub),
        ("apiVersion", classes::api_version),
        ("canCompress", classes::can_compress),
        ("canWrite", classes::can_write),
        ("getSupportedSignatures", classes::supported_signatures),
        ("getSupportedCompression", classes::supported_compression),
        ("interceptFileFuncs", classes::intercept_file_funcs),
        ("isValidPharFilename", classes::is_valid_phar_filename),
        ("mungServer", classes::mung_server),
        ("__web", web::web_phar),
    ];
    let file: [(&str, Handler); 14] = [
        ("__open", info::construct),
        ("chmod", info::chmod),
        ("compress", info::compress),
        ("decompress", info::decompress),
        ("delMetadata", info::del_metadata),
        ("getCompressedSize", info::get_compressed_size),
        ("getCRC32", info::get_crc32),
        ("getContent", info::get_content),
        ("getMetadata", info::get_metadata),
        ("getPharFlags", info::get_phar_flags),
        ("hasMetadata", info::has_metadata),
        ("isCompressed", info::is_compressed),
        ("isCRCChecked", info::is_crc_checked),
        ("setMetadata", info::set_metadata),
    ];
    let mut add = |class: &str, list: &[(&str, Handler)]| {
        for &(method, handler) in list {
            let name = format!("{class}::{method}");
            table.insert(name.clone(), Rc::new(declared(&name, handler)));
        }
    };
    add("Phar", &archive);
    add("PharData", &archive);
    add("PharFileInfo", &file);
}

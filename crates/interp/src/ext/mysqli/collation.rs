//! What `mysqlnd_charset.c` knows of a character set by its name.

/// The default collation of a character set and the fewest and most bytes of
/// one of its characters.
pub fn described(name: &str) -> (String, i64, i64) {
    let collation = match name {
        "binary" => return ("binary".into(), 1, 1),
        "big5" | "gb2312" | "gbk" | "gb18030" => "chinese_ci",
        "dec8" | "latin1" | "swe7" => "swedish_ci",
        "hp8" => "english_ci",
        "ujis" | "sjis" | "cp932" | "eucjpms" => "japanese_ci",
        "tis620" => "thai_ci",
        "euckr" => "korean_ci",
        _ => "general_ci",
    };
    let (shortest, longest) = match name {
        "big5" | "sjis" | "euckr" | "gb2312" | "gbk" | "cp932" => (1, 2),
        "ujis" | "eucjpms" | "utf8" | "utf8mb3" => (1, 3),
        "utf8mb4" | "gb18030" => (1, 4),
        "ucs2" => (2, 2),
        "utf16" | "utf16le" => (2, 4),
        "utf32" => (4, 4),
        _ => (1, 1),
    };
    (format!("{name}_{collation}"), shortest, longest)
}

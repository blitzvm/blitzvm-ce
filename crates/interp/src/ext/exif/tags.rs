//! The names of the tags: those of the standard directories and those of the
//! camera makers' notes, listed in `tags.tsv`.

/// A line per tag: the table, the number and the name.
const TAGS: &str = include_str!("tags.tsv");

pub fn name(table: &str, tag: u32) -> Option<&'static str> {
    // Every table ends with these two.
    match tag {
        0xffff => return Some("No tag value"),
        0xfffe => return Some("Computed value"),
        _ => {}
    }
    TAGS.lines().find_map(|line| {
        let mut fields = line.split('\t');
        let (of, number, name) = (fields.next()?, fields.next()?, fields.next()?);
        (of == table && u32::from_str_radix(&number[2..], 16) == Ok(tag)).then_some(name)
    })
}

/// The table of a maker's note: which maker, how the note starts, where its
/// directory begins and how it is to be read.
pub struct MakerNote {
    pub table: Option<&'static str>,
    pub make: &'static [u8],
    pub start: Option<&'static [u8]>,
    /// How long the note must be for its start to be compared.
    pub start_length: usize,
    pub offset: usize,
    /// `Some(true)` for Motorola order; `None` to keep that of the file.
    pub motorola: Option<bool>,
    /// The offsets in the note count from its own start.
    pub own_offsets: bool,
}

macro_rules! notes {
    ($(($table:expr, $make:expr, $start:expr, $length:expr, $offset:expr, $motorola:expr, $own:expr))*) => {
        pub const MAKER_NOTES: &[MakerNote] = &[$(MakerNote {
            table: $table,
            make: $make,
            start: $start,
            start_length: $length,
            offset: $offset,
            motorola: $motorola,
            own_offsets: $own,
        }),*];
    };
}

notes! {
    (Some("VND_CANON"), b"Canon", None, 0, 0, Some(false), false)
    (Some("VND_CASIO"), b"CASIO", None, 0, 0, Some(true), false)
    (Some("VND_FUJI"), b"FUJIFILM", Some(b"FUJIFILM\x0c"), 12, 12, Some(false), true)
    (Some("VND_NIKON"), b"NIKON", Some(b"Nikon"), 8, 8, None, false)
    (Some("VND_NIKON_990"), b"NIKON", None, 0, 0, None, false)
    (Some("VND_OLYMPUS"), b"OLYMPUS OPTICAL CO.,LTD", Some(b"OLYMP"), 8, 8, None, false)
    (Some("VND_SAMSUNG"), b"SAMSUNG", None, 0, 0, None, false)
    (Some("VND_PANASONIC"), b"Panasonic", Some(b"Panasonic"), 12, 12, None, false)
    (None, b"DJI", Some(b"[ae_dbg_info:"), 13, 13, Some(true), false)
    (Some("VND_DJI"), b"DJI", None, 0, 0, None, false)
    (Some("VND_SONY"), b"SONY", Some(b"SONY DSC "), 12, 12, None, false)
    (Some("VND_SONY"), b"SONY", None, 0, 0, None, false)
    (Some("VND_PENTAX"), b"PENTAX", Some(b"AOC"), 6, 6, None, false)
    (Some("VND_MINOLTA"), b"Minolta, KONICA MINOLTA", None, 0, 0, None, false)
    (Some("VND_SIGMA"), b"SIGMA, FOVEON", Some(b"SIGMA"), 10, 10, None, false)
    (Some("VND_SIGMA"), b"SIGMA, FOVEON", Some(b"FOVEON"), 10, 10, None, false)
    (Some("VND_KYOCERA"), b"KYOCERA, CONTAX", Some(b"KYOCERA            "), 22, 22, None, true)
    (Some("VND_RICOH"), b"RICOH", Some(b"Ricoh"), 5, 5, Some(true), false)
    (Some("VND_RICOH"), b"RICOH", Some(b"RICOH"), 5, 5, Some(true), false)
    (Some("VND_OLYMPUS"), b"AGFA", Some(b"AGFA "), 8, 8, None, false)
    (Some("VND_OLYMPUS"), b"EPSON", Some(b"EPSON"), 8, 8, None, false)
}

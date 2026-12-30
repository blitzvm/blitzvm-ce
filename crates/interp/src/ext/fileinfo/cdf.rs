//! Composite Document Files, the format of the older Microsoft Office
//! documents and of the installers: what kind one is and what its summary
//! says.
//!
//! Ported from libmagic's `cdf.c`, `cdf_time.c` and `readcdf.c`
//! (BSD-2-Clause, Copyright (c) 2008, 2016 Christos Zoulas; see
//! THIRD_PARTY_NOTICES.md).

const STORAGE: u8 = 1;
const STREAM: u8 = 2;
const ROOT: u8 = 5;
/// The most sectors a chain, or the lists of the allocation table, may have
/// (`CDF_LOOP_LIMIT`).
const LOOP_LIMIT: u32 = 10_000;
/// The longest answer libmagic gives (`file_vprintf`).
const OUTPUT_LIMIT: usize = 1024 * 1024;

/// What a document is.
pub struct Document {
    pub mime: &'static str,
    pub description: String,
}

struct Entry {
    name: Vec<u16>,
    kind: u8,
    class: [u8; 16],
    first: i32,
    size: u32,
}

impl Entry {
    /// Whether the name is `name` (`cdf_namecmp`).
    fn is(&self, name: &str) -> bool {
        self.name.iter().copied().eq(name.encode_utf16())
    }
}

struct File<'a> {
    data: &'a [u8],
    sector: usize,
    short_sector: usize,
    /// Streams smaller than this are in the short stream.
    small: u32,
    sat: Vec<i32>,
    short_sat: Vec<i32>,
    entries: Vec<Entry>,
    short_stream: Vec<u8>,
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

fn numbers(data: &[u8]) -> impl Iterator<Item = i32> {
    data.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
}

impl<'a> File<'a> {
    fn sector_at(&self, id: i32) -> Option<&'a [u8]> {
        let at = usize::try_from(id).ok()?.checked_add(1)?.checked_mul(self.sector)?;
        self.data.get(at..at.checked_add(self.sector)?)
    }

    /// The sectors chained from `id` in the allocation table. A chain longer
    /// than the file has sectors, or than `LOOP_LIMIT`, is broken.
    fn chain(&self, mut id: i32) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut sectors = 0;
        while id >= 0 {
            sectors += 1;
            if sectors > LOOP_LIMIT || bytes.len() >= self.data.len() {
                return None;
            }
            bytes.extend_from_slice(self.sector_at(id)?);
            id = *self.sat.get(id as usize)?;
        }
        Some(bytes)
    }

    /// The contents of the stream called `name`, or `None` when there is none
    /// or it cannot be read.
    fn stream(&self, name: &str) -> Option<Vec<u8>> {
        let entry = self.entries.iter().find(|e| e.kind == STREAM && e.is(name))?;
        if entry.size >= self.small {
            return self.chain(entry.first);
        }
        let mut bytes = Vec::new();
        let mut id = entry.first;
        let mut sectors = 0;
        while id >= 0 {
            sectors += 1;
            if sectors > LOOP_LIMIT || bytes.len() >= self.short_stream.len() {
                return None;
            }
            let at = (id as usize).checked_mul(self.short_sector)?;
            bytes.extend_from_slice(self.short_stream.get(at..at.checked_add(self.short_sector)?)?);
            id = *self.short_sat.get(id as usize)?;
        }
        Some(bytes)
    }

    fn root(&self) -> Option<&Entry> {
        self.entries.iter().find(|e| e.kind == ROOT)
    }

    /// The header, the allocation tables and the directory.
    fn read(data: &'a [u8]) -> Option<File<'a>> {
        if !data.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") || data.len() < 512 {
            return None;
        }
        let (power, short_power) = (u16_at(data, 30)?, u16_at(data, 32)?);
        if power > 20 || short_power > 20 {
            return None;
        }
        let mut file = File {
            data,
            sector: 1 << power,
            short_sector: 1 << short_power,
            small: u32_at(data, 56)?,
            sat: Vec::new(),
            short_sat: Vec::new(),
            entries: Vec::new(),
            short_stream: Vec::new(),
        };
        // The sectors of the allocation table: those the header names, then
        // those of the chain of further lists, which a negative number ends
        // (`cdf_read_sat`).
        let mut tables: Vec<i32> = numbers(data.get(76..512)?).take_while(|&id| id >= 0).collect();
        let mut next = u32_at(data, 68)? as i32;
        'lists: for read in 0..u32_at(data, 72)? {
            if next < 0 || tables.len() > data.len() / file.sector {
                break;
            }
            if read >= LOOP_LIMIT {
                return None;
            }
            let mut list: Vec<i32> = numbers(file.sector_at(next)?).collect();
            next = list.pop()?;
            for id in list {
                if id < 0 {
                    break 'lists;
                }
                tables.push(id);
            }
        }
        if tables.len() > data.len() / file.sector {
            return None;
        }
        for id in tables {
            let table = file.sector_at(id)?;
            file.sat.extend(numbers(table));
        }
        let directory = file.chain(u32_at(data, 48)? as i32)?;
        for raw in directory.chunks_exact(128) {
            let name = (0..32).filter_map(|i| u16_at(raw, i * 2)).take_while(|&c| c != 0).collect();
            file.entries.push(Entry {
                name,
                kind: raw[66],
                class: raw[80..96].try_into().ok()?,
                first: u32_at(raw, 116)? as i32,
                size: u32_at(raw, 120)?,
            });
        }
        let short_table = u32_at(data, 60)? as i32;
        file.short_sat = numbers(&file.chain(short_table)?).collect();
        if let Some(first) = file.root().map(|root| root.first).filter(|&first| first >= 0) {
            file.short_stream = file.chain(first)?;
        }
        Some(file)
    }
}

/// The kind of document `data` is, if it is a compound document.
pub fn describe(data: &[u8]) -> Option<Document> {
    if !data.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
        return None;
    }
    let unread = |why: &str| Document {
        mime: "application/x-ole-storage",
        description: format!("Composite Document File V2 Document{why}"),
    };
    let Some(file) = File::read(data) else {
        return Some(unread(""));
    };
    if file.stream("FileHeader").is_some_and(|s| s.starts_with(b"HWP Document File")) {
        let description = "Hancom HWP (Hangul Word Processor) file, version 5.0".to_string();
        return Some(Document { mime: "application/x-hwp", description });
    }
    for name in ["\u{5}SummaryInformation", "\u{5}DocumentSummaryInformation"] {
        if let Some(found) = file.stream(name).and_then(|stream| summary(&file, &stream)) {
            return Some(found);
        }
    }
    Some(sections(&file).unwrap_or_else(|| unread(", Cannot read section info")))
}

/// `cdf_file_dir_info`: the kind told by the streams there are.
fn sections(file: &File) -> Option<Document> {
    type Section = (&'static str, &'static str, &'static [(&'static str, u8)]);
    const SECTIONS: [Section; 6] = [
        ("Encrypted", "application/encrypted", &[("EncryptedPackage", STREAM), ("EncryptedSummary", STREAM)]),
        ("QuickBooks", "application/quickbooks", &[("mfbu_header", STREAM)]),
        ("Microsoft Excel", "application/vnd.ms-excel", &[("Book", STREAM), ("Workbook", STREAM)]),
        ("Microsoft Word", "application/msword", &[("WordDocument", STREAM)]),
        ("Microsoft PowerPoint", "application/vnd.ms-powerpoint", &[("PowerPoint Document", STREAM)]),
        (
            "Microsoft Outlook Message",
            "application/vnd.ms-outlook",
            &[("__properties_version1.0", STREAM), ("__recip_version1.0_#00000000", STORAGE)],
        ),
    ];
    file.entries.iter().find_map(|entry| {
        let found = SECTIONS.iter().find(|s| s.2.iter().any(|&(name, kind)| entry.kind == kind && entry.is(name)))?;
        Some(Document { mime: found.1, description: format!("CDFV2 {}", found.0) })
    })
}

/// The name of a property (`cdf_print_property_name`).
fn property_name(id: u32) -> String {
    const NAMES: [&str; 19] = [
        "Code page",
        "Title",
        "Subject",
        "Author",
        "Keywords",
        "Comments",
        "Template",
        "Last Saved By",
        "Revision Number",
        "Total Editing Time",
        "Last Printed",
        "Create Time/Date",
        "Last Saved Time/Date",
        "Number of Pages",
        "Number of Words",
        "Number of Characters",
        "Thumbnail",
        "Name of Creating Application",
        "Security",
    ];
    match id {
        1..=19 => NAMES[id as usize - 1].to_string(),
        0x8000_0000 => "Locale ID".to_string(),
        0 => "0".to_string(),
        _ => format!("{id:#x}"),
    }
}

/// `cdf_file_summary_info` and `cdf_file_property_info`: what a summary
/// stream says, or `None` when it cannot be read or does not tell the kind.
fn summary(file: &File, stream: &[u8]) -> Option<Document> {
    let (byte_order, version, os) = (u16_at(stream, 0)?, u16_at(stream, 4)?, u16_at(stream, 6)?);
    let order = if byte_order == 0xfffe { "Little" } else { "Big" };
    let mut text = format!("Composite Document File V2 Document, {order} Endian");
    let (low, high) = (version & 0xff, version >> 8);
    match os {
        2 => text.push_str(&format!(", Os: Windows, Version {low}.{high}")),
        1 => text.push_str(&format!(", Os: MacOS, Version {high}.{low}")),
        _ => text.push_str(&format!(", Os {os}, Version: {low}.{high}")),
    }
    // The class of the installer packages.
    let installer = file.root().is_some_and(|root| {
        root.class == [0x84, 0x10, 0x0c, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46]
    });
    if installer {
        text.push_str(", Microsoft Installer");
    }
    let mut application = None;
    let section = u32_at(stream, 44)? as usize;
    let end = section.checked_add(u32_at(stream, section)? as usize)?;
    let part = stream.get(..end)?;
    let count = u32_at(part, section + 4)? as usize;
    if count > part.len() / 8 {
        return None;
    }
    // The strings of a document lie one after another. Properties that share
    // one are not read again and again.
    let mut read = 0usize;
    for i in 0..count {
        let id = u32_at(part, section + 8 + i * 8)?;
        let at = section.checked_add(u32_at(part, section + 12 + i * 8)? as usize)?;
        let kind = u32_at(part, at)?;
        let name = property_name(id);
        let shown = match kind {
            // Signed and unsigned numbers.
            2 => Some((u16_at(part, at + 4)? as i16).to_string()),
            3 => Some((u32_at(part, at + 4)? as i32).to_string()),
            0x13 => Some(u32_at(part, at + 4)?.to_string()),
            4 => Some(f32::from_bits(u32_at(part, at + 4)?).to_string()),
            5 => Some(f64::from_bits(u64_at(part, at + 4)?).to_string()),
            // Strings, of bytes or of 16 bits.
            0x1e | 0x1f => {
                let length = u32_at(part, at + 4)? as usize;
                let bytes = part.get(at + 8..(at + 8).checked_add(length)?)?;
                read = read.checked_add(length)?;
                if read > part.len() {
                    return None;
                }
                let step = if kind == 0x1f { 2 } else { 1 };
                let value: String = bytes
                    .iter()
                    .step_by(step)
                    .take_while(|&&b| b != 0)
                    .filter(|&&b| (0x20..0x7f).contains(&b))
                    .take(1023)
                    .map(|&b| char::from(b))
                    .collect();
                if id == 0x12 && application.is_none() && length > 1 {
                    application = application_mime(&value);
                }
                (length > 1 && !value.is_empty()).then_some(value)
            }
            0x40 => match u64_at(part, at + 4)? {
                0 => None,
                time if time < 1_000_000_000_000_000 => Some(elapsed(time)),
                time => Some(date(time)?),
            },
            // Nothing, and a clipboard.
            1 | 0x47 => None,
            _ => return None,
        };
        if let Some(shown) = shown {
            text.push_str(&format!(", {name}: {shown}"));
        }
        if text.len() > OUTPUT_LIMIT {
            return None;
        }
    }
    let mime = if installer {
        "application/vnd.ms-msi"
    } else {
        application.or_else(|| {
            const NAMES: [(&str, &str); 5] = [
                ("book", "application/vnd.ms-excel"),
                ("workbook", "application/vnd.ms-excel"),
                ("worddocument", "application/msword"),
                ("powerpoint", "application/vnd.ms-powerpoint"),
                ("digitalsignature", "application/vnd.ms-msi"),
            ];
            file.entries.iter().find_map(|entry| {
                let entry = String::from_utf16_lossy(&entry.name).to_ascii_lowercase();
                NAMES.iter().find(|(part, _)| entry.contains(part)).map(|&(_, mime)| mime)
            })
        })
        .unwrap_or("application/vnd.ms-office")
    };
    Some(Document { mime, description: text })
}

fn application_mime(name: &str) -> Option<&'static str> {
    const APPLICATIONS: [(&str, &str); 9] = [
        ("word", "application/msword"),
        ("excel", "application/vnd.ms-excel"),
        ("powerpoint", "application/vnd.ms-powerpoint"),
        ("crystal reports", "application/x-rpt"),
        ("advanced installer", "application/vnd.ms-msi"),
        ("installshield", "application/vnd.ms-msi"),
        ("microsoft patch compiler", "application/vnd.ms-msi"),
        ("nant", "application/vnd.ms-msi"),
        ("windows installer", "application/vnd.ms-msi"),
    ];
    let name = name.to_ascii_lowercase();
    APPLICATIONS.iter().find(|(part, _)| name.contains(part)).map(|&(_, mime)| mime)
}

/// A length of time in units of 100 ns (`cdf_print_elapsed_time`).
fn elapsed(time: u64) -> String {
    let seconds = time / 10_000_000;
    let (days, hours) = (seconds / 86400, seconds / 3600 % 24);
    let mut text = String::new();
    if days > 0 {
        text.push_str(&format!("{days}d+"));
    }
    if days > 0 || hours > 0 {
        text.push_str(&format!("{hours:02}:"));
    }
    text + &format!("{:02}:{:02}", seconds / 60 % 60, seconds % 60)
}

fn leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// The days from the first of January 1601 to that of `year`.
fn days_before(year: i64) -> i64 {
    let past = year - 1601;
    past * 365 + past / 4 - past / 100 + past / 400
}

/// A moment in units of 100 ns since 1601, as `ctime` writes it. The year is
/// first guessed from years of 365 days, as `cdf_timestamp_to_timespec` does.
pub(super) fn date(time: u64) -> Option<String> {
    const MONTHS: [(&str, i64); 12] = [
        ("Jan", 31),
        ("Feb", 28),
        ("Mar", 31),
        ("Apr", 30),
        ("May", 31),
        ("Jun", 30),
        ("Jul", 31),
        ("Aug", 31),
        ("Sep", 30),
        ("Oct", 31),
        ("Nov", 30),
        ("Dec", 31),
    ];
    let seconds = (time / 10_000_000) as i64;
    let days = seconds / 86400;
    let guess = 1601 + days / 365;
    if guess > 9999 {
        return None;
    }
    let length = |year: i64, month: usize| MONTHS[month].1 + i64::from(month == 1 && leap(year));
    // The day within the guessed year, and the month and day of the month.
    let within = days - (days_before(guess) - 1);
    let mut day = within;
    for month in 0..12 {
        if day < length(guess, month) {
            break;
        }
        day -= length(guess, month);
    }
    let mut left = within;
    let mut month = 0;
    while month < 12 {
        left -= length(guess, month);
        if left <= 0 {
            break;
        }
        month += 1;
    }
    // `mktime` carries what is out of range into the neighbouring months.
    let (mut year, mut month) = (guess + month as i64 / 12, month % 12);
    while day < 1 {
        (year, month) = if month == 0 { (year - 1, 11) } else { (year, month - 1) };
        day += length(year, month);
    }
    while day > length(year, month) {
        day -= length(year, month);
        (year, month) = if month == 11 { (year + 1, 0) } else { (year, month + 1) };
    }
    let count = days_before(year) + (0..month).map(|m| length(year, m)).sum::<i64>() + day - 1;
    // The first of January 1601 was a Monday.
    let weekday = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][count.rem_euclid(7) as usize];
    let (hour, minute, second) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    Some(format!("{weekday} {} {day:2} {hour:02}:{minute:02}:{second:02} {year}", MONTHS[month].0))
}

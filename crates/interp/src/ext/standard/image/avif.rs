//! The size of an AVIF or HEIF image, from the boxes of the ISO base media
//! file format: the properties `ispe` (size) and `pixi` (depth) that `ipma`
//! gives the primary item.

use super::{Size, big};

/// The boxes lying one after the other in `data`: type and contents.
fn boxes(mut data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let header = data.get(..8)?;
        let size = big(&header[..4]) as usize;
        if size < 8 {
            return None;
        }
        let found = (&header[4..8], data.get(8..size)?);
        data = &data[size..];
        Some(found)
    })
}

fn child<'a>(data: &'a [u8], kind: &[u8]) -> Option<&'a [u8]> {
    boxes(data).find(|(k, _)| *k == kind).map(|(_, contents)| contents)
}

pub(crate) fn is_avif(data: &[u8]) -> bool {
    boxes(data).next().is_some_and(|(kind, contents)| {
        kind == b"ftyp"
            && contents.chunks_exact(4).enumerate().any(|(i, brand)| i != 1 && matches!(brand, b"avif" | b"avis"))
    })
}

/// The numbers, from 1, of the properties of the item `wanted`.
fn properties_of(ipma: &[u8], wanted: u32) -> Option<Vec<usize>> {
    let (&version, flags) = (ipma.first()?, ipma.get(3)?);
    let count = big(ipma.get(4..8)?);
    let id_bytes = if version < 1 { 2 } else { 4 };
    let wide = flags & 1 == 1;
    let mut at = 8;
    for _ in 0..count {
        let item = big(ipma.get(at..at + id_bytes)?);
        at += id_bytes;
        let number = usize::from(*ipma.get(at)?);
        at += 1;
        let mut found = Vec::new();
        for _ in 0..number {
            let length = if wide { 2 } else { 1 };
            let value = big(ipma.get(at..at + length)?) as usize;
            found.push(value & if wide { 0x7fff } else { 0x7f });
            at += length;
        }
        if item == wanted {
            return Some(found);
        }
    }
    None
}

pub(super) fn size(data: &[u8]) -> Option<Size> {
    // `meta` and `pitm` are full boxes: four bytes of version and flags.
    let meta = child(data, b"meta")?.get(4..)?;
    let primary = child(meta, b"pitm")?;
    let primary = big(primary.get(4..if primary.first() == Some(&0) { 6 } else { 8 })?);
    let item_properties = child(meta, b"iprp")?;
    let properties: Vec<_> = boxes(child(item_properties, b"ipco")?).collect();
    let mut size = Size::default();
    for number in properties_of(child(item_properties, b"ipma")?, primary)? {
        match properties.get(number.checked_sub(1)?)? {
            (b"ispe", contents) => {
                size.width = big(contents.get(4..8)?);
                size.height = big(contents.get(8..12)?);
            }
            (b"pixi", contents) => {
                size.channels = u32::from(*contents.get(4)?);
                size.bits = u32::from(*contents.get(5)?);
            }
            (b"av1C", contents) if size.bits == 0 => {
                let flags = *contents.get(2)?;
                size.bits = if flags & 0x40 == 0 { 8 } else if flags & 0x20 == 0 { 10 } else { 12 };
                size.channels = if flags & 0x10 == 0 { 3 } else { 1 };
            }
            _ => {}
        }
    }
    // Transparency is an image of its own beside the colours.
    let alpha = |(kind, contents): &(&[u8], &[u8])| {
        *kind == b"auxC" && (contents.windows(15).any(|w| w == b"auxiliary:alpha") || contents.windows(7).any(|w| w == b"auxid:1"))
    };
    if size.channels != 0 && properties.iter().any(alpha) {
        size.channels += 1;
    }
    (size.width != 0 && size.height != 0).then_some(size)
}

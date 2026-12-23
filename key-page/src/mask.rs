//! Covers a key so that the QR code alone doesn't tell it. The page's script takes the mask off.
use std::io::{self, Read as _};
use zeroize::Zeroizing;

pub(crate) const LETTERS: &[u8; 27] = b"ABCDEFGHJKMNPQRSTUWXYZ34679";

/// The masked key, and the mask that a phone needs to read it. A mask is never used again.
pub(crate) fn cover(key: &str) -> io::Result<(String, String)> {
    let mut source = std::fs::File::open("/dev/urandom")?;
    let (mut masked, mut mask) = (String::new(), String::new());
    for letter in key.bytes() {
        if letter == b'-' {
            masked.push('-');
            mask.push('-');
            continue;
        }
        let place = LETTERS
            .iter()
            .position(|known| *known == letter)
            .ok_or(io::ErrorKind::InvalidInput)?;
        let shift = random(&mut source)?;
        masked.push(char::from(LETTERS[(place + shift) % LETTERS.len()]));
        mask.push(char::from(LETTERS[shift]));
    }
    Ok((masked, mask))
}

fn random(source: &mut std::fs::File) -> io::Result<usize> {
    // Bytes past the last whole multiple would favour the first letters.
    const FAIR: usize = 256 - 256 % LETTERS.len();
    let mut byte = Zeroizing::new([0u8; 1]);
    loop {
        source.read_exact(&mut *byte)?;
        let value = usize::from(byte[0]);
        if value < FAIR {
            return Ok(value % LETTERS.len());
        }
    }
}

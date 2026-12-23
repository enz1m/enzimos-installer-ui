//! The recovery key: letters and digits that are hard to confuse on paper.
use crate::secret::Secret;
use zeroize::Zeroizing;

const GROUPS: usize = 6;
const LETTERS: usize = 4;
const ALPHABET: &[u8; 27] = b"ABCDEFGHJKMNPQRSTUWXYZ34679";
/// Shown while simulating an installation.
pub(crate) const EXAMPLE: &str = "ABCD-EFGH-JKMN-PQRS-TUWX-YZ34";

/// A new key, and a label for the phone's copy that tells nothing about the key.
pub(crate) fn generate() -> std::io::Result<(Secret, String)> {
    let mut source = std::fs::File::open("/dev/urandom")?;
    let key = random(&mut source, GROUPS)?;
    loop {
        let label = random(&mut source, 1)?;
        if !key.contains(label.as_str()) {
            return Ok((key, label.as_str().to_owned()));
        }
    }
}

fn random(source: &mut impl std::io::Read, groups: usize) -> std::io::Result<Secret> {
    // Bytes past the last whole multiple of the alphabet would favour its first letters.
    const FAIR: usize = 256 - 256 % ALPHABET.len();
    let length = groups * (LETTERS + 1) - 1;
    let mut text = String::with_capacity(length);
    let mut byte = Zeroizing::new([0u8; 1]);
    while text.len() < length {
        source.read_exact(&mut *byte)?;
        let value = usize::from(byte[0]);
        if value < FAIR {
            if text.len() % (LETTERS + 1) == LETTERS {
                text.push('-');
            }
            text.push(char::from(ALPHABET[value % ALPHABET.len()]));
        }
    }
    Ok(text.into())
}

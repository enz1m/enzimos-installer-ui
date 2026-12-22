//! The recovery key: letters and digits that are hard to confuse on paper.
use crate::secret::Secret;
use zeroize::Zeroizing;

const GROUPS: usize = 6;
const LETTERS: usize = 4;
const ALPHABET: &[u8; 27] = b"ABCDEFGHJKMNPQRSTUWXYZ34679";
/// Shown while simulating an installation.
pub(crate) const EXAMPLE: &str = "ABCD-EFGH-JKMN-PQRS-TUWX-YZ34";

pub(crate) fn generate() -> std::io::Result<Secret> {
    use std::io::Read as _;

    // Bytes past the last whole multiple of the alphabet would favour its first letters.
    const FAIR: usize = 256 - 256 % ALPHABET.len();
    let mut source = std::fs::File::open("/dev/urandom")?;
    let mut key = String::with_capacity(GROUPS * (LETTERS + 1) - 1);
    let mut byte = Zeroizing::new([0u8; 1]);
    while key.len() < GROUPS * (LETTERS + 1) - 1 {
        if key.len() % (LETTERS + 1) == LETTERS {
            key.push('-');
        }
        source.read_exact(&mut *byte)?;
        let value = usize::from(byte[0]);
        if value < FAIR {
            key.push(char::from(ALPHABET[value % ALPHABET.len()]));
        }
    }
    Ok(key.into())
}

//! Bytes as hexadecimal text, in lowercase.

/// Two characters for each byte.
pub fn encode(bytes: impl AsRef<[u8]>) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let bytes = bytes.as_ref();
    let mut text = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        text.push(DIGITS[usize::from(b >> 4)].into());
        text.push(DIGITS[usize::from(b & 15)].into());
    }
    text
}

/// The bytes of a text in lowercase or uppercase. `None` if a character is missing or is not hexadecimal.
pub fn decode(text: impl AsRef<[u8]>) -> Option<Vec<u8>> {
    let digit = |c: u8| char::from(c).to_digit(16).and_then(|d| u8::try_from(d).ok());
    let (pairs, rest) = text.as_ref().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs.iter().map(|[a, b]| Some(digit(*a)? << 4 | digit(*b)?)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_can_be_read() {
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(decode(encode(&all)), Some(all));
        assert_eq!(encode([0, 15, 160, 255]), "000fa0ff");
        assert_eq!(decode("00FfA0"), Some(vec![0, 255, 160]));
        assert_eq!(decode(""), Some(vec![]));
        for bad in ["0", "0g", "+1", " 1", "ñ"] {
            assert_eq!(decode(bad), None, "{bad}");
        }
    }
}

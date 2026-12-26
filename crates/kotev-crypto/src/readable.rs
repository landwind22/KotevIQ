//! Codes a person can read out, print or type: Crockford base32 in groups of five, ending
//! in a checksum.
//!
//! The alphabet has no `I`, `L`, `O` or `U`. A typed `O` is read as `0` and a typed `I` or
//! `L` as `1`, in either case, and dashes and spaces are ignored. Any other slip changes the
//! checksum, which is the first four bytes of SHA-256 over the purpose tag and the payload.
//! The tag means a code made for one purpose is not accepted for another.

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use zeroize::Zeroizing;

use crate::content_key::secret_array;
use crate::digest::sha256;
use crate::framing::Framed;

/// The text is not a code of the expected length and alphabet.
pub const CODE_MALFORMED: PortError = PortError::new(PortErrorKind::Invalid, "code malformed");
/// The text has the right shape but its checksum does not match: a typing error.
pub const CODE_CHECKSUM: PortError = PortError::new(PortErrorKind::Corrupt, "code checksum");

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CHECKSUM_LEN: usize = 4;
const GROUP_LEN: usize = 5;

fn checksum(purpose: &'static str, payload: &[u8]) -> [u8; CHECKSUM_LEN] {
    let digest = sha256(Framed::new(purpose, &[payload]).as_bytes());
    [digest[0], digest[1], digest[2], digest[3]]
}

const fn symbol_count(payload_len: usize) -> usize {
    ((payload_len + CHECKSUM_LEN) * 8).div_ceil(5)
}

/// The code of public `fields`: the first 128 bits of their tagged SHA-256.
pub(crate) fn fingerprint(purpose: &'static str, fields: &[&[u8]]) -> String {
    encode(purpose, &sha256(Framed::new(purpose, fields).as_bytes())[..16]).to_string()
}

/// Whether `typed` is the [`fingerprint`] of `fields`, as a person typed it.
pub(crate) fn is_fingerprint(purpose: &'static str, fields: &[&[u8]], typed: &str) -> PortResult<bool> {
    let claimed = decode::<16>(purpose, typed)?;
    Ok(claimed[..] == sha256(Framed::new(purpose, fields).as_bytes())[..16])
}

/// Writes `payload` as a code. The result wipes itself, because a payload can be a secret.
pub fn encode(purpose: &'static str, payload: &[u8]) -> Zeroizing<String> {
    let symbols = symbol_count(payload.len());
    // Sized up front so that neither buffer is ever moved and left behind unwiped.
    let mut data = Zeroizing::new(Vec::with_capacity(payload.len() + CHECKSUM_LEN));
    data.extend_from_slice(payload);
    data.extend_from_slice(&checksum(purpose, payload));
    let mut text = Zeroizing::new(String::with_capacity(symbols + symbols / GROUP_LEN));

    let (mut buffer, mut bits, mut written) = (0usize, 0u32, 0usize);
    let mut emit = |value: usize| {
        if written > 0 && written % GROUP_LEN == 0 {
            text.push('-');
        }
        text.push(char::from(ALPHABET[value & 31]));
        written += 1;
    };
    for byte in data.iter() {
        buffer = (buffer << 8) | usize::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            emit(buffer >> bits);
        }
        buffer &= (1 << bits) - 1;
    }
    if bits > 0 {
        emit(buffer << (5 - bits));
    }
    text
}

/// Reads a code back into its `N` payload bytes, or says whether its shape or its checksum is wrong.
pub fn decode<const N: usize>(purpose: &'static str, text: &str) -> PortResult<Zeroizing<[u8; N]>> {
    let symbols = symbol_count(N);
    // Room for separators and stray spaces, and no more.
    if text.len() > symbols * 4 {
        return Err(CODE_MALFORMED);
    }
    let mut data = Zeroizing::new(Vec::with_capacity(N + CHECKSUM_LEN));
    let (mut buffer, mut bits, mut read) = (0usize, 0u32, 0usize);
    for symbol in text.chars().filter(|c| *c != '-' && !c.is_whitespace()) {
        read += 1;
        if read > symbols {
            return Err(CODE_MALFORMED);
        }
        buffer = (buffer << 5) | symbol_value(symbol).ok_or(CODE_MALFORMED)?;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            data.push(u8::try_from(buffer >> bits).map_err(|_| CODE_MALFORMED)?);
            buffer &= (1 << bits) - 1;
        }
    }
    // The last symbol may carry padding bits. They must be zero, so one payload has one code.
    if read != symbols || buffer != 0 {
        return Err(CODE_MALFORMED);
    }
    let (payload, check) = data.split_at_checked(N).ok_or(CODE_MALFORMED)?;
    if check != checksum(purpose, payload) {
        return Err(CODE_CHECKSUM);
    }
    secret_array(payload).ok_or(CODE_MALFORMED)
}

fn symbol_value(symbol: char) -> Option<usize> {
    let symbol = match symbol.to_ascii_uppercase() {
        'O' => '0',
        'I' | 'L' => '1',
        other => other,
    };
    ALPHABET.iter().position(|known| char::from(*known) == symbol)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const PAYLOAD: [u8; 9] = [0x00, 0xff, 0x10, 0x32, 0x54, 0x76, 0x98, 0xba, 0xdc];

    fn code() -> String {
        encode("test/code", &PAYLOAD).to_string()
    }

    #[test]
    fn a_code_is_groups_of_five_from_the_unambiguous_alphabet() {
        let code = code();
        assert_eq!(code.len(), 21 + 4, "13 bytes are 21 symbols and four dashes: {code}");
        for (n, group) in code.split('-').enumerate() {
            assert_eq!(group.len(), if n == 4 { 1 } else { 5 }, "{code}");
            assert!(group.bytes().all(|b| ALPHABET.contains(&b)), "{code}");
        }
        assert!(!code.contains(['I', 'L', 'O', 'U']), "{code}");
    }

    #[test]
    fn a_code_reads_back_however_a_person_writes_it_down() {
        let code = code();
        let spoken = code.replace('-', " ").to_lowercase();
        let lookalikes = code.replace('0', "o").replace('1', "l");
        for written in [code.clone(), spoken, lookalikes, format!("  {code}\n")] {
            assert_eq!(decode::<9>("test/code", &written).map(|p| *p), Ok(PAYLOAD), "{written}");
        }
    }

    #[test]
    fn every_single_wrong_symbol_is_caught() {
        let code = code().replace('-', "");
        for position in 0..code.len() {
            for wrong in ALPHABET.iter().map(|b| char::from(*b)) {
                if code[position..].starts_with(wrong) {
                    continue;
                }
                let typo = format!("{}{wrong}{}", &code[..position], &code[position + 1..]);
                let refusal = decode::<9>("test/code", &typo).map(|p| *p);
                assert!(matches!(refusal, Err(e) if e == CODE_CHECKSUM || e == CODE_MALFORMED), "{typo}: {refusal:?}");
            }
        }
    }

    #[test]
    fn two_swapped_neighbours_are_caught() {
        let code = code().replace('-', "");
        for position in 0..code.len() - 1 {
            let mut swapped = code.clone().into_bytes();
            swapped.swap(position, position + 1);
            if swapped == code.as_bytes() {
                continue;
            }
            let swapped = String::from_utf8(swapped).unwrap();
            assert!(decode::<9>("test/code", &swapped).is_err(), "{swapped}");
        }
    }

    #[test]
    fn a_code_of_the_wrong_length_or_alphabet_is_malformed() {
        let code = code();
        let cases = [
            String::new(),
            code[..code.len() - 1].to_owned(),
            format!("{code}0"),
            code.replacen('-', "U", 1),
            "é".repeat(21),
        ];
        for case in cases {
            assert_eq!(decode::<9>("test/code", &case).map(|p| *p), Err(CODE_MALFORMED), "{case}");
        }
        assert_eq!(decode::<9>("test/code", &" ".repeat(10_000)).map(|p| *p), Err(CODE_MALFORMED));
    }

    #[test]
    fn a_code_made_for_one_purpose_is_refused_for_another() {
        assert_eq!(decode::<9>("test/other", &code()).map(|p| *p), Err(CODE_CHECKSUM));
    }

    proptest! {
        #[test]
        fn any_payload_round_trips(payload: [u8; 33]) {
            let code = encode("test/code", &payload);
            prop_assert_eq!(decode::<33>("test/code", &code).map(|p| *p), Ok(payload));
        }

        #[test]
        fn arbitrary_text_never_panics_and_is_never_accepted(text in ".{0,200}") {
            prop_assert!(decode::<9>("test/code", &text).is_err());
        }
    }
}

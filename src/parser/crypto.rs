//! HWP 배포용 문서 복호화와 HWP5 비밀번호 stream 어댑터.
//!
//! HWP3/HWP5/HWPX 비밀번호 암호 알고리즘은 `crate::password_crypto`가 단일
//! 소유한다. 이 파일은 배포용 ViewText의 별도 계약과 parser 오류형만 유지한다.

use crate::password_crypto::Hwp5Key;
use aes::cipher::{Block, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::Aes128;

use super::cfb_reader::{decompress_stream, decompress_stream_limited, CfbError};
use super::record::Record;
use super::tags;

/// 저장할 때 쓰는 HWP5 비밀번호 암호화 방식(FileHeader EncryptVersion).
pub use crate::password_crypto::HWP5_ENCRYPT_VERSION as SUPPORTED_PASSWORD_ENCRYPT_VERSION;

/// 열 수 있는 암호 방식인지. 0~2는 한/글 7.0 전의 DES이고 4는 그 뒤의 AES이다.
///
/// 한/글 12.30은 0·1·2로 적힌 DES 암호문을 열고, 3으로 적으면 맞는 암호도 틀렸다고 한다. 0으로 적힌
/// AES 암호문도 열지 않으므로 번호로 방식을 정한다.
pub(crate) fn supports_password_scheme(encrypt_version: u32) -> bool {
    matches!(encrypt_version, 0..=2 | SUPPORTED_PASSWORD_ENCRYPT_VERSION)
}

// 한컴은 암호 HWP의 첫 문서 속성 레코드에서 실제 속성 앞 256바이트를 건너뛴다.
// 암호를 풀고 난 뒤의 모델과 원본 보존 스트림은 일반 HWP와 같은 26바이트를 쓴다.
pub(crate) const PASSWORD_PREFIX: usize = 256;
pub(crate) const PROPERTIES: [u8; 4] =
    (tags::HWPTAG_DOCUMENT_PROPERTIES as u32 | (26 << 20)).to_le_bytes();
pub(crate) const PASSWORD_PROPERTIES: [u8; 4] =
    (tags::HWPTAG_DOCUMENT_PROPERTIES as u32 | ((26 + PASSWORD_PREFIX as u32) << 20)).to_le_bytes();

pub(crate) fn normalize_password_properties(data: &mut Vec<u8>) -> bool {
    if !data.starts_with(&PASSWORD_PROPERTIES) || data.len() < 4 + PASSWORD_PREFIX + 26 {
        return false;
    }
    data[..4].copy_from_slice(&PROPERTIES);
    data.drain(4..4 + PASSWORD_PREFIX);
    true
}

pub(crate) const PASSWORD_TRAILER: usize = 40;

// 한컴 형식의 암호 문서에서 직접 푼 스트림만 끝 영역을 걷는다.
// 암호를 바꾸거나 풀 때 이전 암호용 끝 영역을 다시 붙이지 않는다.
fn has_password_trailer(data: &[u8]) -> bool {
    if data.len() % 16 != 8 || data.len() < PASSWORD_TRAILER + 16 {
        return false;
    }
    let end = &data[data.len() - PASSWORD_TRAILER..];
    end[4..16] == [0; 12] && end[20..32] == [0; 12]
}

pub(super) fn unframe_password_stream(data: &mut Vec<u8>) {
    if has_password_trailer(data) {
        data.truncate(data.len() - PASSWORD_TRAILER);
    }
}

// 예전 엔진으로 한컴 암호 문서를 편집하면 새 그림에만 끝 영역이 없을 수 있다.
// CFB1의 직전 16바이트와 끝 영역만 풀어 큰 그림을 통째로 다시 풀지 않는다.
pub(super) fn reusable_password_stream(data: &[u8], key: Hwp5Key) -> bool {
    let size = PASSWORD_TRAILER + 16;
    data.len() >= size
        && data.len() % 16 == 8
        && has_password_trailer(&key.decrypt(&data[data.len() - size..]))
}

// CFB가 경로를 조립할 때와 같은 구분자를 쓰고 암호 대상 저장소의 표기를 통일한다.
pub(crate) fn password_extra_path(path: &str) -> Option<String> {
    let mut parts = path.split(['/', '\\']).filter(|part| !part.is_empty());
    let root = parts.next()?;
    let child = parts.next()?;
    let mut path = if root.eq_ignore_ascii_case("Scripts") {
        String::from("/Scripts")
    } else if root.eq_ignore_ascii_case("BinData") {
        String::from("/BinData")
    } else {
        return None;
    };
    for part in std::iter::once(child).chain(parts) {
        path.push('/');
        path.push_str(part);
    }
    if path.eq_ignore_ascii_case("/Scripts/DefaultJScript") {
        path = "/Scripts/DefaultJScript".into();
    }
    Some(path)
}

/// 기존 crypto 호출자가 명시적으로 선택할 수 있도록 남긴 호환 상한값.
///
/// 새 호출은 consumer 경계에서 자기 자원 정책을 정한 뒤
/// `decrypt_*_limited(..., max_bytes)`에 그 값을 전달해야 한다. crypto helper는 이 값을
/// 자동으로 선택하지 않는다.
#[deprecated(
    note = "choose an explicit consumer-boundary limit and pass it to decrypt_*_limited(..., max_bytes); crypto helpers no longer select this default"
)]
pub const MAX_PASSWORD_DECOMPRESSED_STREAM_BYTES: usize = 512 * 1024 * 1024;

#[derive(Debug)]
pub enum CryptoError {
    NoDistributeData,
    InvalidPayloadSize(usize),
    KeyExtractionFailed(String),
    DecryptionFailed(String),
    RecordError(String),
    DecompressError(String),
    DecompressedStreamLimitExceeded { max_bytes: usize },
    WrongPassword,
    UnsupportedScheme { encrypt_version: u32 },
}

impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoDistributeData => write!(f, "DISTRIBUTE_DOC_DATA 레코드 없음"),
            Self::InvalidPayloadSize(size) => {
                write!(f, "DISTRIBUTE_DOC_DATA 크기 오류: {size}바이트 (필요: 256)")
            }
            Self::KeyExtractionFailed(error) => write!(f, "AES 키 추출 실패: {error}"),
            Self::DecryptionFailed(error) => write!(f, "복호화 실패: {error}"),
            Self::RecordError(error) => write!(f, "레코드 파싱 실패: {error}"),
            Self::DecompressError(error) => write!(f, "압축 해제 실패: {error}"),
            Self::DecompressedStreamLimitExceeded { max_bytes } => write!(
                f,
                "암호화 스트림의 압축 해제 결과가 {max_bytes} 바이트 상한을 초과했습니다"
            ),
            Self::WrongPassword => {
                write!(f, "비밀번호가 일치하지 않거나 암호화 데이터가 손상되었습니다")
            }
            Self::UnsupportedScheme { encrypt_version } => write!(
                f,
                "지원하지 않는 암호화 방식: EncryptVersion {encrypt_version} (지원: 0~2, {SUPPORTED_PASSWORD_ENCRYPT_VERSION})"
            ),
        }
    }
}

impl std::error::Error for CryptoError {}

struct MsvcLcg {
    seed: u32,
}

impl MsvcLcg {
    fn new(seed: u32) -> Self {
        Self { seed }
    }

    fn rand(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(214013).wrapping_add(2531011);
        (self.seed >> 16) & 0x7fff
    }
}

fn decrypt_distribute_doc_data(data: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if data.len() < 256 {
        return Err(CryptoError::InvalidPayloadSize(data.len()));
    }
    let mut output = data[..256].to_vec();
    let seed = u32::from_le_bytes(output[..4].try_into().expect("four-byte seed"));
    let mut random = MsvcLcg::new(seed);
    let (mut remaining, mut key) = (0_u32, 0_u8);
    for (index, byte) in output.iter_mut().enumerate() {
        if remaining == 0 {
            key = random.rand() as u8;
            remaining = (random.rand() & 0x0f) + 1;
        }
        if index >= 4 {
            *byte ^= key;
        }
        remaining -= 1;
    }
    Ok(output)
}

fn extract_aes_key(data: &[u8]) -> Result<[u8; 16], CryptoError> {
    let offset = 4 + usize::from(
        *data
            .first()
            .ok_or_else(|| CryptoError::KeyExtractionFailed("데이터가 비었습니다".to_string()))?
            & 0x0f,
    );
    let key = data.get(offset..offset + 16).ok_or_else(|| {
        CryptoError::KeyExtractionFailed(format!("오프셋 {offset}에서 16바이트 부족"))
    })?;
    Ok(key.try_into().expect("16-byte key slice"))
}

fn decrypt_aes_ecb(data: &[u8], key: &[u8; 16]) -> Vec<u8> {
    let cipher = Aes128::new_from_slice(key).expect("AES-128 key size");
    let mut output = Vec::with_capacity(data.len());
    for chunk in data.chunks(16) {
        let mut block = Block::<Aes128>::default();
        block[..chunk.len()].copy_from_slice(chunk);
        cipher.decrypt_block(&mut block);
        output.extend_from_slice(&block);
    }
    output
}

/// HWP5 EncryptVersion 4 raw stream을 복호화한다.
pub fn decrypt_password_stream(raw: &[u8], password: &[u8]) -> Vec<u8> {
    crate::password_crypto::decrypt_hwp5_stream(raw, password)
}

// 예전 쓱싹은 한글 암호를 UTF-8 바이트로 처리했다. 암호 불일치일 때만
// 같은 입력의 예전 표기를 확인한다. 압축 해제 상한 등 다른 오류는 그대로 전한다.
pub(super) fn with_hwp5_password<T>(
    password: &[u8],
    decode: impl Fn(Hwp5Key) -> Result<T, CryptoError>,
) -> Result<T, CryptoError> {
    match decode(Hwp5Key::new(password)) {
        Err(CryptoError::WrongPassword)
            if (!password.is_ascii() || password.contains(&0))
                && std::str::from_utf8(password).is_ok() =>
        {
            decode(Hwp5Key::legacy(password))
        }
        result => result,
    }
}

pub fn decrypt_password_protected(
    raw: &[u8],
    password: &[u8],
    compressed: bool,
) -> Result<Vec<u8>, CryptoError> {
    with_hwp5_password(password, |key| {
        let decrypted = key.decrypt(raw);
        if compressed {
            decompress_stream(&decrypted).map_err(|_| CryptoError::WrongPassword)
        } else {
            Ok(decrypted)
        }
    })
}

pub fn decrypt_password_protected_limited(
    raw: &[u8],
    password: &[u8],
    compressed: bool,
    max_bytes: usize,
) -> Result<Vec<u8>, CryptoError> {
    with_hwp5_password(password, |key| {
        decrypt_with_key_limited(raw, key, compressed, max_bytes)
    })
}

pub(super) fn decrypt_with_key_limited(
    raw: &[u8],
    key: Hwp5Key,
    compressed: bool,
    max_bytes: usize,
) -> Result<Vec<u8>, CryptoError> {
    decode_decrypted_limited(key.decrypt(raw), compressed, max_bytes)
}

/// 암호를 푼 스트림의 압축을 푼다.
pub(super) fn decode_decrypted_limited(
    decrypted: Vec<u8>,
    compressed: bool,
    max_bytes: usize,
) -> Result<Vec<u8>, CryptoError> {
    if compressed {
        decompress_stream_limited(&decrypted, max_bytes).map_err(|error| match error {
            CfbError::LimitExceeded(_) => {
                CryptoError::DecompressedStreamLimitExceeded { max_bytes }
            }
            _ => CryptoError::WrongPassword,
        })
    } else if decrypted.len() > max_bytes {
        Err(CryptoError::DecompressedStreamLimitExceeded { max_bytes })
    } else {
        Ok(decrypted)
    }
}

#[cfg(test)]
pub(super) fn encrypt_password_stream_for_test(raw: &[u8], password: &[u8]) -> Vec<u8> {
    crate::password_crypto::encrypt_hwp5_stream(raw, password)
}

/// 배포용 ViewText section을 복호화한다.
pub fn decrypt_viewtext_section(
    section_data: &[u8],
    compressed: bool,
) -> Result<Vec<u8>, CryptoError> {
    let decrypted = decrypt_viewtext_payload(section_data)?;
    if compressed {
        decompress_stream(&decrypted)
            .map_err(|error| CryptoError::DecompressError(error.to_string()))
    } else {
        Ok(decrypted)
    }
}

pub fn decrypt_viewtext_section_limited(
    section_data: &[u8],
    compressed: bool,
    max_bytes: usize,
) -> Result<Vec<u8>, CryptoError> {
    let decrypted = decrypt_viewtext_payload(section_data)?;
    if compressed {
        decompress_stream_limited(&decrypted, max_bytes).map_err(|error| match error {
            CfbError::LimitExceeded(_) => {
                CryptoError::DecompressedStreamLimitExceeded { max_bytes }
            }
            _ => CryptoError::DecompressError(error.to_string()),
        })
    } else if decrypted.len() > max_bytes {
        Err(CryptoError::DecompressedStreamLimitExceeded { max_bytes })
    } else {
        Ok(decrypted)
    }
}

fn decrypt_viewtext_payload(section_data: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let first = read_first_record(section_data).map_err(CryptoError::RecordError)?;
    if first.tag_id != tags::HWPTAG_DISTRIBUTE_DOC_DATA {
        return Err(CryptoError::NoDistributeData);
    }
    let key = extract_aes_key(&decrypt_distribute_doc_data(&first.data)?)?;
    let header_size = if first.size >= 0xfff { 8 } else { 4 };
    let encrypted = section_data
        .get(header_size + first.size as usize..)
        .ok_or_else(|| CryptoError::DecryptionFailed("암호화된 본문 데이터 없음".to_string()))?;
    Ok(decrypt_aes_ecb(encrypted, &key))
}

/// 배포용 레코드 옵션의 형식 비트. 한컴은 이 비트가 있어야 해시와 제한을 읽는다.
const DISTRIBUTION_OPTION_FORMAT: u16 = 0x8000;
/// 배포용 쓰기 암호의 최대 길이(한컴 도움말: 최대 44자).
pub const DISTRIBUTION_PASSWORD_MAX: usize = 44;

/// 배포용 스트림(ViewText 구역·Scripts) 첫 DISTRIBUTE_DOC_DATA 레코드에서 암호 해시와 제한을 읽는다.
pub fn read_distribution_doc(stream: &[u8]) -> Option<crate::model::document::DistributionDoc> {
    let first = read_first_record(stream).ok()?;
    if first.tag_id != tags::HWPTAG_DISTRIBUTE_DOC_DATA {
        return None;
    }
    let data = decrypt_distribute_doc_data(&first.data).ok()?;
    let offset = 4 + usize::from(data[0] & 0x0f);
    let hash: Vec<u16> = data[offset..offset + 80]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|unit| *unit != 0)
        .collect();
    let options = u16::from_le_bytes([data[offset + 80], data[offset + 81]]);
    Some(crate::model::document::DistributionDoc {
        password_hash: String::from_utf16(&hash).ok()?,
        copy_restricted: options & 1 != 0,
        print_restricted: options & 2 != 0,
    })
}

/// 한컴처럼 배포용 쓰기 암호를 SHA-1 대문자 16진수로 만든다. 암호는 글자판에서 치는
/// ASCII 글자만 받는다(한컴은 ANSI로 바꿔 해시한다).
pub fn distribution_password_hash(password: &str) -> Result<String, CryptoError> {
    use sha1::{Digest, Sha1};
    if password.is_empty()
        || password.len() > DISTRIBUTION_PASSWORD_MAX
        || !password.bytes().all(|byte| (0x20..0x7f).contains(&byte))
    {
        return Err(CryptoError::KeyExtractionFailed(
            "배포용 암호는 44자 이하의 영문·숫자·기호여야 합니다".to_string(),
        ));
    }
    Ok(Sha1::digest(password.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect())
}

/// 저장 형태(압축됐으면 압축된) 스트림을 배포용 스트림으로 감싼다:
/// DISTRIBUTE_DOC_DATA 레코드 + 해시 앞 16바이트를 키로 한 AES-128 ECB 암호문.
pub fn encrypt_distribution_stream(
    data: &[u8],
    distribution: &crate::model::document::DistributionDoc,
    seed: u32,
) -> Vec<u8> {
    // 씨앗이 0이면 한컴이 시각을 씨앗으로 쓰므로 피한다.
    let seed = seed.max(1);
    let mut plain = [0_u8; 256];
    plain[..4].copy_from_slice(&seed.to_le_bytes());
    let offset = 4 + usize::from(plain[0] & 0x0f);
    for (index, unit) in distribution
        .password_hash
        .encode_utf16()
        .take(40)
        .enumerate()
    {
        plain[offset + index * 2..offset + index * 2 + 2].copy_from_slice(&unit.to_le_bytes());
    }
    let options = DISTRIBUTION_OPTION_FORMAT
        | u16::from(distribution.copy_restricted)
        | (u16::from(distribution.print_restricted) << 1);
    plain[offset + 80..offset + 82].copy_from_slice(&options.to_le_bytes());
    let key: [u8; 16] = plain[offset..offset + 16].try_into().expect("16-byte key");
    // 같은 키 흐름을 다시 씌우면 원래대로 돌아오므로 복호화 함수로 가린다.
    let masked = decrypt_distribute_doc_data(&plain).expect("256-byte payload");
    let cipher = Aes128::new_from_slice(&key).expect("AES-128 key size");
    let mut output = Vec::with_capacity(4 + 256 + data.len() + 16);
    output.extend_from_slice(
        &(u32::from(tags::HWPTAG_DISTRIBUTE_DOC_DATA) | (256 << 20)).to_le_bytes(),
    );
    output.extend_from_slice(&masked);
    for chunk in data.chunks(16) {
        let mut block = Block::<Aes128>::default();
        block[..chunk.len()].copy_from_slice(chunk);
        cipher.encrypt_block(&mut block);
        output.extend_from_slice(&block);
    }
    output
}

/// 배포용 스트림의 레코드를 벗기고 저장 형태(압축 그대로) 바이트를 돌려준다.
pub fn distribution_stream_payload(stream: &[u8]) -> Result<Vec<u8>, CryptoError> {
    decrypt_viewtext_payload(stream)
}

fn read_first_record(data: &[u8]) -> Result<Record, String> {
    use byteorder::{LittleEndian, ReadBytesExt};
    use std::io::{Cursor, Read};

    let mut cursor = Cursor::new(data);
    let header = cursor
        .read_u32::<LittleEndian>()
        .map_err(|error| error.to_string())?;
    let tag_id = (header & 0x3ff) as u16;
    let level = ((header >> 10) & 0x3ff) as u16;
    let mut size = header >> 20;
    if size == 0xfff {
        size = cursor
            .read_u32::<LittleEndian>()
            .map_err(|error| error.to_string())?;
    }
    let position = cursor.position() as usize;
    let end = position
        .checked_add(size as usize)
        .filter(|end| *end <= data.len())
        .ok_or_else(|| "레코드 데이터 부족".to_string())?;
    let mut record_data = vec![0_u8; end - position];
    cursor
        .read_exact(&mut record_data)
        .map_err(|error| error.to_string())?;
    Ok(Record {
        tag_id,
        level,
        size,
        data: record_data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_children_of_script_and_binary_storages_are_password_streams() {
        assert_eq!(password_extra_path("/Scripts"), None);
        assert_eq!(password_extra_path("BinData/"), None);
        assert_eq!(
            password_extra_path("scripts//file").as_deref(),
            Some("/Scripts/file")
        );
    }

    #[test]
    fn password_picture_reuse_requires_its_own_trailer() {
        let mut data = vec![42; 104];
        let old = encrypt_password_stream_for_test(&data, b"123456");
        assert!(!reusable_password_stream(&old, Hwp5Key::new(b"123456")));
        data.resize(112 + PASSWORD_TRAILER, 0);
        let current = encrypt_password_stream_for_test(&data, b"123456");
        assert!(reusable_password_stream(&current, Hwp5Key::new(b"123456")));
    }

    #[test]
    fn distribute_lcg_is_deterministic() {
        let mut left = MsvcLcg::new(12345);
        let mut right = MsvcLcg::new(12345);
        for _ in 0..10 {
            assert_eq!(left.rand(), right.rand());
        }
    }

    #[test]
    fn distribute_aes_matches_nist_vector() {
        let key = [
            0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6, 0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf,
            0x4f, 0x3c,
        ];
        let ciphertext = [
            0x39, 0x25, 0x84, 0x1d, 0x02, 0xdc, 0x09, 0xfb, 0xdc, 0x11, 0x85, 0x97, 0x19, 0x6a,
            0x0b, 0x32,
        ];
        assert_eq!(
            decrypt_aes_ecb(&ciphertext, &key),
            [
                0x32, 0x43, 0xf6, 0xa8, 0x88, 0x5a, 0x30, 0x8d, 0x31, 0x31, 0x98, 0xa2, 0xe0, 0x37,
                0x07, 0x34,
            ]
        );
    }

    #[test]
    fn password_limit_rejects_expanded_stream() {
        use flate2::write::DeflateEncoder;
        use flate2::Compression;
        use std::io::Write;

        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(&vec![b'A'; 1025]).expect("deflate input");
        let encrypted =
            encrypt_password_stream_for_test(&encoder.finish().expect("deflate"), b"pw");
        assert!(matches!(
            decrypt_password_protected_limited(&encrypted, b"pw", true, 1024),
            Err(CryptoError::DecompressedStreamLimitExceeded { max_bytes: 1024 })
        ));
    }
}

//! RFB 认证机制：VNC 密码、Apple DH、Apple RSA1/SRP。

use std::io::{Read, Write};

use aes::Aes128;
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockEncrypt, KeyInit};
use des::Des;
use md5::Md5;
use num_bigint::BigUint;
use pbkdf2::pbkdf2_hmac;
use rand::RngCore;
use rand::rngs::OsRng;
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use sha2::{Digest, Sha256, Sha512};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use mirrorage_core::wire::{Reader, read_exact_vec, read_u16_be, read_u32_be};

use crate::security::SecurityType;

const MIN_DH_BITS: u64 = 1024;
const MAX_DH_BYTES: usize = 1024;
const MIN_SRP_MODULUS_BYTES: usize = 256;
const MAX_SRP_ITERATIONS: u64 = 10_000_000;
const SRP_PRIVATE_BYTES: usize = 64;
const SRP_REPLY_LIMIT: usize = 1 << 16;
const RSA_KEY_REPLY_LIMIT: usize = 1 << 16;
const RSA_CREDENTIAL_SLOT: usize = 64;
const RSA_BLOCK_BYTES: usize = 256;

/// 认证输入错误。
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    /// 服务器拒绝认证。
    #[error("{_mrg_l0}{0}{_mrg_l1}", _mrg_l0 = mirrorage_core::locale::tr("认证被服务器拒绝（结果 ", "Authentication rejected by server (result "), _mrg_l1 = mirrorage_core::locale::tr("）", ")"))]
    Rejected(u32),
    /// 服务器未提供 SRP 挑战。
    #[error("{_mrg_l0}{0}{_mrg_l1}", _mrg_l0 = mirrorage_core::locale::tr("服务器未采用 SRP（挑战长度 ", "Server did not use SRP (challenge length "), _mrg_l1 = mirrorage_core::locale::tr("）", ")"))]
    SrpUnavailable(usize),
    /// 协议字段非法。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("认证协议错误: ", "Authentication protocol error: "))]
    Protocol(String),
    /// 密码学操作失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("密码学操作失败: ", "Cryptographic operation failed: "))]
    Crypto(String),
    /// 底层 I/O 失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("I/O 错误: ", "I/O error: "))]
    Io(#[from] std::io::Error),
}

impl From<mirrorage_core::Error> for AuthError {
    fn from(error: mirrorage_core::Error) -> Self {
        Self::Protocol(error.to_string())
    }
}

/// 认证结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthOutcome {
    /// 后续记录层或 Apple 扩展使用的包装密钥。
    pub wrap_key: Option<[u8; 16]>,
    /// 服务器 RSA 公钥的 SHA-256 指纹。
    pub server_fingerprint: Option<[u8; 32]>,
}

impl AuthOutcome {
    /// 无密钥、无指纹。
    pub const fn none() -> Self {
        Self {
            wrap_key: None,
            server_fingerprint: None,
        }
    }
}

/// 账号凭据；离开作用域时清零。
#[derive(Clone)]
pub struct Credentials {
    username: Zeroizing<String>,
    password: Zeroizing<String>,
}

impl Credentials {
    /// 创建凭据。
    pub fn new(username: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            username: Zeroizing::new(username.into()),
            password: Zeroizing::new(password.into()),
        }
    }

    /// 用户名。
    pub fn username(&self) -> &str {
        &self.username
    }

    /// 密码。
    pub fn password(&self) -> &str {
        &self.password
    }

    /// 校验 Apple 账号登录凭据。
    pub fn validate_apple(&self) -> Result<()> {
        if self.username.is_empty() || self.password.is_empty() {
            return Err(AuthError::Protocol(
                mirrorage_core::locale::tr(
                    "Apple 账号登录需要非空用户名和密码",
                    "Apple account login requires a nonempty username and password",
                )
                .into(),
            ));
        }
        validate_credential_block(&self.username, &self.password)
    }
}

/// 认证结果类型。
pub type Result<T> = std::result::Result<T, AuthError>;

/// 无认证。
pub fn authenticate_none() -> AuthOutcome {
    AuthOutcome::none()
}

/// VNC DES 挑战应答。
pub fn authenticate_vnc<S: Read + Write>(stream: &mut S, password: &[u8]) -> Result<AuthOutcome> {
    let mut challenge = [0_u8; 16];
    stream.read_exact(&mut challenge)?;
    let key = vnc_key(password);
    let cipher = Des::new_from_slice(&key).map_err(|error| AuthError::Crypto(error.to_string()))?;
    for block in challenge.as_chunks_mut::<8>().0 {
        cipher.encrypt_block(GenericArray::from_mut_slice(&mut block[..]));
    }
    stream.write_all(&challenge)?;
    stream.flush()?;
    Ok(AuthOutcome::none())
}

/// Apple security type 30：Diffie-Hellman 凭据交换。
pub fn authenticate_apple_dh<S: Read + Write>(
    stream: &mut S,
    username: &str,
    password: &str,
) -> Result<AuthOutcome> {
    let generator = read_u16_be(stream)?;
    let key_length = usize::from(read_u16_be(stream)?);
    if !(64..=MAX_DH_BYTES).contains(&key_length) {
        return Err(AuthError::Protocol(mirrorage_core::loc!(
            format,
            "Apple DH 密钥长度 {key_length} 不在 64 到 1024 字节",
            "Apple DH key length {key_length} is outside 64–1024 bytes"
        )));
    }
    if generator < 2 {
        return Err(AuthError::Protocol(mirrorage_core::loc!(
            format,
            "Apple DH 生成元 {generator} 小于 2",
            "Apple DH generator {generator} is below 2"
        )));
    }

    let modulus_bytes = read_exact_vec(stream, key_length)?;
    let server_public_bytes = read_exact_vec(stream, key_length)?;
    let modulus = BigUint::from_bytes_be(&modulus_bytes);
    let server_public = BigUint::from_bytes_be(&server_public_bytes);
    if modulus.bits() < MIN_DH_BITS || !modulus.bit(0) {
        return Err(AuthError::Protocol(
            mirrorage_core::locale::tr(
                "Apple DH 模数过弱或为偶数",
                "Apple DH modulus is too weak or even",
            )
            .into(),
        ));
    }
    let one = BigUint::from(1_u8);
    let upper = &modulus - &one;
    if server_public <= one || server_public >= upper {
        return Err(AuthError::Protocol(
            mirrorage_core::locale::tr(
                "Apple DH 服务器公钥越界",
                "Apple DH server public key out of range",
            )
            .into(),
        ));
    }

    let mut private_bytes = Zeroizing::new(vec![0_u8; key_length * 2]);
    OsRng.fill_bytes(&mut private_bytes[..]);
    let private = BigUint::from_bytes_be(&private_bytes);
    let client_public = BigUint::from(generator).modpow(&private, &modulus);
    let shared = server_public.modpow(&private, &modulus);
    let key = md5_key(&pad(&shared, key_length));

    let mut credentials = credential_block(username, password)?;
    aes_ecb_encrypt(&key, &mut credentials[..])?;
    let mut response = Vec::with_capacity(RSA_CREDENTIAL_SLOT * 2 + key_length);
    response.extend_from_slice(&credentials[..]);
    response.extend_from_slice(&pad(&client_public, key_length));
    stream.write_all(&response)?;
    stream.flush()?;

    Ok(AuthOutcome {
        wrap_key: Some(key),
        server_fingerprint: None,
    })
}

/// Apple security type 36：直接 SRP-6a。
pub fn authenticate_apple_srp<S: Read + Write>(
    stream: &mut S,
    username: &str,
    password: &str,
) -> Result<AuthOutcome> {
    let identity = srp_identity_message(username)?;
    let length = u32::try_from(identity.len()).map_err(|_| {
        AuthError::Protocol(
            mirrorage_core::locale::tr("SRP 身份消息过长", "SRP identity message too long").into(),
        )
    })?;
    let mut message = Vec::with_capacity(5 + identity.len());
    message.push(SecurityType::APPLE_SRP.code() as u8);
    message.extend_from_slice(&length.to_be_bytes());
    message.extend_from_slice(&identity);
    stream.write_all(&message)?;
    stream.flush()?;

    let key = run_srp(stream, password, SrpKind::Direct)?;
    Ok(AuthOutcome {
        wrap_key: Some(key),
        server_fingerprint: None,
    })
}

/// Apple security type 33：RSA1 信封内的 SRP-6a。
pub fn authenticate_apple_rsa_srp<S: Read + Write>(
    stream: &mut S,
    username: &str,
    password: &str,
) -> Result<AuthOutcome> {
    let (server_key, fingerprint) = rsa1_init(stream)?;
    let identity = srp_identity_message(username)?;
    let encrypted = rsa_encrypt(&server_key, &identity)?;
    if encrypted.len() != RSA_BLOCK_BYTES {
        return Err(AuthError::Protocol(mirrorage_core::loc!(
            format,
            "RSA 密文长度 {}，期望 {RSA_BLOCK_BYTES}",
            "RSA ciphertext length {}, expected {RSA_BLOCK_BYTES}",
            encrypted.len()
        )));
    }
    let mut body = Vec::with_capacity(2 + encrypted.len() + 384);
    body.extend_from_slice(
        &u16::try_from(encrypted.len())
            .map_err(|_| {
                AuthError::Protocol(
                    mirrorage_core::locale::tr("RSA 密文过长", "RSA ciphertext too long").into(),
                )
            })?
            .to_be_bytes(),
    );
    body.extend_from_slice(&encrypted);
    body.resize(body.len() + 384, 0);
    let message = rsa_envelope(2, &body);
    stream.write_all(&message)?;
    stream.flush()?;

    let key = run_srp(stream, password, SrpKind::Rsa)?;
    Ok(AuthOutcome {
        wrap_key: Some(key),
        server_fingerprint: Some(fingerprint),
    })
}

/// Apple security type 33：RSA1 信封内的 AES 凭据明文回退。
pub fn authenticate_apple_rsa_plain<S: Read + Write>(
    stream: &mut S,
    username: &str,
    password: &str,
) -> Result<AuthOutcome> {
    let (server_key, fingerprint) = rsa1_init(stream)?;
    let mut key = [0_u8; 16];
    OsRng.fill_bytes(&mut key);
    let mut credentials = credential_block(username, password)?;
    aes_ecb_encrypt(&key, &mut credentials[..])?;
    let encrypted_key = rsa_encrypt(&server_key, &key)?;

    let mut body = Vec::with_capacity(RSA_CREDENTIAL_SLOT * 2 + 2 + encrypted_key.len());
    body.extend_from_slice(&credentials[..]);
    body.extend_from_slice(
        &u16::try_from(encrypted_key.len())
            .map_err(|_| {
                AuthError::Protocol(
                    mirrorage_core::locale::tr("RSA 密钥密文过长", "RSA key ciphertext too long")
                        .into(),
                )
            })?
            .to_le_bytes(),
    );
    body.extend_from_slice(&encrypted_key);
    let message = rsa_envelope(1, &body);
    stream.write_all(&message)?;
    stream.flush()?;

    let _padding = read_u32_be(stream)?;
    Ok(AuthOutcome {
        wrap_key: Some(key),
        server_fingerprint: Some(fingerprint),
    })
}

/// 把指纹格式化为大写十六进制。
pub fn fingerprint_hex(fingerprint: &[u8; 32]) -> String {
    use std::fmt::Write as _;

    let mut text = String::with_capacity(64);
    for byte in fingerprint {
        let _ = write!(text, "{byte:02X}");
    }
    text
}

/// SRP 信封类型。
#[derive(Clone, Copy)]
enum SrpKind {
    Rsa,
    Direct,
}

/// 执行 SRP 挑战、证明与服务器证明校验。
fn run_srp(stream: &mut (impl Read + Write), password: &str, kind: SrpKind) -> Result<[u8; 16]> {
    let challenge_fields = read_srp_fields(stream, kind)?;
    let challenge = parse_challenge(&challenge_fields)?;
    let proof = solve_srp(&challenge, password)?;
    write_srp_fields(stream, kind, &proof.fields)?;

    let verification = read_srp_fields(stream, kind)?;
    let mut reader = Reader::new(&verification);
    let proof_length = usize::from(reader.u8()?);
    let server_proof = reader.take(proof_length)?;
    if server_proof
        .ct_eq(proof.expected_server_proof.as_slice())
        .unwrap_u8()
        != 1
    {
        return Err(AuthError::Protocol(
            mirrorage_core::locale::tr("服务器 SRP 证明不匹配", "Server SRP proof mismatch").into(),
        ));
    }

    let digest = Sha256::digest(proof.session_key);
    let mut key = [0_u8; 16];
    key.copy_from_slice(&digest[..16]);
    Ok(key)
}

/// 读取 security 33/36 的挑战字段。
fn read_srp_fields(stream: &mut (impl Read + Write), kind: SrpKind) -> Result<Vec<u8>> {
    match kind {
        SrpKind::Rsa => {
            let reply = read_sized(stream, SRP_REPLY_LIMIT)?;
            if reply.len() < 6 {
                return Err(AuthError::Protocol(mirrorage_core::loc!(
                    format,
                    "security 33 回复 {} 字节，至少需要 6 字节",
                    "security 33 response {} bytes, requires at least 6",
                    reply.len()
                )));
            }
            let length = usize::from(u16::from_be_bytes([reply[4], reply[5]]));
            if length == 0 {
                let result = read_u32_be(stream)?;
                return Err(AuthError::Rejected(result));
            }
            if reply.len() < 10 {
                return Err(AuthError::Protocol(mirrorage_core::loc!(
                    format,
                    "security 33 回复 {} 字节，至少需要 10 字节",
                    "security 33 response {} bytes, requires at least 10",
                    reply.len()
                )));
            }
            if length < 4 || 6 + length > reply.len() {
                return Err(AuthError::Protocol(
                    mirrorage_core::locale::tr(
                        "security 33 回复长度非法",
                        "Invalid security 33 response length",
                    )
                    .into(),
                ));
            }
            Ok(reply[10..6 + length].to_vec())
        }
        SrpKind::Direct => {
            let size = read_u32_be(stream)? as usize;
            if size < 4 {
                if size == 0 {
                    return Err(AuthError::Protocol(
                        mirrorage_core::locale::tr(
                            "服务器提前返回空 SRP 结果",
                            "Server returned empty SRP result prematurely",
                        )
                        .into(),
                    ));
                }
                return Err(AuthError::Rejected(size as u32));
            }
            if size > SRP_REPLY_LIMIT {
                return Err(AuthError::Protocol(
                    mirrorage_core::locale::tr(
                        "服务器 SRP 回复超过 64 KiB",
                        "Server SRP response exceeds 64 KiB",
                    )
                    .into(),
                ));
            }
            let reply = read_exact_vec(stream, size)?;
            Ok(reply[4..].to_vec())
        }
    }
}

/// 发送 security 33/36 的证明字段。
fn write_srp_fields(stream: &mut (impl Read + Write), kind: SrpKind, fields: &[u8]) -> Result<()> {
    let message = match kind {
        SrpKind::Rsa => {
            let body_length = 4 + fields.len();
            let mut envelope = Vec::with_capacity(6 + fields.len());
            envelope.extend_from_slice(
                &u16::try_from(body_length)
                    .map_err(|_| {
                        AuthError::Protocol(
                            mirrorage_core::locale::tr("SRP 字段超过 u16", "SRP field exceeds u16")
                                .into(),
                        )
                    })?
                    .to_be_bytes(),
            );
            envelope.extend_from_slice(
                &u32::try_from(fields.len())
                    .map_err(|_| {
                        AuthError::Protocol(
                            mirrorage_core::locale::tr("SRP 字段超过 u32", "SRP field exceeds u32")
                                .into(),
                        )
                    })?
                    .to_be_bytes(),
            );
            envelope.extend_from_slice(fields);
            if envelope.len() < 1076 - 8 {
                envelope.resize(1076 - 8, 0);
            }
            rsa_envelope(2, &envelope)
        }
        SrpKind::Direct => {
            let mut message = Vec::with_capacity(8 + fields.len());
            message.extend_from_slice(
                &u32::try_from(4 + fields.len())
                    .map_err(|_| {
                        AuthError::Protocol(
                            mirrorage_core::locale::tr("SRP 字段超过 u32", "SRP field exceeds u32")
                                .into(),
                        )
                    })?
                    .to_be_bytes(),
            );
            message.extend_from_slice(
                &u32::try_from(fields.len())
                    .map_err(|_| {
                        AuthError::Protocol(
                            mirrorage_core::locale::tr("SRP 字段超过 u32", "SRP field exceeds u32")
                                .into(),
                        )
                    })?
                    .to_be_bytes(),
            );
            message.extend_from_slice(fields);
            message
        }
    };
    stream.write_all(&message)?;
    stream.flush()?;
    Ok(())
}

/// 解析 SRP 挑战。
struct Challenge {
    modulus_bytes: Vec<u8>,
    generator: BigUint,
    salt: Vec<u8>,
    server_public_bytes: Vec<u8>,
    iterations: u64,
    options: Vec<u8>,
}

fn parse_challenge(fields: &[u8]) -> Result<Challenge> {
    let mut reader = Reader::new(fields);
    reader.u8()?;

    let modulus_length = usize::from(reader.u16_be()?);
    let modulus_bytes = reader.take(modulus_length)?.to_vec();
    let generator_length = usize::from(reader.u16_be()?);
    let generator_bytes = reader.take(generator_length)?.to_vec();
    let salt_length = usize::from(reader.u8()?);
    let salt = reader.take(salt_length)?.to_vec();
    let public_length = usize::from(reader.u16_be()?);
    let server_public_bytes = reader.take(public_length)?.to_vec();
    let iterations = reader.u64_be()?;
    let options_length = usize::from(reader.u16_be()?);
    let options = reader.take(options_length)?.to_vec();

    if modulus_bytes.len() < MIN_SRP_MODULUS_BYTES {
        return Err(AuthError::Protocol(mirrorage_core::loc!(
            format,
            "SRP 模数 {} 字节，至少需要 {MIN_SRP_MODULUS_BYTES} 字节",
            "SRP modulus {} bytes, requires at least {MIN_SRP_MODULUS_BYTES} bytes",
            modulus_bytes.len()
        )));
    }
    if iterations == 0 || iterations > MAX_SRP_ITERATIONS {
        return Err(AuthError::Protocol(mirrorage_core::loc!(
            format,
            "SRP 迭代次数 {iterations} 超出 1 到 {MAX_SRP_ITERATIONS}",
            "SRP iterations {iterations} outside 1–{MAX_SRP_ITERATIONS}"
        )));
    }
    let modulus = BigUint::from_bytes_be(&modulus_bytes);
    let generator = BigUint::from_bytes_be(&generator_bytes);
    let server_public = BigUint::from_bytes_be(&server_public_bytes);
    if generator < BigUint::from(2_u8) {
        return Err(AuthError::Protocol(
            mirrorage_core::locale::tr("SRP 生成元过小", "SRP generator too small").into(),
        ));
    }
    if &server_public % &modulus == BigUint::from(0_u8) {
        return Err(AuthError::Protocol(
            mirrorage_core::locale::tr("SRP 服务器公钥为零", "SRP server public key is zero")
                .into(),
        ));
    }

    Ok(Challenge {
        modulus_bytes,
        generator,
        salt,
        server_public_bytes,
        iterations,
        options,
    })
}

/// SRP 客户端证明。
struct Proof {
    fields: Vec<u8>,
    expected_server_proof: [u8; 64],
    session_key: [u8; 64],
}

fn solve_srp(challenge: &Challenge, password: &str) -> Result<Proof> {
    let width = challenge.modulus_bytes.len();
    let modulus = BigUint::from_bytes_be(&challenge.modulus_bytes);
    let generator = &challenge.generator;
    let server_public = BigUint::from_bytes_be(&challenge.server_public_bytes);
    let generator_padded = pad(generator, width);

    let multiplier =
        BigUint::from_bytes_be(&sha512(&[&challenge.modulus_bytes, &generator_padded]));
    let mut private_bytes = [0_u8; SRP_PRIVATE_BYTES];
    OsRng.fill_bytes(&mut private_bytes);
    let private = BigUint::from_bytes_be(&private_bytes);
    let client_public = generator.modpow(&private, &modulus);
    let client_public_bytes = pad(&client_public, width);
    let server_public_padded = pad(&server_public, width);

    let scrambler = BigUint::from_bytes_be(&sha512(&[&client_public_bytes, &server_public_padded]));
    let derived_key = password_key(password, &challenge.salt, challenge.iterations)?;
    let inner = sha512(&[&b":"[..], &derived_key]);
    let secret = BigUint::from_bytes_be(&sha512(&[&challenge.salt, &inner])) % &modulus;

    let kgx = (&multiplier * &generator.modpow(&secret, &modulus)) % &modulus;
    let base = (&server_public + &modulus - kgx) % &modulus;
    let exponent = &private + &scrambler * &secret;
    let premaster = base.modpow(&exponent, &modulus);
    let session_key = sha512(&[&pad(&premaster, width)]);

    let modulus_hash = sha512(&[&challenge.modulus_bytes]);
    let generator_hash = sha512(&[&generator_padded]);
    let xor: Vec<u8> = modulus_hash
        .iter()
        .zip(generator_hash.iter())
        .map(|(left, right)| left ^ right)
        .collect();
    let empty_hash = sha512(&[]);
    let client_proof = sha512(&[
        &xor,
        &empty_hash,
        &challenge.salt,
        &client_public_bytes,
        &server_public_padded,
        &session_key,
    ]);
    let expected_server_proof = sha512(&[&client_public_bytes, &client_proof, &session_key]);

    let mut fields = Vec::new();
    fields.extend_from_slice(
        &u16::try_from(client_public_bytes.len())
            .map_err(|_| {
                AuthError::Protocol(
                    mirrorage_core::locale::tr("SRP 公钥超过 u16", "SRP public key exceeds u16")
                        .into(),
                )
            })?
            .to_be_bytes(),
    );
    fields.extend_from_slice(&client_public_bytes);
    fields.push(u8::try_from(client_proof.len()).map_err(|_| {
        AuthError::Protocol(
            mirrorage_core::locale::tr("SRP 证明超过 u8", "SRP proof exceeds u8").into(),
        )
    })?);
    fields.extend_from_slice(&client_proof);
    fields.extend_from_slice(
        &u16::try_from(challenge.options.len())
            .map_err(|_| {
                AuthError::Protocol(
                    mirrorage_core::locale::tr("SRP 选项超过 u16", "SRP options exceed u16").into(),
                )
            })?
            .to_be_bytes(),
    );
    fields.extend_from_slice(&challenge.options);
    fields.push(16);
    let mut client_random = [0_u8; 16];
    OsRng.fill_bytes(&mut client_random);
    fields.extend_from_slice(&client_random);

    Ok(Proof {
        fields,
        expected_server_proof,
        session_key,
    })
}

/// PBKDF2-HMAC-SHA512 导出密码密钥。
fn password_key(password: &str, salt: &[u8], iterations: u64) -> Result<[u8; 128]> {
    let rounds = u32::try_from(iterations).map_err(|_| {
        AuthError::Protocol(
            mirrorage_core::locale::tr("SRP 迭代次数超过 u32", "SRP iterations exceed u32").into(),
        )
    })?;
    let mut key = [0_u8; 128];
    pbkdf2_hmac::<Sha512>(password.as_bytes(), salt, rounds, &mut key);
    Ok(key)
}

/// 请求服务器 RSA 公钥并返回指纹。
fn rsa1_init(stream: &mut (impl Read + Write)) -> Result<(RsaPublicKey, [u8; 32])> {
    let envelope = rsa_envelope(0, &[0, 0]);
    let mut request = Vec::with_capacity(1 + envelope.len());
    request.push(SecurityType::APPLE_RSA.code() as u8);
    request.extend_from_slice(&envelope);
    stream.write_all(&request)?;
    stream.flush()?;

    let reply = read_sized(stream, RSA_KEY_REPLY_LIMIT)?;
    if reply.len() < 6 {
        return Err(AuthError::Protocol(mirrorage_core::loc!(
            format,
            "RSA1 公钥回复 {} 字节，至少需要 6 字节",
            "RSA1 public key response {} bytes, requires at least 6 bytes",
            reply.len()
        )));
    }
    let key_length = usize::from(u16::from_be_bytes([reply[4], reply[5]]));
    if key_length == 0 || 6 + key_length > reply.len() {
        return Err(AuthError::Protocol(
            mirrorage_core::locale::tr("RSA1 公钥长度非法", "Invalid RSA1 public key length")
                .into(),
        ));
    }
    let der = &reply[6..6 + key_length];
    let key = RsaPublicKey::from_public_key_der(der)
        .or_else(|_| RsaPublicKey::from_pkcs1_der(der))
        .map_err(|error| {
            AuthError::Crypto(mirrorage_core::loc!(
                format,
                "解析服务器 RSA 公钥: {error}",
                "Parse server RSA public key: {error}"
            ))
        })?;
    let digest = Sha256::digest(der);
    let mut fingerprint = [0_u8; 32];
    fingerprint.copy_from_slice(&digest);
    Ok((key, fingerprint))
}

/// 构造 RSA1 信封。
fn rsa_envelope(kind: u16, body: &[u8]) -> Vec<u8> {
    let length = 8 + body.len();
    let mut message = Vec::with_capacity(length);
    message.extend_from_slice(&(length as u32).to_be_bytes());
    message.extend_from_slice(&[0x01, 0x00]);
    message.extend_from_slice(b"RSA1");
    message.extend_from_slice(&kind.to_be_bytes());
    message.extend_from_slice(body);
    message
}

/// 构造 SRP 身份消息。
fn srp_identity_message(username: &str) -> Result<Vec<u8>> {
    let username_length = u16::try_from(username.len()).map_err(|_| {
        AuthError::Protocol(
            mirrorage_core::locale::tr("用户名超过 u16", "Username exceeds u16").into(),
        )
    })?;
    let mut body = Vec::with_capacity(7 + username.len());
    body.extend_from_slice(&0_u16.to_be_bytes());
    body.extend_from_slice(&username_length.to_be_bytes());
    body.extend_from_slice(username.as_bytes());
    body.extend_from_slice(&0_u16.to_be_bytes());
    body.push(0);
    let mut message = Vec::with_capacity(4 + body.len());
    message.extend_from_slice(
        &u32::try_from(body.len())
            .map_err(|_| {
                AuthError::Protocol(
                    mirrorage_core::locale::tr("SRP 身份消息过长", "SRP identity message too long")
                        .into(),
                )
            })?
            .to_be_bytes(),
    );
    message.extend_from_slice(&body);
    Ok(message)
}

/// RSA PKCS#1 v1.5 加密。
fn rsa_encrypt(key: &RsaPublicKey, data: &[u8]) -> Result<Vec<u8>> {
    key.encrypt(&mut OsRng, Pkcs1v15Encrypt, data)
        .map_err(|error| {
            AuthError::Crypto(mirrorage_core::loc!(
                format,
                "RSA 加密: {error}",
                "RSA encryption: {error}"
            ))
        })
}

/// 生成 128 字节凭据块。
fn credential_block(username: &str, password: &str) -> Result<Zeroizing<[u8; 128]>> {
    validate_credential_block(username, password)?;
    let mut block = Zeroizing::new([0_u8; 128]);
    OsRng.fill_bytes(&mut block[..]);
    block[..username.len()].copy_from_slice(username.as_bytes());
    block[username.len()] = 0;
    block[RSA_CREDENTIAL_SLOT..RSA_CREDENTIAL_SLOT + password.len()]
        .copy_from_slice(password.as_bytes());
    block[RSA_CREDENTIAL_SLOT + password.len()] = 0;
    Ok(block)
}

/// 校验 64 字节槽位约束。
fn validate_credential_block(username: &str, password: &str) -> Result<()> {
    if username.len() > 63 || password.len() > 63 {
        return Err(AuthError::Protocol(
            mirrorage_core::locale::tr(
                "用户名或密码超过 63 字节",
                "Username or password exceeds 63 bytes",
            )
            .into(),
        ));
    }
    if username.as_bytes().contains(&0) || password.as_bytes().contains(&0) {
        return Err(AuthError::Protocol(
            mirrorage_core::locale::tr("用户名或密码包含 NUL", "Username or password contains NUL")
                .into(),
        ));
    }
    Ok(())
}

/// AES-128-ECB 原地加密。
/// 加密会话选择的 64+64 凭据块（AES-128-ECB）。
pub fn encrypt_session_credentials(
    wrap_key: &[u8; 16],
    username: &str,
    password: &str,
) -> Result<[u8; 128]> {
    if username.len() > 63 || password.len() > 63 {
        return Err(AuthError::Protocol(
            mirrorage_core::locale::tr(
                "会话选择凭据超过 63 字节",
                "Session selection credentials exceed 63 bytes",
            )
            .into(),
        ));
    }
    let mut block = [0_u8; 128];
    block[..username.len()].copy_from_slice(username.as_bytes());
    block[64..64 + password.len()].copy_from_slice(password.as_bytes());
    aes_ecb_encrypt(wrap_key, &mut block)?;
    Ok(block)
}

/// 加密 Apple 包装块。
pub(crate) fn aes_ecb_encrypt(key: &[u8; 16], data: &mut [u8]) -> Result<()> {
    if !data.len().is_multiple_of(16) {
        return Err(AuthError::Protocol(
            mirrorage_core::locale::tr(
                "AES-ECB 输入不是 16 字节倍数",
                "AES-ECB input is not a multiple of 16 bytes",
            )
            .into(),
        ));
    }
    let cipher =
        Aes128::new_from_slice(key).map_err(|error| AuthError::Crypto(error.to_string()))?;
    for block in data.as_chunks_mut::<16>().0 {
        cipher.encrypt_block(GenericArray::from_mut_slice(&mut block[..]));
    }
    Ok(())
}

/// VNC 密码转 DES 密钥。
fn vnc_key(password: &[u8]) -> [u8; 8] {
    let mut key = [0_u8; 8];
    for (destination, source) in key.iter_mut().zip(password.iter().take(8)) {
        *destination = source.reverse_bits();
    }
    key
}

/// MD5 摘要作为 Apple DH 密钥。
fn md5_key(data: &[u8]) -> [u8; 16] {
    let digest = Md5::digest(data);
    let mut key = [0_u8; 16];
    key.copy_from_slice(&digest);
    key
}

/// 大端填充到固定宽度。
fn pad(value: &BigUint, width: usize) -> Vec<u8> {
    let raw = value.to_bytes_be();
    if raw.len() >= width {
        return raw[raw.len() - width..].to_vec();
    }
    let mut padded = vec![0_u8; width - raw.len()];
    padded.extend_from_slice(&raw);
    padded
}

/// SHA-512 多段摘要。
fn sha512(parts: &[&[u8]]) -> [u8; 64] {
    let mut hasher = Sha512::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}

/// 读取带 u32 长度前缀且有上限的消息。
fn read_sized(stream: &mut impl Read, limit: usize) -> Result<Vec<u8>> {
    let length = read_u32_be(stream)? as usize;
    if length > limit {
        return Err(AuthError::Protocol(mirrorage_core::loc!(
            format,
            "认证消息 {length} 字节超过 {limit} 字节上限",
            "Authentication message {length} bytes exceeds the {limit}-byte limit"
        )));
    }
    read_exact_vec(stream, length).map_err(AuthError::from)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use num_bigint::BigUint;

    use super::{
        AuthError, SecurityType, credential_block, pad, rsa_envelope, srp_identity_message, vnc_key,
    };

    #[test]
    fn vnc_key_reverses_password_bits() {
        assert_eq!(vnc_key(b"pass"), [0x0e, 0x86, 0xce, 0xce, 0, 0, 0, 0]);
        assert_eq!(
            vnc_key(b"123456789"),
            [0x8c, 0x4c, 0xcc, 0x2c, 0xac, 0x6c, 0xec, 0x1c]
        );
    }

    #[test]
    fn rsa_envelope_matches_screensharing_layout() {
        assert_eq!(
            rsa_envelope(0, &[0, 0]),
            [0, 0, 0, 10, 0x01, 0x00, b'R', b'S', b'A', b'1', 0, 0, 0, 0]
        );
    }

    #[test]
    fn srp_identity_message_matches_go_layout() {
        assert_eq!(
            srp_identity_message("alice").expect("身份消息"),
            [
                0, 0, 0, 12, 0, 0, 0, 5, b'a', b'l', b'i', b'c', b'e', 0, 0, 0
            ]
        );
    }

    #[test]
    fn credential_block_places_slots_and_rejects_bad_input() {
        let block = credential_block("alice", "secret").expect("凭据块");
        assert_eq!(&block[..5], b"alice");
        assert_eq!(block[5], 0);
        assert_eq!(&block[64..70], b"secret");
        assert_eq!(block[70], 0);
        assert!(credential_block(&"u".repeat(64), "p").is_err());
        assert!(credential_block("u", &"p".repeat(64)).is_err());
        assert!(credential_block("u\0", "p").is_err());
    }

    #[test]
    fn pad_keeps_fixed_width() {
        assert_eq!(pad(&BigUint::from(0x1234_u32), 4), [0, 0, 0x12, 0x34]);
        assert_eq!(pad(&BigUint::from(0x1234_u32), 2), [0x12, 0x34]);
    }

    #[test]
    fn apple_dh_rejects_weak_modulus() {
        let mut wire = Vec::new();
        wire.extend_from_slice(&2_u16.to_be_bytes());
        wire.extend_from_slice(&64_u16.to_be_bytes());
        wire.extend_from_slice(&[0_u8; 64]);
        wire.extend_from_slice(&[0_u8; 64]);
        let mut stream = Cursor::new(wire);
        let error =
            super::authenticate_apple_dh(&mut stream, "u", "p").expect_err("弱模数必须拒绝");
        assert!(matches!(error, AuthError::Protocol(_)));
    }

    #[test]
    fn security_type_display_is_stable() {
        assert_eq!(SecurityType::APPLE_RSA.code(), 33);
        assert_eq!(SecurityType::APPLE_SRP.to_string(), "apple-srp(36)");
    }
}

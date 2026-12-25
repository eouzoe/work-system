use super::*;

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex_encode(&h.finalize())
}

pub fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hex_decode(text: &str) -> Result<Vec<u8>, String> {
    let t = text.trim();
    if !t.len().is_multiple_of(2) {
        return Err("hex odd length".to_string());
    }
    let mut out = Vec::with_capacity(t.len() / 2);
    let bytes = t.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let hi = (bytes[i] as char).to_digit(16).ok_or("hex digit")?;
        let lo = (bytes[i + 1] as char).to_digit(16).ok_or("hex digit")?;
        out.push(((hi << 4) | lo) as u8);
    }
    Ok(out)
}

pub fn hmac_sha256_hex(key: &[u8], data: &[u8]) -> String {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;
    type HmacSha256 = Hmac<Sha256>;
    let mut mac = HmacSha256::new_from_slice(key).expect("hmac key any size");
    mac.update(data);
    hex_encode(&mac.finalize().into_bytes())
}

pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

pub(crate) fn read_secret_file(path: &Path) -> Result<Vec<u8>, KernelError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path)?.permissions().mode() & 0o777;
    if mode != 0o600 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    let text = std::fs::read_to_string(path)?;
    if text.trim().is_empty() {
        return Err(KernelError::SecretCorrupt);
    }
    let bytes = hex_decode(&text).map_err(|_| KernelError::SecretCorrupt)?;
    if bytes.len() != 32 {
        return Err(KernelError::SecretCorrupt);
    }
    Ok(bytes)
}

pub(crate) fn load_or_create_secret(path: &Path) -> Result<Vec<u8>, KernelError> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    let lock_path = path.with_extension("lock");
    let lock_file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&lock_path)?;
    let fd = lock_file.as_raw_fd();
    loop {
        if unsafe { libc::flock(fd, libc::LOCK_EX) } == 0 {
            break;
        }
        let err = std::io::Error::last_os_error();
        if err.kind() != std::io::ErrorKind::Interrupted {
            return Err(KernelError::Io(err.into()));
        }
    }
    let result = (|| {
        if path.exists() {
            return read_secret_file(path);
        }
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|e| {
            KernelError::Io(IoFailure::new(
                std::io::ErrorKind::Other,
                format!("getrandom failed: {e}"),
            ))
        })?;
        let encoded = hex_encode(&bytes);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
        {
            Ok(mut f) => {
                f.write_all(format!("{encoded}\n").as_bytes())?;
                f.sync_all()?;
                if let Some(parent) = path.parent() {
                    sync_dir(parent)?;
                }
                Ok(bytes.to_vec())
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                for _ in 0..50 {
                    match read_secret_file(path) {
                        Ok(existing) => return Ok(existing),
                        Err(KernelError::SecretCorrupt) => {
                            std::thread::sleep(std::time::Duration::from_millis(10))
                        }
                        Err(e) => return Err(e),
                    }
                }
                Err(KernelError::SecretCorrupt)
            }
            Err(e) => Err(KernelError::Io(e.into())),
        }
    })();
    unsafe {
        libc::flock(fd, libc::LOCK_UN);
    }
    result
}

pub fn ed25519_pubkey_hex_from_seed(seed: &[u8; 32]) -> String {
    hex_encode(
        &ed25519_dalek::SigningKey::from_bytes(seed)
            .verifying_key()
            .to_bytes(),
    )
}

pub fn ed25519_sign_hex(seed: &[u8; 32], message: &[u8]) -> String {
    use ed25519_dalek::Signer;
    hex_encode(
        &ed25519_dalek::SigningKey::from_bytes(seed)
            .sign(message)
            .to_bytes(),
    )
}

pub fn ed25519_verify_hex(pubkey_hex: &str, message: &[u8], sig_hex: &str) -> bool {
    let Ok(pubkey_bytes) = hex_decode(pubkey_hex) else {
        return false;
    };
    let Ok(pubkey_array) = <[u8; 32]>::try_from(pubkey_bytes.as_slice()) else {
        return false;
    };
    let Ok(verifying) = ed25519_dalek::VerifyingKey::from_bytes(&pubkey_array) else {
        return false;
    };
    let Ok(sig_bytes) = hex_decode(sig_hex) else {
        return false;
    };
    let Ok(sig_array) = <[u8; 64]>::try_from(sig_bytes.as_slice()) else {
        return false;
    };
    verifying
        .verify_strict(message, &ed25519_dalek::Signature::from_bytes(&sig_array))
        .is_ok()
}

pub(crate) fn engine_signing_key(secret: &[u8]) -> Option<ed25519_dalek::SigningKey> {
    let seed: [u8; 32] = secret.try_into().ok()?;
    Some(ed25519_dalek::SigningKey::from_bytes(&seed))
}

pub fn command_signing_bytes(command_id: &str, order: &str, command: &Command) -> Vec<u8> {
    let wire = serde_json::to_string(&command.to_wire()).unwrap_or_default();
    let mut signing = format!("ws-cmd-v1|{command_id}|{order}|{}|{wire}", command.kind());
    if let Command::Accept(c) = command
        && !c.sealed.is_empty()
    {
        signing.push_str(&format!(
            "|sealed={}",
            serde_json::to_string(&c.sealed).unwrap_or_default()
        ));
    }
    signing.into_bytes()
}

pub fn apply_command_signature(
    seed: &[u8; 32],
    command_id: &str,
    order: &str,
    command: &mut Command,
) {
    let pubkey = ed25519_pubkey_hex_from_seed(seed);
    match command {
        Command::Plan(c) => c.pubkey = pubkey,
        Command::Offer(c) => c.pubkey = pubkey,
        Command::Take(c) => c.pubkey = pubkey,
        Command::Refresh(c) => c.pubkey = pubkey,
        Command::Commit(c) => c.pubkey = pubkey,
        Command::HandIn(c) => c.pubkey = pubkey,
        Command::Accept(c) => c.pubkey = pubkey,
        Command::Release(c) => c.pubkey = pubkey,
        Command::SealCommit(c) => c.pubkey = pubkey,
        Command::MemberRegistered(c) => c.pubkey = pubkey,
        Command::MemberRevoked(c) => c.pubkey = pubkey,
        Command::MemberRoleAssigned(c) => c.pubkey = pubkey,
        Command::OrderDeclared(c) => c.pubkey = pubkey,
        _ => {}
    }
    let sig = ed25519_sign_hex(seed, &command_signing_bytes(command_id, order, command));
    match command {
        Command::Plan(c) => c.sig = sig,
        Command::Offer(c) => c.sig = sig,
        Command::Take(c) => c.sig = sig,
        Command::Refresh(c) => c.sig = sig,
        Command::Commit(c) => c.sig = sig,
        Command::HandIn(c) => c.sig = sig,
        Command::Accept(c) => c.sig = sig,
        Command::Release(c) => c.sig = sig,
        Command::SealCommit(c) => c.sig = sig,
        Command::MemberRegistered(c) => c.sig = sig,
        Command::MemberRevoked(c) => c.sig = sig,
        Command::MemberRoleAssigned(c) => c.sig = sig,
        Command::OrderDeclared(c) => c.sig = sig,
        _ => {}
    }
}

pub fn derive_session_seed(secret: &[u8], session: &str) -> Option<[u8; 32]> {
    if secret.len() != 32 {
        return None;
    }
    let message = format!("ws-session-seed-v1|{session}");
    let hex = hmac_sha256_hex(secret, message.as_bytes());
    let bytes = hex_decode(&hex).ok()?;
    <[u8; 32]>::try_from(bytes.as_slice()).ok()
}

pub fn sealed_commitment(
    salt: &str,
    run: &str,
    bound: i64,
    metric: &str,
    direction: &crate::orderdef::Direction,
) -> String {
    let dir = match direction {
        crate::orderdef::Direction::LowerBetter => "lower_better",
        crate::orderdef::Direction::HigherBetter => "higher_better",
    };
    sha256_hex(format!("ws-sealed-v1|{salt}|{run}|{bound}|{metric}|{dir}").as_bytes())
}

pub fn parse_iso_ms(s: &str) -> u64 {
    use time::OffsetDateTime;
    use time::format_description::well_known::Rfc3339;
    OffsetDateTime::parse(s, &Rfc3339)
        .map(|d| (d.unix_timestamp_nanos() / 1_000_000).max(0) as u64)
        .unwrap_or(0)
}

pub(crate) fn now_iso() -> String {
    use time::OffsetDateTime;
    use time::format_description::well_known::Rfc3339;
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_default()
}

pub(crate) fn quality_signing_bytes(
    order: &str,
    stage: &str,
    seq: u64,
    quality: &crate::orderdef::Quality,
) -> Vec<u8> {
    let mut probe = quality.clone();
    probe.sig = String::new();
    let body = serde_json::to_string(&probe).unwrap_or_default();
    format!("ws-quality-v1|{order}|{stage}|{seq}|{body}").into_bytes()
}

pub(crate) fn credential_signing_bytes(payload: &CapabilityPayload) -> Vec<u8> {
    let body = serde_json::to_string(payload).unwrap_or_default();
    format!("ws-credential-v2|{body}").into_bytes()
}

pub(crate) fn capability_digest_bytes(payload: &CapabilityPayload) -> Vec<u8> {
    serde_json::json!({
        "attempt": payload.attempt,
        "expiresAt": payload.expires_at,
        "nonce": payload.nonce,
        "order": payload.order,
        "session": payload.session,
        "stage": payload.stage,
    })
    .to_string()
    .into_bytes()
}

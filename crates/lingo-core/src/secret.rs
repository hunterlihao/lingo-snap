//! API Key 本地加密存储：Windows 下使用 DPAPI（当前用户范围），格式 `dpapi:<base64>`
//!
//! 兼容旧版明文配置：不以 `dpapi:` 开头的值原样使用。

const PREFIX: &str = "dpapi:";

/// 加密明文 Key：空串或已加密则原样返回；加密失败时回退明文，不阻断保存
pub fn encrypt_key(plain: &str) -> String {
    if plain.trim().is_empty() || plain.starts_with(PREFIX) {
        return plain.to_string();
    }
    #[cfg(windows)]
    {
        if let Some(b64) = dpapi::protect(plain) {
            return format!("{}{}", PREFIX, b64);
        }
    }
    plain.to_string()
}

/// 解密存储的 Key：无前缀视为旧版明文；解密失败返回 Err
pub fn decrypt_key(stored: &str) -> Result<String, String> {
    if stored.is_empty() {
        return Ok(String::new());
    }
    if !stored.starts_with(PREFIX) {
        return Ok(stored.to_string());
    }
    #[cfg(windows)]
    {
        dpapi::unprotect(&stored[PREFIX.len()..])
    }
    #[cfg(not(windows))]
    {
        Ok(stored.to_string())
    }
}

#[cfg(windows)]
mod dpapi {
    use base64::Engine;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB,
    };

    /// CRYPTPROTECT_UI_FORBIDDEN
    const UI_FORBIDDEN: u32 = 0x1;

    fn to_blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        }
    }

    fn take_blob(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        if blob.pbData.is_null() || blob.cbData == 0 {
            return Vec::new();
        }
        let out = unsafe { std::slice::from_raw_parts(blob.pbData, blob.cbData as usize) }.to_vec();
        unsafe {
            let _ = LocalFree(Some(HLOCAL(blob.pbData as *mut core::ffi::c_void)));
        }
        out
    }

    pub fn protect(plain: &str) -> Option<String> {
        let input = to_blob(plain.as_bytes());
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptProtectData(&input, None, None, None, None, UI_FORBIDDEN, &mut out).ok()?;
        }
        let bytes = take_blob(out);
        if bytes.is_empty() {
            return None;
        }
        Some(base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    pub fn unprotect(b64: &str) -> Result<String, String> {
        let data = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|_| "API Key 密文格式无效".to_string())?;
        let input = to_blob(&data);
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptUnprotectData(&input, None, None, None, None, UI_FORBIDDEN, &mut out)
                .map_err(|e| format!("解密 API Key 失败：{}", e))?;
        }
        let bytes = take_blob(out);
        String::from_utf8(bytes).map_err(|_| "解密后的 API Key 不是有效文本".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_plaintext_passthrough() {
        assert_eq!(encrypt_key(""), "");
        assert_eq!(encrypt_key("   "), "   ");
        assert_eq!(decrypt_key("").unwrap(), "");
        assert_eq!(decrypt_key("sk-legacy").unwrap(), "sk-legacy");
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip() {
        let enc = encrypt_key("sk-test-123456");
        assert!(enc.starts_with("dpapi:"));
        assert_ne!(enc, "sk-test-123456");
        assert_eq!(decrypt_key(&enc).unwrap(), "sk-test-123456");
        // 已加密的值再次加密保持不变
        assert_eq!(encrypt_key(&enc), enc);
    }
}

//! Thin, one-shot wrappers around Windows Cryptography API: Next Generation.
//! Secret invitation is a randomly generated 256-bit key, never a password.
use crate::wide;
use std::{
    io,
    mem::{size_of, zeroed},
    ptr::null_mut,
};
pub type Secret = [u8; 32];

#[repr(C)]
struct Auth {
    size: u32,
    version: u32,
    nonce: *mut u8,
    nonce_len: u32,
    aad: *mut u8,
    aad_len: u32,
    tag: *mut u8,
    tag_len: u32,
    mac: *mut u8,
    mac_len: u32,
    aad_total: u32,
    total: u64,
    flags: u32,
}
#[link(name = "bcrypt")]
extern "system" {
    fn BCryptGenRandom(h: usize, out: *mut u8, n: u32, flags: u32) -> i32;
    fn BCryptOpenAlgorithmProvider(
        h: *mut usize,
        name: *const u16,
        provider: *const u16,
        flags: u32,
    ) -> i32;
    fn BCryptCloseAlgorithmProvider(h: usize, flags: u32) -> i32;
    fn BCryptSetProperty(h: usize, name: *const u16, value: *const u8, len: u32, flags: u32)
        -> i32;
    fn BCryptGenerateSymmetricKey(
        h: usize,
        key: *mut usize,
        obj: *mut u8,
        n: u32,
        secret: *const u8,
        len: u32,
        flags: u32,
    ) -> i32;
    fn BCryptDestroyKey(h: usize) -> i32;
    fn BCryptHash(
        h: usize,
        key: *const u8,
        klen: u32,
        data: *const u8,
        len: u32,
        out: *mut u8,
        n: u32,
    ) -> i32;
    fn BCryptEncrypt(
        key: usize,
        src: *const u8,
        len: u32,
        info: *mut Auth,
        iv: *mut u8,
        ivlen: u32,
        out: *mut u8,
        n: u32,
        done: *mut u32,
        flags: u32,
    ) -> i32;
    fn BCryptDecrypt(
        key: usize,
        src: *const u8,
        len: u32,
        info: *mut Auth,
        iv: *mut u8,
        ivlen: u32,
        out: *mut u8,
        n: u32,
        done: *mut u32,
        flags: u32,
    ) -> i32;
}
fn check(s: i32) -> io::Result<()> {
    if s < 0 {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Ошибка проверки данных",
        ))
    } else {
        Ok(())
    }
}
pub fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    check(unsafe { BCryptGenRandom(0, bytes.as_mut_ptr(), N as u32, 2) })?;
    Ok(bytes)
}
struct Alg(usize);
impl Alg {
    fn new(name: &str, flags: u32) -> io::Result<Self> {
        let mut h = 0;
        check(unsafe {
            BCryptOpenAlgorithmProvider(&mut h, wide(name).as_ptr(), std::ptr::null(), flags)
        })?;
        Ok(Self(h))
    }
}
impl Drop for Alg {
    fn drop(&mut self) {
        unsafe {
            BCryptCloseAlgorithmProvider(self.0, 0);
        }
    }
}
pub fn derive(psk: &Secret, info: &[u8]) -> io::Result<Secret> {
    let a = Alg::new("SHA256", 8)?;
    let mut result = [0u8; 32];
    check(unsafe {
        BCryptHash(
            a.0,
            psk.as_ptr(),
            32,
            info.as_ptr(),
            info.len() as u32,
            result.as_mut_ptr(),
            32,
        )
    })?;
    Ok(result)
}
pub struct Aes {
    key: usize,
    _alg: Alg,
    seq: u64,
}
impl Drop for Aes {
    fn drop(&mut self) {
        unsafe {
            BCryptDestroyKey(self.key);
        }
    }
}
impl Aes {
    pub fn new(secret: &Secret) -> io::Result<Self> {
        let a = Alg::new("AES", 0)?;
        let mode = wide("ChainingModeGCM");
        let mut key = 0;
        unsafe {
            check(BCryptSetProperty(
                a.0,
                wide("ChainingMode").as_ptr(),
                mode.as_ptr().cast(),
                (mode.len() * 2) as u32,
                0,
            ))?;
            check(BCryptGenerateSymmetricKey(
                a.0,
                &mut key,
                null_mut(),
                0,
                secret.as_ptr(),
                32,
                0,
            ))?;
        }
        Ok(Self {
            key,
            _alg: a,
            seq: 0,
        })
    }
    // A direction gets its own session key and an ordered TCP stream.
    // Any error terminates this stream. A counter is never rewound.
    pub fn transform(
        &mut self,
        seal: bool,
        input: &[u8],
        tag: &mut [u8; 16],
    ) -> io::Result<Vec<u8>> {
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&self.seq.to_be_bytes());
        self.seq = self.seq.checked_add(1).ok_or(io::ErrorKind::InvalidData)?;
        let mut info: Auth = unsafe { zeroed() };
        info.size = size_of::<Auth>() as u32;
        info.version = 1;
        info.nonce = nonce.as_mut_ptr();
        info.nonce_len = 12;
        info.tag = tag.as_mut_ptr();
        info.tag_len = 16;
        let mut out = vec![0; input.len()];
        let mut done = 0;
        let op = if seal { BCryptEncrypt } else { BCryptDecrypt };
        check(unsafe {
            op(
                self.key,
                input.as_ptr(),
                input.len() as u32,
                &mut info,
                null_mut(),
                0,
                out.as_mut_ptr(),
                out.len() as u32,
                &mut done,
                0,
            )
        })?;
        if done as usize != input.len() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(out)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cng_known_vector_and_round_trip() {
        let mut a = Aes::new(&[0; 32]).unwrap();
        let mut tag = [0; 16];
        let cipher = a.transform(true, &[0; 16], &mut tag).unwrap();
        assert_eq!(
            cipher,
            [
                0xce, 0xa7, 0x40, 0x3d, 0x4d, 0x60, 0x6b, 0x6e, 0x07, 0x4e, 0xc5, 0xd3, 0xba, 0xf3,
                0x9d, 0x18
            ]
        );
        let mut b = Aes::new(&[0; 32]).unwrap();
        assert_eq!(b.transform(false, &cipher, &mut tag).unwrap(), [0; 16]);
        assert!(b.transform(false, &cipher, &mut tag).is_err());
    }
    #[test]
    fn separate_keys() {
        let p = random().unwrap();
        assert_ne!(derive(&p, b"one").unwrap(), derive(&p, b"two").unwrap());
    }
}

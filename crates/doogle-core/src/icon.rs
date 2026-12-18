//! Doogle Pro mascot icon. The artwork is a Blenheim Cavalier King Charles
//! Spaniel on a transparent rounded square, stored as a multi-resolution
//! Windows `.ico` and as PNG sizes under `assets/icons/`.

pub const ICON_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

const ICO: &[u8] = include_bytes!("../../../assets/icons/doogle.ico");
const PNG_128: &[u8] = include_bytes!("../../../assets/icons/doogle-icon-128.png");

/// The icon embedded in `DooglePro.exe`, `DoogleProSetup.exe`, and shortcuts.
pub fn build_ico() -> Vec<u8> {
    ICO.to_vec()
}

pub fn mascot_png() -> &'static [u8] {
    PNG_128
}

/// Data URI for the Control Center, Welcome page, and New Tab favicon.
pub fn mascot_data_uri() -> &'static str {
    use std::sync::OnceLock;
    static URI: OnceLock<String> = OnceLock::new();
    URI.get_or_init(|| {
        let mut uri = String::from("data:image/png;base64,");
        uri.push_str(&base64_encode(PNG_128));
        uri
    })
    .as_str()
}

pub fn ico_sizes(bytes: &[u8]) -> Result<Vec<u32>, String> {
    if bytes.len() < 6 {
        return Err("ico is too small".into());
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    if bytes.len() < 6 + count * 16 {
        return Err("ico directory is truncated".into());
    }
    let mut sizes = Vec::new();
    for index in 0..count {
        let entry = 6 + index * 16;
        let width = bytes[entry];
        let height = bytes[entry + 1];
        if width != height {
            return Err("ico image is not square".into());
        }
        sizes.push(if width == 0 { 256 } else { width as u32 });
    }
    Ok(sizes)
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut index = 0;
    while index + 3 <= bytes.len() {
        let n = ((bytes[index] as u32) << 16)
            | ((bytes[index + 1] as u32) << 8)
            | bytes[index + 2] as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
        index += 3;
    }
    if index < bytes.len() {
        let remain = bytes.len() - index;
        let b0 = bytes[index] as u32;
        let b1 = if remain == 2 { bytes[index + 1] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if remain == 2 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
            out.push('=');
        } else {
            out.push('=');
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ico_is_the_cavalier_png_icon() {
        let bytes = build_ico();
        assert_eq!(ico_sizes(&bytes).unwrap(), ICON_SIZES);
        assert_eq!(&bytes[0..4], &[0, 0, 1, 0]);
        assert!(bytes.windows(8).any(|window| window == *b"\x89PNG\r\n\x1a\n"));
        assert!(bytes.len() > 100_000);
        assert!(mascot_png().starts_with(b"\x89PNG\r\n\x1a\n"));
        let uri = mascot_data_uri();
        assert!(uri.starts_with("data:image/png;base64,iVBORw0KGgo"));
        assert!(uri.len() > 1_000);
    }
}

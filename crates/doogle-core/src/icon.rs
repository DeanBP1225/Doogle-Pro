//! Original Doogle Pro icon. A navy rounded shield, a geometric cyan "D",
//! and a small compass mark. It is drawn into a Windows `.ico` so it can be
//! embedded in the executables and shortcuts.

pub const ICON_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

pub fn build_ico() -> Vec<u8> {
    let images: Vec<(u32, Vec<u8>)> = ICON_SIZES
        .iter()
        .copied()
        .map(|size| (size, bmp_image(size)))
        .collect();
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + images.len() * 16;
    for (size, image) in &images {
        let dim = if *size >= 256 { 0 } else { *size as u8 };
        bytes.push(dim);
        bytes.push(dim);
        bytes.push(0);
        bytes.push(0);
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&32u16.to_le_bytes());
        bytes.extend_from_slice(&(image.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += image.len();
    }
    for (_, image) in &images {
        bytes.extend_from_slice(image);
    }
    bytes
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

fn bmp_image(size: u32) -> Vec<u8> {
    let pixels = render(size);
    let row_stride = (size as usize) * 4;
    let xor_len = row_stride * size as usize;
    let mask_stride = ((size as usize + 31) / 32) * 4;
    let mask_len = mask_stride * size as usize;
    let mut bytes = Vec::with_capacity(40 + xor_len + mask_len);
    bytes.extend_from_slice(&40u32.to_le_bytes());
    bytes.extend_from_slice(&(size as i32).to_le_bytes());
    bytes.extend_from_slice(&((size as i32) * 2).to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&32u16.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&(xor_len as u32).to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    for y in (0..size).rev() {
        let start = y as usize * row_stride;
        bytes.extend_from_slice(&pixels[start..start + row_stride]);
    }
    bytes.extend(std::iter::repeat(0).take(mask_len));
    bytes
}

fn render(size: u32) -> Vec<u8> {
    let mut pixels = vec![0u8; (size as usize) * (size as usize) * 4];
    let f = size as f32;
    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let color = pixel(px / f, py / f, f);
            let index = ((y as usize) * (size as usize) + x as usize) * 4;
            pixels[index] = color[0];
            pixels[index + 1] = color[1];
            pixels[index + 2] = color[2];
            pixels[index + 3] = color[3];
        }
    }
    pixels
}

fn pixel(nx: f32, ny: f32, size: f32) -> [u8; 4] {
    let radius = 0.22;
    let inside = rounded_rect(nx, ny, 0.06, 0.94, radius);
    if !inside {
        return [0, 0, 0, 0];
    }
    let mut color = [32, 18, 11, 255];
    let edge = rounded_rect(nx, ny, 0.09, 0.91, radius - 0.02);
    if !edge {
        color = [238, 211, 34, 255];
    }
    let bar = nx > 0.28 && nx < 0.40 && ny > 0.24 && ny < 0.76;
    let cx = 0.40;
    let cy = 0.50;
    let dx = nx - cx;
    let dy = ny - cy;
    let dist = (dx * dx + dy * dy).sqrt();
    let arc = nx >= cx - 0.02 && dist > 0.16 && dist < 0.27 && ny > 0.24 && ny < 0.76;
    if bar || arc {
        color = [238, 249, 240, 255];
    }
    let dot = ((nx - 0.55).powi(2) + (ny - 0.50).powi(2)).sqrt() < (3.2 / size).max(0.035);
    if dot {
        color = [154, 190, 61, 255];
    }
    let compass = (nx - 0.74).abs() + (ny - 0.72).abs() < 0.055;
    if compass {
        color = [238, 211, 34, 255];
    }
    color
}

fn rounded_rect(nx: f32, ny: f32, min: f32, max: f32, radius: f32) -> bool {
    if !(min..=max).contains(&nx) || !(min..=max).contains(&ny) {
        return false;
    }
    let mut cx = nx;
    let mut cy = ny;
    if nx < min + radius {
        cx = min + radius;
    } else if nx > max - radius {
        cx = max - radius;
    }
    if ny < min + radius {
        cy = min + radius;
    } else if ny > max - radius {
        cy = max - radius;
    }
    let dx = nx - cx;
    let dy = ny - cy;
    dx * dx + dy * dy <= radius * radius
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ico_contains_every_requested_size() {
        let bytes = build_ico();
        assert_eq!(ico_sizes(&bytes).unwrap(), ICON_SIZES);
        assert!(bytes.len() > 10_000);
        assert_eq!(&bytes[0..4], &[0, 0, 1, 0]);
    }
}

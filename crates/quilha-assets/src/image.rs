//! Loads the images of sprites.

use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;

use image::codecs::png::PngDecoder;
use image::{DynamicImage, Limits, RgbaImage};

use crate::AssetError;
use crate::error::short;
use crate::source::{self, MAX_BYTES};

/// The most pixels an image may have on a side.
const MAX_SIDE: u32 = 8192;

/// Loads a PNG of up to 8192 pixels a side, as 8 bits per channel of RGBA.
pub fn load_image(path: &Path) -> Result<RgbaImage, AssetError> {
    let file = path.display().to_string();
    let bytes = source::read_file(path, MAX_BYTES).map_err(|cause| AssetError::ImageRead {
        file: file.clone(),
        cause,
    })?;
    decode(&bytes).map_err(|reason| AssetError::BadImage {
        file,
        reason: short(&reason),
    })
}

/// The width and height that a PNG file declares. `None` if it does not start as one.
pub fn image_size(path: &Path) -> Option<(u32, u32)> {
    let mut head = [0; 24];
    File::open(path).ok()?.read_exact(&mut head).ok()?;
    header_size(&head).filter(|&(width, height)| width > 0 && height > 0)
}

/// The size is judged from the header alone, before anything of its size is
/// reserved.
fn decode(bytes: &[u8]) -> Result<RgbaImage, String> {
    if let Some((width, height)) = header_size(bytes)
        && (width > MAX_SIDE || height > MAX_SIDE)
    {
        return Err(format!(
            "it is {width}x{height} pixels, more than {MAX_SIDE} on a side"
        ));
    }
    let unreadable = |error| format!("not a readable PNG: {error}");
    // What the decoder may reserve for itself: rows and chunks.
    let mut limits = Limits::default();
    limits.max_alloc = Some(64 << 20);
    let decoder = PngDecoder::with_limits(Cursor::new(bytes), limits).map_err(unreadable)?;
    let image = DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    Ok(image.into_rgba8())
}

/// The width and height that a PNG declares. It is the first thing in the file,
/// and the decoder refuses one that does not start like this.
fn header_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let header = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR")?;
    let (width, rest) = header.split_first_chunk()?;
    let (height, _) = rest.split_first_chunk()?;
    Some((u32::from_be_bytes(*width), u32::from_be_bytes(*height)))
}

#[cfg(test)]
mod tests {
    use image::{ImageBuffer, ImageFormat, Luma, Rgb, Rgba};

    use super::*;

    fn png(image: impl Into<DynamicImage>) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image.into().write_to(&mut bytes, ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    /// A header of `width` by `height` in RGBA of 16 bits, without pixels.
    fn header(width: u32, height: u32) -> Vec<u8> {
        let mut chunk = b"IHDR".to_vec();
        chunk.extend(width.to_be_bytes());
        chunk.extend(height.to_be_bytes());
        chunk.extend([16, 6, 0, 0, 0]);
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0d".to_vec();
        bytes.extend(&chunk);
        bytes.extend(crc(&chunk).to_be_bytes());
        bytes.extend(b"\0\0\0\0IDAT\x35\xaf\x06\x1e\0\0\0\0IEND\xae\x42\x60\x82");
        bytes
    }

    fn crc(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0_u32, |crc, &byte| {
            (0..8).fold(crc ^ u32::from(byte), |crc, _| {
                (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
            })
        })
    }

    #[test]
    fn every_kind_of_png_comes_as_rgba_of_8_bits() {
        let rgb = ImageBuffer::from_pixel(2, 3, Rgb([10_u8, 20, 30]));
        let decoded = decode(&png(rgb)).unwrap();
        assert_eq!(decoded.dimensions(), (2, 3));
        assert_eq!(decoded.get_pixel(1, 2), &Rgba([10, 20, 30, 255]));
        let grey = ImageBuffer::from_pixel(1, 1, Luma([0x8080_u16]));
        let decoded = decode(&png(DynamicImage::ImageLuma16(grey))).unwrap();
        assert_eq!(decoded.get_pixel(0, 0), &Rgba([128, 128, 128, 255]));
    }

    #[test]
    fn what_is_too_large_is_refused_by_its_header() {
        for (width, height) in [(8193, 1), (1, 100_000), (1 << 30, 1 << 30)] {
            let error = decode(&header(width, height)).unwrap_err();
            assert!(error.contains("8192"), "{error}");
        }
        // Within the size, it is the missing pixels that are wrong.
        let error = decode(&header(2, 2)).unwrap_err();
        assert!(error.contains("not a readable PNG"), "{error}");
    }

    #[test]
    fn bad_files_are_errors_that_say_how_to_fix_them() {
        let folder = std::env::temp_dir().join(format!("quilha-image-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let good = png(ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 4])));
        let cut = &good[..good.len() / 2];
        for (name, content) in [("text.png", b"hello".as_slice()), ("cut.png", cut)] {
            let path = folder.join(name);
            std::fs::write(&path, content).unwrap();
            let error = load_image(&path).unwrap_err().to_string();
            assert!(error.contains(name) && error.contains("Save it"), "{error}");
        }
        let error = load_image(&folder.join("no.png")).unwrap_err().to_string();
        assert!(
            error.contains("no.png") && error.contains("Check"),
            "{error}"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Pictures. Every upload is decoded and saved again as a new JPEG, so nothing hidden in
//! the original (where it was taken, which phone, stowaway code) reaches the site.

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage, Rgba};
use std::io::{BufReader, Cursor, Seek};
use std::path::Path;

pub const MAX_PICTURE: u64 = 40 << 20;

pub struct Picture {
    pub full: Vec<u8>,
    pub thumb: Vec<u8>,
}

fn jpeg(i: &RgbImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Cursor::new(Vec::new());
    JpegEncoder::new_with_quality(&mut out, quality).encode_image(i).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// `side` is the longest side of the saved picture. Works for JPEG, PNG, WebP and GIF
/// (its first frame); what it is comes from the file's content, never from its name.
pub fn remake(path: &Path, side: u32, square: bool) -> Result<Picture, String> {
    const SORRY: &str = "That file isn't a picture this site can read. JPEG, PNG, WebP and GIF work.";
    let mut file = BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
    let format = ImageReader::new(&mut file).with_guessed_format().map_err(|_| SORRY)?.format();
    if !matches!(format, Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP | ImageFormat::Gif)) {
        return Err(SORRY.into());
    }
    file.rewind().map_err(|e| e.to_string())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(20_000);
    limits.max_image_height = Some(20_000);
    limits.max_alloc = Some(700 << 20);
    let mut reader = ImageReader::with_format(file, format.expect("checked"));
    reader.limits(limits);
    let mut dec = reader.into_decoder().map_err(|_| "That picture is damaged or far too large.")?;
    let (w, h) = dec.dimensions();
    if w as u64 * h as u64 > 210_000_000 {
        return Err("That picture is too large. The limit is about 200 megapixels.".into());
    }
    let turn = dec.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(dec).map_err(|_| "That picture is damaged, or not finished uploading.")?;
    if w.max(h) > side {
        img = img.resize(side, side, image::imageops::FilterType::Triangle);
    }
    img.apply_orientation(turn);
    if square {
        let s = img.width().min(img.height());
        img = img.crop_imm((img.width() - s) / 2, (img.height() - s) / 2, s, s);
    }
    let rgb = if img.color().has_alpha() {
        // See-through parts get the suite's dark background.
        let mut base = image::RgbaImage::from_pixel(img.width(), img.height(), Rgba([0x11, 0x13, 0x18, 255]));
        image::imageops::overlay(&mut base, &img.to_rgba8(), 0, 0);
        DynamicImage::ImageRgba8(base).to_rgb8()
    } else {
        img.to_rgb8()
    };
    let thumb = DynamicImage::ImageRgb8(rgb.clone()).thumbnail(480, 480).to_rgb8();
    Ok(Picture { full: jpeg(&rgb, 88)?, thumb: jpeg(&thumb, 80)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, b: &[u8]) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("phosphor-host-{}-{name}", std::process::id()));
        std::fs::write(&p, b).unwrap();
        p
    }

    #[test]
    fn hidden_details_are_gone_and_the_picture_is_upright() {
        let mut img = RgbImage::from_pixel(60, 20, image::Rgb([200, 10, 10]));
        img.put_pixel(0, 0, image::Rgb([0, 0, 0]));
        let j = jpeg(&img, 95).unwrap();
        // An Exif block that says "turn me" (orientation 6) and carries a secret.
        let mut tiff = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
        tiff.extend(b"GPS-SECRET-36.12N");
        let mut out = j[..2].to_vec();
        out.extend([0xFF, 0xE1]);
        out.extend(((tiff.len() + 2) as u16).to_be_bytes());
        out.extend(&tiff);
        out.extend(&j[2..]);
        let p = file("exif.jpg", &out);
        let r = remake(&p, 2560, false).unwrap();
        std::fs::remove_file(p).unwrap();
        assert!(!r.full.windows(10).any(|w| w == b"GPS-SECRET"));
        let back = image::load_from_memory(&r.full).unwrap();
        assert_eq!((back.width(), back.height()), (20, 60));
    }

    #[test]
    fn not_pictures() {
        for (n, b) in [("a", &b"<svg onload=alert(1)>"[..]), ("b", b"<html>"), ("c", b""), ("d", b"\xFF\xD8\xFF\xE0broken")] {
            let p = file(n, b);
            assert!(remake(&p, 100, false).is_err());
            std::fs::remove_file(p).unwrap();
        }
    }
}

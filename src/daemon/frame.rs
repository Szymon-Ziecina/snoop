//! A captured picture of one monitor, or a part of it.
use crate::geometry::PixelRect;
use crate::gpu_buffer::GpuBuffer;
use gbm::Format;
use gtk4::gdk_pixbuf::{Colorspace, InterpType, Pixbuf};
use gtk4::prelude::*;
use gtk4::{gdk, glib};
use jpeg_encoder::{ColorType, Encoder};
use std::sync::Arc;

const BYTES_PER_PIXEL: usize = 4;

/// Order of the colours in memory. The fourth byte is unused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    Bgrx,
    Rgbx,
}

/// A picture in main memory.
#[derive(Clone, Debug)]
pub struct Image {
    pub pixels: glib::Bytes,
    pub width: usize,
    pub height: usize,
    /// Bytes per row, which may include padding.
    pub stride: usize,
    pub format: PixelFormat,
}

#[derive(Clone, Debug)]
pub enum Frame {
    Memory(Image),
    Gpu { buffer: Arc<GpuBuffer>, width: usize, height: usize },
}

impl Frame {
    pub fn size(&self) -> (usize, usize) {
        match self {
            Self::Memory(image) => (image.width, image.height),
            Self::Gpu { width, height, .. } => (*width, *height),
        }
    }

    pub fn to_texture(&self) -> Result<gdk::Texture, glib::Error> {
        match self {
            Self::Memory(image) => Ok(image.to_texture()),
            Self::Gpu { buffer, .. } => buffer.to_texture(),
        }
    }

    /// Copies a part, which must lie inside the frame.
    pub fn crop(&self, area: PixelRect) -> Result<Image, String> {
        match self {
            Self::Memory(image) => Ok(image.crop(area)),
            Self::Gpu { buffer, .. } => {
                let pixels = buffer.read(area).map_err(|e| format!("The picture can't be read: {e}"))?;
                let (pixels, format) = to_supported_format(pixels, buffer.format())
                    .ok_or("The graphics card uses an unknown picture format.")?;
                let stride = area.width * BYTES_PER_PIXEL;
                Ok(Image { pixels, width: area.width, height: area.height, stride, format })
            }
        }
    }

    /// Copies the whole frame to main memory if it isn't there yet.
    pub fn into_image(self) -> Result<Image, String> {
        match self {
            Self::Memory(image) => Ok(image),
            Self::Gpu { width, height, .. } => self.crop(PixelRect { x: 0, y: 0, width, height }),
        }
    }
}

/// Brings pixels into one of the supported formats, without copying them if possible.
pub fn to_supported_format<T>(pixels: T, format: Format) -> Option<(glib::Bytes, PixelFormat)>
where
    T: AsRef<[u8]> + Send + 'static,
{
    match format {
        Format::Xrgb8888 | Format::Argb8888 => Some((glib::Bytes::from_owned(pixels), PixelFormat::Bgrx)),
        Format::Xbgr8888 | Format::Abgr8888 => Some((glib::Bytes::from_owned(pixels), PixelFormat::Rgbx)),
        Format::Xrgb2101010 | Format::Argb2101010 => Some((reduce_depth(pixels.as_ref()), PixelFormat::Bgrx)),
        Format::Xbgr2101010 | Format::Abgr2101010 => Some((reduce_depth(pixels.as_ref()), PixelFormat::Rgbx)),
        _ => None,
    }
}

/// Converts from 10 to 8 bits per colour, keeping the order of the colours.
fn reduce_depth(pixels: &[u8]) -> glib::Bytes {
    let reduce = |pixel: &[u8; 4]| {
        let value = u32::from_le_bytes(*pixel);
        [(value >> 2) as u8, (value >> 12) as u8, (value >> 22) as u8, u8::MAX]
    };
    glib::Bytes::from_owned(pixels.as_chunks::<4>().0.iter().flat_map(reduce).collect::<Vec<u8>>())
}

/// The longest side of an uploaded picture, in pixels. More doesn't improve the results.
const UPLOAD_SIZE: f64 = 1600.0;
const JPEG_QUALITY: u8 = 90;

impl Image {
    /// Encodes the picture for an upload and makes it smaller if necessary.
    pub fn to_jpeg(&self) -> Result<Vec<u8>, String> {
        let factor = UPLOAD_SIZE / self.width.max(self.height) as f64;
        let (rgb, width, height) = if factor < 1.0 {
            self.scaled_rgb(factor).ok_or("There isn't enough memory for the picture.")?
        } else {
            (self.to_rgb(), self.width, self.height)
        };
        let mut jpeg = Vec::new();
        Encoder::new(&mut jpeg, JPEG_QUALITY)
            .encode(&rgb, width as u16, height as u16, ColorType::Rgb)
            .map_err(|error| format!("The picture can't be encoded: {error}"))?;
        Ok(jpeg)
    }

    fn scaled_rgb(&self, factor: f64) -> Option<(Vec<u8>, usize, usize)> {
        let resized = |length: usize| ((length as f64 * factor).round() as usize).max(1);
        let (width, height) = (resized(self.width), resized(self.height));
        let pixels = glib::Bytes::from_owned(self.to_rgb());
        let (from_width, from_height) = (self.width as i32, self.height as i32);
        let picture = Pixbuf::from_bytes(&pixels, Colorspace::Rgb, false, 8, from_width, from_height, from_width * 3)
            .scale_simple(width as i32, height as i32, InterpType::Bilinear)?;
        // The rows of the scaled picture may be padded.
        let bytes = picture.read_pixel_bytes();
        let rows = bytes.chunks(picture.rowstride() as usize).take(height);
        Some((rows.flat_map(|row| &row[..width * 3]).copied().collect(), width, height))
    }

    fn to_rgb(&self) -> Vec<u8> {
        let mut rgb = vec![0; self.width * self.height * 3];
        let rows = self.pixels.chunks(self.stride).zip(rgb.chunks_exact_mut(self.width * 3));
        for (from, to) in rows {
            let from = from.as_chunks::<BYTES_PER_PIXEL>().0;
            for (&[a, b, c, _], pixel) in from.iter().zip(to.as_chunks_mut::<3>().0) {
                *pixel = match self.format {
                    PixelFormat::Bgrx => [c, b, a],
                    PixelFormat::Rgbx => [a, b, c],
                };
            }
        }
        rgb
    }

    /// Wraps the pixels without copying them.
    pub fn to_texture(&self) -> gdk::Texture {
        let format = match self.format {
            PixelFormat::Bgrx => gdk::MemoryFormat::B8g8r8x8,
            PixelFormat::Rgbx => gdk::MemoryFormat::R8g8b8x8,
        };
        gdk::MemoryTexture::new(self.width as i32, self.height as i32, format, &self.pixels, self.stride).upcast()
    }

    fn crop(&self, area: PixelRect) -> Self {
        let row_length = area.width * BYTES_PER_PIXEL;
        let mut pixels = Vec::with_capacity(row_length * area.height);
        for row in area.y..area.y + area.height {
            let start = row * self.stride + area.x * BYTES_PER_PIXEL;
            pixels.extend_from_slice(&self.pixels[start..start + row_length]);
        }
        let pixels = glib::Bytes::from_owned(pixels);
        Self { pixels, width: area.width, height: area.height, stride: row_length, format: self.format }
    }

    /// Rearranges the pixels: `source` returns where the pixel at a position of the new image comes from.
    pub fn rearranged(&self, width: usize, height: usize, source: impl Fn(usize, usize) -> (usize, usize)) -> Self {
        let mut pixels = Vec::with_capacity(width * height * BYTES_PER_PIXEL);
        for y in 0..height {
            for x in 0..width {
                let (from_x, from_y) = source(x, y);
                let start = from_y * self.stride + from_x * BYTES_PER_PIXEL;
                pixels.extend_from_slice(&self.pixels[start..start + BYTES_PER_PIXEL]);
            }
        }
        let pixels = glib::Bytes::from_owned(pixels);
        Self { pixels, width, height, stride: width * BYTES_PER_PIXEL, format: self.format }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_skips_the_row_padding() {
        // 3 x 2 pixels with one pixel of padding. Every pixel is filled with its own number.
        let pixels: Vec<u8> = (0..8).flat_map(|n| [n; 4]).collect();
        let pixels = glib::Bytes::from_owned(pixels);
        let image = Image { pixels, width: 3, height: 2, stride: 16, format: PixelFormat::Bgrx };
        let part = image.crop(PixelRect { x: 1, y: 0, width: 2, height: 2 });
        assert_eq!(part.pixels.iter().step_by(4).copied().collect::<Vec<_>>(), [1, 2, 5, 6]);
        assert_eq!((part.width, part.height, part.stride), (2, 2, 8));
    }

    #[test]
    fn uploads_are_small_jpeg_files_with_the_right_colours() {
        let (width, height) = (3200, 200);
        let pixels = glib::Bytes::from_owned([0, 0, 255, 0].repeat(width * height)); // red
        let image = Image { pixels, width, height, stride: width * 4, format: PixelFormat::Bgrx };
        let jpeg = glib::Bytes::from_owned(image.to_jpeg().unwrap());
        let loaded = gdk::Texture::from_bytes(&jpeg).unwrap();
        assert_eq!((loaded.width(), loaded.height()), (1600, 100));
        assert_eq!(&jpeg[..3], [0xff, 0xd8, 0xff]);
        let mut downloaded = vec![0; 1600 * 100 * 4];
        loaded.download(&mut downloaded, 1600 * 4);
        let [blue, green, red, _] = downloaded.as_chunks::<4>().0[0];
        assert!(red > 250 && green < 5 && blue < 5);
    }

    #[test]
    fn ten_bit_colours_are_reduced() {
        let pixel: u32 = (0x3ff << 20) | (0x200 << 10) | 0x004;
        assert_eq!(reduce_depth(&pixel.to_le_bytes())[..], [1, 128, 255, 255]);
    }
}

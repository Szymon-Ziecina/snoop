//! A captured picture of one monitor, or a part of it.
use crate::geometry::PixelRect;
use crate::gpu_buffer::GpuBuffer;
use gbm::Format;
use gtk4::prelude::*;
use gtk4::{gdk, glib};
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

impl Image {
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
    fn ten_bit_colours_are_reduced() {
        let pixel: u32 = (0x3ff << 20) | (0x200 << 10) | 0x004;
        assert_eq!(reduce_depth(&pixel.to_le_bytes())[..], [1, 128, 255, 255]);
    }
}

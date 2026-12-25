//! Graphics memory (DMA-BUF) that the compositor captures into, which avoids copying whole screens to main memory.
use crate::geometry::PixelRect;
use gbm::{BufferObject, BufferObjectFlags, Device, Format};
use gtk4::prelude::*;
use gtk4::{gdk, glib};
use std::fs::File;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::sync::{Arc, Mutex};

/// Combinations of format and memory layout ("modifier") that GTK can display.
pub type DisplayFormats = Arc<Vec<(u32, u64)>>;

pub fn display_formats(display: &gdk::Display) -> DisplayFormats {
    let formats = display.dmabuf_formats();
    Arc::new((0..formats.n_formats()).map(|index| formats.format(index)).collect())
}

/// Keeps the last device open, because opening it takes several milliseconds.
static DEVICE: Mutex<Option<(u64, Arc<Device<File>>)>> = Mutex::new(None);

/// Opens the graphics device with the number that the compositor announced.
pub fn open_device(number: u64) -> Option<Arc<Device<File>>> {
    let mut known = DEVICE.lock().ok()?;
    if let Some((_, device)) = known.as_ref().filter(|(open, _)| *open == number) {
        return Some(device.clone());
    }
    let mut nodes = std::fs::read_dir("/dev/dri").ok()?.flatten();
    let node = nodes.find(|node| std::fs::metadata(node.path()).is_ok_and(|data| data.rdev() == number))?;
    let device = Device::new(File::options().read(true).write(true).open(node.path()).ok()?).ok()?;
    let device = Arc::new(device);
    *known = Some((number, device.clone()));
    Some(device)
}

/// The same format without transparency. A screen is always opaque.
fn opaque(format: Format) -> Format {
    match format {
        Format::Argb8888 => Format::Xrgb8888,
        Format::Abgr8888 => Format::Xbgr8888,
        Format::Argb2101010 => Format::Xrgb2101010,
        Format::Abgr2101010 => Format::Xbgr2101010,
        other => other,
    }
}

pub struct Plane {
    pub file: OwnedFd,
    pub offset: u32,
    pub stride: u32,
}

pub struct GpuBuffer {
    buffer: BufferObject<()>,
    pub planes: Vec<Plane>,
    pub modifier: u64,
}

impl std::fmt::Debug for GpuBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("GpuBuffer").finish_non_exhaustive()
    }
}

impl GpuBuffer {
    /// Returns `None` if the memory isn't available or GTK couldn't display it.
    pub fn new(
        device: &Device<File>,
        fourcc: u32,
        width: u32,
        height: u32,
        displayable: &DisplayFormats,
    ) -> Option<Self> {
        let format = Format::try_from(fourcc).ok()?;
        let buffer = device.create_buffer_object(width, height, format, BufferObjectFlags::RENDERING).ok()?;
        let modifier = u64::from(buffer.modifier());
        if !displayable.contains(&(opaque(format) as u32, modifier)) {
            return None;
        }
        let plane = |index| {
            let file = buffer.fd_for_plane(index).ok()?;
            Some(Plane { file, offset: buffer.offset(index), stride: buffer.stride_for_plane(index) })
        };
        let planes = (0..buffer.plane_count() as i32).map(plane).collect::<Option<Vec<_>>>()?;
        Some(Self { buffer, planes, modifier })
    }

    pub fn format(&self) -> Format {
        opaque(self.buffer.format())
    }

    pub fn to_texture(self: &Arc<Self>) -> Result<gdk::Texture, glib::Error> {
        let mut builder = gdk::DmabufTextureBuilder::new()
            .set_width(self.buffer.width())
            .set_height(self.buffer.height())
            .set_fourcc(self.format() as u32)
            .set_modifier(self.modifier)
            .set_n_planes(self.planes.len() as u32);
        for (index, plane) in (0..).zip(&self.planes) {
            builder = builder.set_offset(index, plane.offset).set_stride(index, plane.stride);
            // SAFETY: the descriptor stays open as long as the texture, see below.
            builder = unsafe { builder.set_fd(index, plane.file.as_raw_fd()) };
        }
        // SAFETY: the buffer is attached to the texture, so it is released after it. The key is used only here.
        unsafe {
            let texture = builder.build()?;
            texture.set_data("snoop-gpu-buffer", self.clone());
            Ok(texture)
        }
    }

    /// Copies a part to main memory, without padding between the rows.
    pub fn read(&self, area: PixelRect) -> std::io::Result<Vec<u8>> {
        let PixelRect { x, y, width, height } = area;
        self.buffer.map(x as u32, y as u32, width as u32, height as u32, |mapped| {
            let mut pixels = Vec::with_capacity(width * height * 4);
            for row in mapped.buffer().chunks(mapped.stride() as usize).take(height) {
                pixels.extend_from_slice(&row[..width * 4]);
            }
            pixels
        })
    }
}

//! Takes a picture of every monitor through the `wlr-screencopy` protocol.
//!
//! Uses its own connection to the compositor, so that it can run beside the user interface. The pictures stay in
//! graphics memory if possible, and otherwise go through shared memory, which is slower.
use crate::frame::{Frame, Image, to_supported_format};
use crate::gpu_buffer::{DisplayFormats, GpuBuffer, open_device};
use crate::hyprland;
use gbm::{Device, Format};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{MemfdFlags, ftruncate, memfd_create};
use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};
use std::fs::File;
use std::os::fd::AsFd;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_output::{self, Transform, WlOutput};
use wayland_client::protocol::{wl_buffer::WlBuffer, wl_registry, wl_shm, wl_shm::WlShm, wl_shm_pool::WlShmPool};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1::{Flags as BufferFlags, ZwpLinuxBufferParamsV1},
    zwp_linux_dmabuf_feedback_v1::{self, ZwpLinuxDmabufFeedbackV1},
    zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, Flags, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

/// How long to wait for the pictures. They normally take a few milliseconds.
const TIMEOUT: Duration = Duration::from_secs(1);

/// Shared memory that the compositor writes to. Unmapped when dropped.
struct SharedMemory {
    address: *mut std::ffi::c_void,
    length: usize,
}

// SAFETY: the mapping belongs to this value alone and isn't tied to a thread.
unsafe impl Send for SharedMemory {}

impl SharedMemory {
    fn map(file: impl AsFd, length: usize) -> rustix::io::Result<Self> {
        // SAFETY: a new mapping at an address chosen by the kernel can't affect existing memory.
        let address =
            unsafe { mmap(std::ptr::null_mut(), length, ProtFlags::READ, MapFlags::SHARED, file.as_fd(), 0)? };
        Ok(Self { address, length })
    }
}

impl AsRef<[u8]> for SharedMemory {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: the mapping is `length` bytes long and lives as long as `self`. The compositor has finished writing
        // before the memory is read.
        unsafe { std::slice::from_raw_parts(self.address.cast(), self.length) }
    }
}

impl Drop for SharedMemory {
    fn drop(&mut self) {
        // SAFETY: nothing can refer to the memory after the owner is gone.
        let _ = unsafe { munmap(self.address, self.length) };
    }
}

/// The capture of one monitor.
struct Shot {
    output: WlOutput,
    name: String,
    transform: Transform,
    shared_layout: Option<SharedLayout>,
    gpu_layout: Option<GpuLayout>,
    storage: Option<Storage>,
    upside_down: bool,
    state: ShotState,
}

#[derive(Clone, Copy)]
struct SharedLayout {
    format: wl_shm::Format,
    width: u32,
    height: u32,
    stride: u32,
}

#[derive(Clone, Copy)]
struct GpuLayout {
    fourcc: u32,
    width: u32,
    height: u32,
}

enum Storage {
    Shared(SharedMemory),
    Gpu(GpuBuffer),
}

/// What is needed to capture into graphics memory.
struct Gpu {
    dmabuf: ZwpLinuxDmabufV1,
    displayable: DisplayFormats,
    device_number: Option<u64>,
    device: Option<Arc<Device<File>>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShotState {
    Pending,
    Ready,
    Failed,
}

struct Capture {
    shm: WlShm,
    gpu: Option<Gpu>,
    shots: Vec<Shot>,
}

type NamedFrames = Vec<(String, Frame)>;

/// Returns the frames with the names of their monitors, such as `DP-1`. A monitor that can't be captured is left out.
pub fn capture_monitors(displayable: DisplayFormats) -> Result<NamedFrames, String> {
    let mut frames = Vec::new();
    let mut is_complete = false;
    if !displayable.is_empty()
        && let Ok(result) = capture(Some(displayable))
    {
        (frames, is_complete) = result;
    }
    if !is_complete {
        (frames, _) = capture(None)?;
    }
    if frames.is_empty() { Err("The screen couldn't be captured.".into()) } else { Ok(frames) }
}

/// Uses graphics memory if `displayable` is given. Also returns whether every monitor that answered was captured.
fn capture(displayable: Option<DisplayFormats>) -> Result<(NamedFrames, bool), String> {
    let connection = Connection::connect_to_env().map_err(|e| format!("No connection to the compositor: {e}"))?;
    let (globals, mut queue) = registry_queue_init::<Capture>(&connection).map_err(|e| e.to_string())?;
    let handle = queue.handle();
    let shm = globals.bind(&handle, 1..=1, ()).map_err(|e| e.to_string())?;
    let manager: ZwlrScreencopyManagerV1 = globals
        .bind(&handle, 3..=3, ())
        .map_err(|_| "This desktop doesn't support screen capture (wlr-screencopy).")?;
    let mut capture = Capture { shm, gpu: None, shots: Vec::new() };
    if let Some(displayable) = displayable {
        let dmabuf: ZwpLinuxDmabufV1 = globals.bind(&handle, 4..=4, ()).map_err(|e| e.to_string())?;
        dmabuf.get_default_feedback(&handle, ());
        capture.gpu = Some(Gpu { dmabuf, displayable, device_number: None, device: None });
        queue.roundtrip(&mut capture).map_err(|e| e.to_string())?;
        let gpu = capture.gpu.as_mut().expect("set above");
        gpu.device = Some(gpu.device_number.and_then(open_device).ok_or("The graphics device isn't accessible.")?);
    }
    let outputs = globals.contents().clone_list();
    let outputs = outputs.iter().filter(|global| global.interface == "wl_output").enumerate();
    capture.shots.extend(outputs.map(|(index, global)| Shot {
        output: globals.registry().bind(global.name, global.version.min(4), &handle, index),
        name: String::new(),
        transform: Transform::Normal,
        shared_layout: None,
        gpu_layout: None,
        storage: None,
        upside_down: false,
        state: ShotState::Pending,
    }));
    for (index, shot) in capture.shots.iter().enumerate() {
        manager.capture_output(0, &shot.output, &handle, index);
    }
    let deadline = Instant::now() + TIMEOUT;
    while capture.shots.iter().any(|shot| shot.state == ShotState::Pending) {
        if !dispatch_until(&mut queue, &mut capture, deadline)? {
            break; // a monitor that is switched off never answers
        }
    }
    let expected = capture.shots.iter().filter(|shot| shot.state != ShotState::Pending).count();
    let frames: Vec<_> = capture.shots.into_iter().filter_map(Shot::finish).collect();
    let is_complete = frames.len() == expected;
    Ok((frames, is_complete))
}

/// Handles the next events. Returns `false` if none arrive before the deadline.
fn dispatch_until(queue: &mut EventQueue<Capture>, capture: &mut Capture, deadline: Instant) -> Result<bool, String> {
    if queue.dispatch_pending(capture).map_err(|e| e.to_string())? > 0 {
        return Ok(true);
    }
    queue.flush().map_err(|e| e.to_string())?;
    let Some(events) = queue.prepare_read() else { return Ok(true) };
    let remaining =
        Timespec::try_from(deadline.saturating_duration_since(Instant::now())).map_err(|e| e.to_string())?;
    let mut sockets = [PollFd::from_borrowed_fd(events.connection_fd(), PollFlags::IN)];
    match poll(&mut sockets, Some(&remaining)) {
        Ok(0) => return Ok(false),
        Ok(_) => {}
        Err(rustix::io::Errno::INTR) => return Ok(true),
        Err(error) => return Err(error.to_string()),
    }
    events.read().map_err(|e| e.to_string())?;
    queue.dispatch_pending(capture).map_err(|e| e.to_string())?;
    Ok(true)
}

impl Shot {
    fn finish(self) -> Option<(String, Frame)> {
        let frame = match self.storage.filter(|_| self.state == ShotState::Ready)? {
            Storage::Shared(memory) => {
                let layout = self.shared_layout?;
                let (pixels, format) = to_supported_format(memory, fourcc(layout.format)?)?;
                let (width, height) = (layout.width as usize, layout.height as usize);
                Frame::Memory(Image { pixels, width, height, stride: layout.stride as usize, format })
            }
            Storage::Gpu(buffer) => {
                let GpuLayout { width, height, .. } = self.gpu_layout?;
                Frame::Gpu { buffer: Arc::new(buffer), width: width as usize, height: height as usize }
            }
        };
        // Hyprland turns the pictures itself. Compositors based on wlroots deliver them as the monitor shows them.
        let transform = if hyprland::runtime_dir().is_some() { Transform::Normal } else { self.transform };
        if transform == Transform::Normal && !self.upside_down {
            return Some((self.name, frame));
        }
        let image = upright(frame.into_image().ok()?, transform, self.upside_down);
        Some((self.name, Frame::Memory(image)))
    }

    /// Creates the memory for the picture and tells the compositor to fill it.
    fn start_copy(
        &mut self,
        request: &ZwlrScreencopyFrameV1,
        shm: &WlShm,
        gpu: Option<&Gpu>,
        handle: &QueueHandle<Capture>,
    ) -> Option<()> {
        let buffer = match gpu {
            Some(gpu) => self.create_gpu_buffer(gpu, handle)?,
            None => self.create_shared_buffer(shm, handle)?,
        };
        request.copy(&buffer);
        Some(())
    }

    fn create_gpu_buffer(&mut self, gpu: &Gpu, handle: &QueueHandle<Capture>) -> Option<WlBuffer> {
        let GpuLayout { fourcc, width, height } = self.gpu_layout?;
        let memory = GpuBuffer::new(gpu.device.as_ref()?, fourcc, width, height, &gpu.displayable)?;
        let parameters = gpu.dmabuf.create_params(handle, ());
        let (modifier_high, modifier_low) = ((memory.modifier >> 32) as u32, memory.modifier as u32);
        for (index, plane) in (0..).zip(&memory.planes) {
            parameters.add(plane.file.as_fd(), index, plane.offset, plane.stride, modifier_high, modifier_low);
        }
        let buffer = parameters.create_immed(width as i32, height as i32, fourcc, BufferFlags::empty(), handle, ());
        self.storage = Some(Storage::Gpu(memory));
        Some(buffer)
    }

    fn create_shared_buffer(&mut self, shm: &WlShm, handle: &QueueHandle<Capture>) -> Option<WlBuffer> {
        let SharedLayout { format, width, height, stride } = self.shared_layout?;
        let length = stride as usize * height as usize;
        let file = memfd_create("snoop-frame", MemfdFlags::CLOEXEC).ok()?;
        ftruncate(&file, length as u64).ok()?;
        self.storage = Some(Storage::Shared(SharedMemory::map(&file, length).ok()?));
        let pool = shm.create_pool(file.as_fd(), length as i32, handle, ());
        let buffer = pool.create_buffer(0, width as i32, height as i32, stride as i32, format, handle, ());
        pool.destroy();
        Some(buffer)
    }
}

/// Wayland uses the common format codes except for the two oldest formats.
fn fourcc(format: wl_shm::Format) -> Option<Format> {
    match format {
        wl_shm::Format::Argb8888 => Some(Format::Argb8888),
        wl_shm::Format::Xrgb8888 => Some(Format::Xrgb8888),
        other => Format::try_from(u32::from(other)).ok(),
    }
}

/// Turns the picture of a rotated or mirrored monitor the way the user sees it.
fn upright(image: Image, transform: Transform, upside_down: bool) -> Image {
    let (w, h) = (image.width, image.height);
    let image = if upside_down { image.rearranged(w, h, |x, y| (x, h - 1 - y)) } else { image };
    match transform {
        Transform::_90 => image.rearranged(h, w, |x, y| (y, h - 1 - x)),
        Transform::_180 => image.rearranged(w, h, |x, y| (w - 1 - x, h - 1 - y)),
        Transform::_270 => image.rearranged(h, w, |x, y| (w - 1 - y, x)),
        Transform::Flipped => image.rearranged(w, h, |x, y| (w - 1 - x, y)),
        Transform::Flipped90 => image.rearranged(h, w, |x, y| (y, x)),
        Transform::Flipped180 => image.rearranged(w, h, |x, y| (x, h - 1 - y)),
        Transform::Flipped270 => image.rearranged(h, w, |x, y| (w - 1 - y, h - 1 - x)),
        _ => image,
    }
}

impl Dispatch<WlOutput, usize> for Capture {
    fn event(
        capture: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(shot) = capture.shots.get_mut(*index) else { return };
        match event {
            wl_output::Event::Name { name } => shot.name = name,
            wl_output::Event::Geometry { transform: WEnum::Value(transform), .. } => shot.transform = transform,
            _ => {}
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, usize> for Capture {
    fn event(
        capture: &mut Self,
        request: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        index: &usize,
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        use zwlr_screencopy_frame_v1::Event;
        let Some(shot) = capture.shots.get_mut(*index) else { return };
        match event {
            Event::Buffer { format: WEnum::Value(format), width, height, stride } => {
                shot.shared_layout = Some(SharedLayout { format, width, height, stride });
            }
            Event::LinuxDmabuf { format, width, height } => {
                shot.gpu_layout = Some(GpuLayout { fourcc: format, width, height });
            }
            Event::BufferDone if shot.start_copy(request, &capture.shm, capture.gpu.as_ref(), handle).is_none() => {
                shot.state = ShotState::Failed;
            }
            Event::Flags { flags: WEnum::Value(flags) } => shot.upside_down = flags.contains(Flags::YInvert),
            Event::Ready { .. } => shot.state = ShotState::Ready,
            Event::Failed => shot.state = ShotState::Failed,
            _ => {}
        }
    }
}

impl Dispatch<ZwpLinuxDmabufFeedbackV1, ()> for Capture {
    fn event(
        capture: &mut Self,
        _: &ZwpLinuxDmabufFeedbackV1,
        event: zwp_linux_dmabuf_feedback_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_linux_dmabuf_feedback_v1::Event::MainDevice { device } = event
            && let Some(gpu) = capture.gpu.as_mut()
        {
            gpu.device_number = device.try_into().ok().map(u64::from_ne_bytes);
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Capture {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(Capture: ignore WlShm);
delegate_noop!(Capture: ignore WlShmPool);
delegate_noop!(Capture: ignore WlBuffer);
delegate_noop!(Capture: ignore ZwlrScreencopyManagerV1);
delegate_noop!(Capture: ignore ZwpLinuxDmabufV1);
delegate_noop!(Capture: ignore ZwpLinuxBufferParamsV1);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::PixelFormat;
    use gtk4::glib::Bytes;

    /// 3 x 2 pixels, numbered 0 1 2 / 3 4 5.
    fn numbered() -> Image {
        let pixels: Vec<u8> = (0..6).flat_map(|n| [n; 4]).collect();
        Image { pixels: Bytes::from_owned(pixels), width: 3, height: 2, stride: 12, format: PixelFormat::Bgrx }
    }

    fn turned(transform: Transform) -> (usize, Vec<u8>) {
        let image = upright(numbered(), transform, false);
        (image.width, image.pixels.iter().step_by(4).copied().collect())
    }

    #[test]
    fn rotated_monitors_are_turned_upright() {
        assert_eq!(turned(Transform::Normal), (3, vec![0, 1, 2, 3, 4, 5]));
        assert_eq!(turned(Transform::_90), (2, vec![3, 0, 4, 1, 5, 2]));
        assert_eq!(turned(Transform::_180), (3, vec![5, 4, 3, 2, 1, 0]));
        assert_eq!(turned(Transform::_270), (2, vec![2, 5, 1, 4, 0, 3]));
        assert_eq!(turned(Transform::Flipped), (3, vec![2, 1, 0, 5, 4, 3]));
    }
}

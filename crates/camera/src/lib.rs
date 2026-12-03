//! Camera capture over Video4Linux2 and Media Foundation, behind a safe API.
//!
//! This crate exists because the rest of the workspace forbids
//! unsafe code, and talking to a camera on Linux means ioctls
//! and mmap. The whole unsafe surface lives here, in one small
//! audited module: open a device, negotiate YUYV, queue mmap
//! buffers, and hand out borrowed frames that requeue
//! themselves on drop. Everything above this crate sees plain
//! safe Rust.
//!
//! The ioctl numbers and struct layouts are the fixed kernel
//! ABI, cross-checked against <linux/videodev2.h> (sizes:
//! capability 104, format 208, requestbuffers 20, buffer 88)
//! and pinned by the layout test at the bottom of this file.
//! The `v4l` crate is deliberately not used: its sys crate
//! runs bindgen at build time and would require libclang on
//! every build host, release builds included.
//!
//! Windows has no Video4Linux2, so it runs a Media Foundation
//! backend behind the same public API instead: devices are
//! enumerated with MFEnumDeviceSources, frames arrive through
//! the async source reader's callback into a one-slot queue,
//! and the reader's video processing stays enabled, so cameras
//! that natively offer only NV12 or MJPEG are converted to
//! YUYV by Media Foundation itself. macOS keeps the V4L2 code
//! as it compiles today (it finds no device node and reports
//! no camera).

use std::time::Duration;

#[cfg(not(target_os = "windows"))]
const VIDIOC_QUERYCAP: libc::c_ulong = 0x8068_5600;
#[cfg(not(target_os = "windows"))]
const VIDIOC_S_FMT: libc::c_ulong = 0xc0d0_5605;
#[cfg(not(target_os = "windows"))]
const VIDIOC_REQBUFS: libc::c_ulong = 0xc014_5608;
#[cfg(not(target_os = "windows"))]
const VIDIOC_QUERYBUF: libc::c_ulong = 0xc058_5609;
#[cfg(not(target_os = "windows"))]
const VIDIOC_QBUF: libc::c_ulong = 0xc058_560f;
#[cfg(not(target_os = "windows"))]
const VIDIOC_DQBUF: libc::c_ulong = 0xc058_5611;
#[cfg(not(target_os = "windows"))]
const VIDIOC_STREAMON: libc::c_ulong = 0x4004_5612;
#[cfg(not(target_os = "windows"))]
const VIDIOC_STREAMOFF: libc::c_ulong = 0x4004_5613;

#[cfg(not(target_os = "windows"))]
const V4L2_BUF_TYPE_VIDEO_CAPTURE: u32 = 1;
#[cfg(not(target_os = "windows"))]
const V4L2_MEMORY_MMAP: u32 = 1;
#[cfg(not(target_os = "windows"))]
const V4L2_FIELD_NONE: u32 = 1;
#[cfg(not(target_os = "windows"))]
const V4L2_CAP_VIDEO_CAPTURE: u32 = 0x0000_0001;
#[cfg(not(target_os = "windows"))]
const V4L2_CAP_STREAMING: u32 = 0x0400_0000;
#[cfg(not(target_os = "windows"))]
const FOURCC_YUYV: u32 = 0x5659_5559;

/// `struct v4l2_format` (208 bytes): only the pix fields are
/// modeled; the rest of the union stays zeroed bytes.
#[cfg(not(target_os = "windows"))]
#[repr(C)]
struct V4l2Format {
    typ: u32,
    _align: u32,
    width: u32,
    height: u32,
    pixelformat: u32,
    field: u32,
    bytesperline: u32,
    sizeimage: u32,
    colorspace: u32,
    priv_: u32,
    flags: u32,
    ycbcr_enc: u32,
    quantization: u32,
    xfer_func: u32,
    _rest: [u8; 208 - 56],
}

/// `struct v4l2_requestbuffers` (20 bytes).
#[cfg(not(target_os = "windows"))]
#[repr(C)]
struct V4l2RequestBuffers {
    count: u32,
    typ: u32,
    memory: u32,
    capabilities: u32,
    reserved: u32,
}

/// `struct v4l2_buffer` (88 bytes), mmap flavor.
#[cfg(not(target_os = "windows"))]
#[repr(C)]
struct V4l2Buffer {
    index: u32,
    typ: u32,
    bytesused: u32,
    flags: u32,
    field: u32,
    _ts_align: u32,
    timestamp_s: i64,
    timestamp_us: i64,
    _timecode: [u8; 16],
    sequence: u32,
    memory: u32,
    m_offset: u32,
    _m_pad: u32,
    length: u32,
    _reserved: [u8; 12],
}

/// The outcome of one [`Camera::next_frame`] wait.
pub enum FrameOutcome<'a> {
    /// A frame is ready; it requeues when dropped.
    Frame(Frame<'a>),
    /// No frame arrived within the timeout.
    Timeout,
    /// The device errored.
    Failed,
}

/// One captured frame: a borrowed view of the driver's mmap
/// buffer, valid until the frame is dropped (which hands the
/// buffer back to the driver).
pub struct Frame<'a> {
    camera: &'a mut Camera,
    index: u32,
    data: &'a [u8],
}

impl Frame<'_> {
    /// The frame's YUYV bytes (two bytes per pixel).
    #[must_use]
    pub fn data(&self) -> &[u8] {
        self.data
    }
}

impl Drop for Frame<'_> {
    fn drop(&mut self) {
        // Best effort: a failed requeue loses one buffer from
        // the rotation, it must not panic during teardown.
        let _ = self.camera.queue(self.index);
    }
}

/// One open camera: the negotiated frame shape and the
/// platform capture state (the device fd and mmap'd buffers
/// on Linux, the Media Foundation objects on Windows).
pub struct Camera {
    #[cfg(not(target_os = "windows"))]
    fd: libc::c_int,
    width: u32,
    height: u32,
    #[cfg(not(target_os = "windows"))]
    buffers: Vec<(*mut libc::c_void, usize)>,
    #[cfg(target_os = "windows")]
    win: WinState,
}

// SAFETY: the fd and buffers are only ever touched through
// &mut self (next_frame borrows exclusively, open/drop are
// exclusive), so moving the camera between threads cannot
// race. The capture thread owns it for its whole life.
unsafe impl Send for Camera {}

impl Camera {
    /// The negotiated frame width.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The negotiated frame height.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }
}

/// The Video4Linux2 implementation (Linux and macOS, where
/// the code compiles as it does today).
#[cfg(not(target_os = "windows"))]
impl Camera {
    /// Tries /dev/video0 through /dev/video7 in order and
    /// returns the first device that answers as a streaming
    /// capture device and accepts YUYV at (or near) the asked
    /// size. The error distinguishes the ways this fails,
    /// because callers word them differently for the user.
    ///
    /// # Errors
    /// A user-readable sentence: no device node answered, or
    /// every answering device refused the format.
    pub fn open_first(width: u32, height: u32) -> Result<Self, String> {
        let mut saw_device = false;
        for index in 0..8 {
            let path = format!("/dev/video{index}");
            let c_path = match std::ffi::CString::new(path) {
                Ok(p) => p,
                Err(_) => continue,
            };
            // SAFETY: a plain open of a device node; the fd is
            // owned by the returned struct from here on.
            let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
            if fd < 0 {
                continue;
            }
            saw_device = true;
            match Self::negotiate(fd, width, height) {
                Ok(camera) => return Ok(camera),
                Err(()) => {
                    // SAFETY: fd came from the open above and
                    // is not used after this.
                    unsafe { libc::close(fd) };
                }
            }
        }
        Err(if saw_device {
            "The camera would not open, or its format is not supported.".to_owned()
        } else {
            "No camera found on this machine.".to_owned()
        })
    }

    /// QUERYCAP, S_FMT, REQBUFS, mmap: the full setup for one
    /// device. Any failure is a plain Err; the caller closes
    /// the fd and tries the next device.
    fn negotiate(fd: libc::c_int, want_w: u32, want_h: u32) -> Result<Self, ()> {
        // Capability check: capture + streaming, from the
        // device_caps when the driver reports them, else the
        // top-level capabilities (offsets 88 and 84 in the
        // 104-byte capability struct).
        let mut capability = [0u8; 104];
        // SAFETY: ioctl with a correctly sized buffer for
        // VIDIOC_QUERYCAP.
        if unsafe { libc::ioctl(fd, VIDIOC_QUERYCAP, capability.as_mut_ptr()) } < 0 {
            return Err(());
        }
        let read_u32 = |at: usize| {
            u32::from_ne_bytes([
                capability[at],
                capability[at + 1],
                capability[at + 2],
                capability[at + 3],
            ])
        };
        let caps = {
            let device_caps = read_u32(88);
            if device_caps != 0 {
                device_caps
            } else {
                read_u32(84)
            }
        };
        if caps & (V4L2_CAP_VIDEO_CAPTURE | V4L2_CAP_STREAMING)
            != (V4L2_CAP_VIDEO_CAPTURE | V4L2_CAP_STREAMING)
        {
            return Err(());
        }

        let mut format: V4l2Format = unsafe { std::mem::zeroed() };
        format.typ = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        format.width = want_w;
        format.height = want_h;
        format.pixelformat = FOURCC_YUYV;
        format.field = V4L2_FIELD_NONE;
        // SAFETY: ioctl with a struct of the ABI size for
        // VIDIOC_S_FMT; the driver writes the accepted shape
        // back into it.
        if unsafe { libc::ioctl(fd, VIDIOC_S_FMT, &mut format) } < 0 {
            return Err(());
        }
        // The driver may adjust the size; it may not
        // substitute a compressed format this pipeline cannot
        // convert.
        if format.pixelformat != FOURCC_YUYV
            || format.width == 0
            || format.height == 0
            || format.width % 2 != 0
            || format.height % 2 != 0
        {
            return Err(());
        }
        let (width, height) = (format.width, format.height);

        let mut request: V4l2RequestBuffers = unsafe { std::mem::zeroed() };
        request.count = 4;
        request.typ = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        request.memory = V4L2_MEMORY_MMAP;
        // SAFETY: ioctl with a struct of the ABI size for
        // VIDIOC_REQBUFS.
        if unsafe { libc::ioctl(fd, VIDIOC_REQBUFS, &mut request) } < 0 || request.count == 0 {
            return Err(());
        }

        let mut buffers = Vec::new();
        for index in 0..request.count {
            let mut buffer: V4l2Buffer = unsafe { std::mem::zeroed() };
            buffer.typ = V4L2_BUF_TYPE_VIDEO_CAPTURE;
            buffer.memory = V4L2_MEMORY_MMAP;
            buffer.index = index;
            // SAFETY: ioctl with a struct of the ABI size for
            // VIDIOC_QUERYBUF; the driver fills length and the
            // mmap offset.
            if unsafe { libc::ioctl(fd, VIDIOC_QUERYBUF, &mut buffer) } < 0 {
                return Err(());
            }
            // SAFETY: mmap of the driver-owned capture buffer
            // at the offset QUERYBUF returned, for exactly its
            // length.
            let map = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    buffer.length as usize,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_SHARED,
                    fd,
                    libc::off_t::from(buffer.m_offset),
                )
            };
            if map == libc::MAP_FAILED {
                return Err(());
            }
            buffers.push((map, buffer.length as usize));
        }

        let camera = Self { fd, width, height, buffers };
        for index in 0..camera.buffers.len() {
            camera.queue(index as u32)?;
        }
        let mut typ = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        // SAFETY: STREAMON takes a pointer to the buffer type.
        if unsafe { libc::ioctl(fd, VIDIOC_STREAMON, &mut typ) } < 0 {
            return Err(());
        }
        Ok(camera)
    }

    /// Queues one capture buffer with the driver.
    fn queue(&self, index: u32) -> Result<(), ()> {
        let mut buffer: V4l2Buffer = unsafe { std::mem::zeroed() };
        buffer.typ = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        buffer.memory = V4L2_MEMORY_MMAP;
        buffer.index = index;
        // SAFETY: ioctl with a struct of the ABI size for
        // VIDIOC_QBUF.
        if unsafe { libc::ioctl(self.fd, VIDIOC_QBUF, &mut buffer) } < 0 {
            return Err(());
        }
        Ok(())
    }

    /// Waits up to `timeout` for the next frame and dequeues
    /// it. The returned frame borrows the camera; dropping it
    /// requeues the buffer.
    pub fn next_frame(&mut self, timeout: Duration) -> FrameOutcome<'_> {
        let mut pollfd = libc::pollfd { fd: self.fd, events: libc::POLLIN, revents: 0 };
        let millis = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: poll on the camera fd with a one-slot pollfd
        // array.
        let ready = unsafe { libc::poll(&mut pollfd, 1, millis) };
        if ready < 0 {
            return FrameOutcome::Failed;
        }
        if ready == 0 || pollfd.revents & libc::POLLIN == 0 {
            return FrameOutcome::Timeout;
        }
        let mut buffer: V4l2Buffer = unsafe { std::mem::zeroed() };
        buffer.typ = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        buffer.memory = V4L2_MEMORY_MMAP;
        // SAFETY: ioctl with a struct of the ABI size for
        // VIDIOC_DQBUF, gated by the poll above.
        if unsafe { libc::ioctl(self.fd, VIDIOC_DQBUF, &mut buffer) } < 0 {
            return FrameOutcome::Failed;
        }
        let index = buffer.index;
        let Some(&(map, map_len)) = self.buffers.get(index as usize) else {
            return FrameOutcome::Failed;
        };
        // Some drivers leave bytesused at zero for capture;
        // the mapped length is the frame's size then.
        let used =
            if buffer.bytesused == 0 { map_len } else { (buffer.bytesused as usize).min(map_len) };
        // SAFETY: the driver filled `used` bytes of the
        // mmap'd buffer; the slice lives exactly as long as
        // the Frame that requeues the buffer on drop, and the
        // &mut borrow of the camera prevents a second dequeue
        // (or any other access) in between.
        let data = unsafe { std::slice::from_raw_parts(map.cast::<u8>(), used) };
        FrameOutcome::Frame(Frame { camera: self, index, data })
    }
}

/// Shared state between the capture thread (which owns the Camera
/// and waits in next_frame) and the Media Foundation worker threads
/// (which run the source reader callback). One frame slot, newest
/// wins: a slow consumer drops stale frames instead of building
/// latency, matching the call pipeline's shallow-channel design.
#[cfg(target_os = "windows")]
struct Shared {
    slot: std::sync::Mutex<Slot>,
    ready: std::sync::Condvar,
    /// Set once by open_first; the callback re-issues ReadSample on
    /// it after every delivered sample. A mutex rather than a
    /// OnceLock so a failed open can clear the slot again: reader
    /// -> callback -> Shared -> reader would otherwise be a
    /// self-sustaining cycle with no external owner once
    /// open_device returns its error.
    reader: std::sync::Mutex<Option<ReaderSlot>>,
}

#[cfg(target_os = "windows")]
#[derive(Default)]
struct Slot {
    latest: Option<Vec<u8>>,
    failed: bool,
    closed: bool,
}

/// An IMFSourceReader handle shared with the async callback.
///
/// SAFETY: re-issuing ReadSample from inside OnReadSample is the
/// documented async source reader pattern, and IMFSourceReader is
/// a free-threaded Media Foundation object; the windows crate does
/// not mark the interface Send or Sync, so the assertion lives here
/// with its reason, the same style as the Send note on Camera.
#[cfg(target_os = "windows")]
struct ReaderSlot(windows::Win32::Media::MediaFoundation::IMFSourceReader);

#[cfg(target_os = "windows")]
unsafe impl Send for ReaderSlot {}
#[cfg(target_os = "windows")]
unsafe impl Sync for ReaderSlot {}

/// Everything the Windows backend owns besides the negotiated
/// size: the shared frame slot, the frame currently handed out,
/// and the COM objects, kept alive for the camera's whole life.
#[cfg(target_os = "windows")]
struct WinState {
    shared: std::sync::Arc<Shared>,
    scratch: Vec<u8>,
    reader: Option<windows::Win32::Media::MediaFoundation::IMFSourceReader>,
    source: Option<windows::Win32::Media::MediaFoundation::IMFMediaSource>,
    #[allow(dead_code)]
    callback: Option<windows::Win32::Media::MediaFoundation::IMFSourceReaderCallback>,
    com_initialized: bool,
    mf_started: bool,
}

/// The async source reader callback. Media Foundation calls
/// OnReadSample on its own worker threads whenever a requested
/// sample lands; the callback copies the frame into the shared
/// slot and immediately asks for the next one, so exactly one
/// ReadSample is ever outstanding.
#[cfg(target_os = "windows")]
#[windows::core::implement(windows::Win32::Media::MediaFoundation::IMFSourceReaderCallback)]
struct FrameCallback {
    shared: std::sync::Arc<Shared>,
}

#[cfg(target_os = "windows")]
impl windows::Win32::Media::MediaFoundation::IMFSourceReaderCallback_Impl for FrameCallback_Impl {
    fn OnReadSample(
        &self,
        status: windows::core::HRESULT,
        _stream_index: u32,
        stream_flags: u32,
        _timestamp: i64,
        sample: windows::core::Ref<'_, windows::Win32::Media::MediaFoundation::IMFSample>,
    ) -> windows::core::Result<()> {
        use windows::Win32::Media::MediaFoundation::{
            MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
            MF_SOURCE_READERF_ERROR, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
        };
        // A mid-stream media type change is a failure here, not a
        // renegotiation: the camera reports the dimensions
        // negotiated at open for its whole life, so samples of a
        // new size would be interpreted at the old dimensions.
        // Failing lets the caller drop and reopen the camera.
        let failed = status.is_err()
            || stream_flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0
            || stream_flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0
            || stream_flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0;
        if failed {
            if let Ok(mut slot) = self.shared.slot.lock() {
                slot.failed = true;
            }
            self.shared.ready.notify_all();
            return Ok(());
        }
        if let Some(sample) = sample.as_ref() {
            // SAFETY: the sample is the one Media Foundation just
            // delivered to this callback; converting it to a
            // contiguous buffer and copying out of its locked
            // memory happens entirely before the lock is released.
            let bytes = unsafe {
                sample.ConvertToContiguousBuffer().and_then(|buffer| {
                    let mut ptr: *mut u8 = std::ptr::null_mut();
                    let mut len = 0u32;
                    buffer.Lock(&mut ptr, None, Some(&mut len))?;
                    let data = if ptr.is_null() || len == 0 {
                        Vec::new()
                    } else {
                        std::slice::from_raw_parts(ptr, len as usize).to_vec()
                    };
                    let _ = buffer.Unlock();
                    Ok(data)
                })
            };
            if let Ok(data) = bytes {
                if !data.is_empty() {
                    if let Ok(mut slot) = self.shared.slot.lock() {
                        if !slot.closed {
                            slot.latest = Some(data);
                        }
                    }
                    self.shared.ready.notify_all();
                }
            }
        }
        // Ask for the next sample unless teardown has begun.
        let closed = self.shared.slot.lock().map(|slot| slot.closed).unwrap_or(true);
        if !closed {
            let sync_failed = {
                let reader_guard = self.shared.reader.lock();
                match &reader_guard {
                    Ok(guard) => match guard.as_ref() {
                        Some(reader) => {
                            // SAFETY: one outstanding ReadSample at a time is
                            // the async reader's contract; this callback is the
                            // only place that re-issues it.
                            unsafe {
                                reader
                                    .0
                                    .ReadSample(
                                        MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                                        0,
                                        None,
                                        None,
                                        None,
                                        None,
                                    )
                                    .is_err()
                            }
                        }
                        None => false,
                    },
                    Err(_) => false,
                }
            };
            if sync_failed {
                // A synchronous failure means no further callback
                // will arrive, so record it like the async error
                // path above; without this, next_frame waits out
                // its timeouts forever on a dead capture.
                if let Ok(mut slot) = self.shared.slot.lock() {
                    slot.failed = true;
                }
                self.shared.ready.notify_all();
            }
        }
        Ok(())
    }

    fn OnFlush(&self, _stream_index: u32) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnEvent(
        &self,
        _stream_index: u32,
        _event: windows::core::Ref<'_, windows::Win32::Media::MediaFoundation::IMFMediaEvent>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

#[cfg(target_os = "windows")]
const NO_CAMERA: &str = "No camera found on this machine.";
#[cfg(target_os = "windows")]
const WOULD_NOT_OPEN: &str = "The camera would not open, or its format is not supported.";

/// Undoes the MFStartup (and, when flagged, the CoInitializeEx)
/// that open_first performed. Only for exits after MFStartup
/// succeeded; the MFStartup failure exit uninitializes COM on
/// its own because there is no MF to shut down.
///
/// SAFETY: the caller is an exit of open_first or of the device
/// loop it hands off to; nothing MF is alive at those points
/// except the startup itself.
#[cfg(target_os = "windows")]
fn mf_teardown(com_initialized: bool) {
    use windows::Win32::Media::MediaFoundation::MFShutdown;
    unsafe {
        let _ = MFShutdown();
        if com_initialized {
            windows::Win32::System::Com::CoUninitialize();
        }
    }
}

/// The Media Foundation implementation (Windows). Same public
/// API and same error sentences as the Video4Linux2 path.
#[cfg(target_os = "windows")]
impl Camera {
    /// Enumerates Media Foundation video capture devices in
    /// order and returns the first one that opens and accepts
    /// YUYV output at (or near) the asked size; Media Foundation's
    /// own video processing is enabled, so cameras that natively
    /// offer only NV12 or MJPEG are converted to YUYV by the
    /// source reader instead of being refused.
    ///
    /// # Errors
    /// A user-readable sentence: no capture device answered, or
    /// every answering device refused to open or to produce YUYV.
    /// Permission-denied (Windows camera privacy) lands in the
    /// second sentence, like an open refusal on Linux.
    pub fn open_first(width: u32, height: u32) -> Result<Self, String> {
        use windows::Win32::Media::MediaFoundation::*;
        use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

        // COM and Media Foundation live on this thread, which in
        // the caller is the dedicated capture thread that owns the
        // camera for its whole life. MTA: the async reader delivers
        // callbacks on MF worker threads and this thread never
        // pumps messages.
        // SAFETY: plain COM/MF process initialization on the
        // calling thread; the booleans record exactly what this
        // call started so teardown undoes only its own work.
        let com_initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        // SAFETY: as above; MFStartup pairs with the MFShutdown in
        // teardown and in the failure exits below.
        let mf_started = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }.is_ok();
        if !mf_started {
            if com_initialized {
                // SAFETY: pairs with the CoInitializeEx above.
                unsafe { windows::Win32::System::Com::CoUninitialize() };
            }
            return Err(WOULD_NOT_OPEN.to_owned());
        }
        // Enumerate capture devices.
        // SAFETY: MFEnumDeviceSources fills an array of
        // IMFActivate pointers and a count; the array is freed
        // with CoTaskMemFree after the devices are cloned out of
        // it, and each element is read exactly once.
        let devices: Vec<IMFActivate> = unsafe {
            let mut attrs: Option<IMFAttributes> = None;
            if MFCreateAttributes(&mut attrs, 1).is_err() {
                mf_teardown(com_initialized);
                return Err(WOULD_NOT_OPEN.to_owned());
            }
            let Some(attrs) = attrs else {
                mf_teardown(com_initialized);
                return Err(WOULD_NOT_OPEN.to_owned());
            };
            if attrs
                .SetGUID(
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
                )
                .is_err()
            {
                mf_teardown(com_initialized);
                return Err(WOULD_NOT_OPEN.to_owned());
            }
            let mut raw: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count = 0u32;
            if MFEnumDeviceSources(&attrs, &mut raw, &mut count).is_err() {
                mf_teardown(com_initialized);
                return Err(WOULD_NOT_OPEN.to_owned());
            }
            let mut found = Vec::new();
            if !raw.is_null() {
                for item in std::slice::from_raw_parts(raw, count as usize) {
                    if let Some(device) = item.clone() {
                        found.push(device);
                    }
                }
                CoTaskMemFree(Some(raw.cast()));
            }
            found
        };
        Self::open_from_devices(devices, width, height, com_initialized)
    }

    /// The device half of open_first, split out so the tests can
    /// inject the enumeration result: an empty list must answer
    /// the no-camera sentence on any host, camera-equipped or
    /// not, and every open failure must answer the would-not-open
    /// sentence. COM and MF are already started by the caller;
    /// every exit here tears them down again except a successful
    /// open, whose teardown is the camera's Drop.
    fn open_from_devices(
        devices: Vec<windows::Win32::Media::MediaFoundation::IMFActivate>,
        width: u32,
        height: u32,
        com_initialized: bool,
    ) -> Result<Self, String> {
        if devices.is_empty() {
            mf_teardown(com_initialized);
            return Err(NO_CAMERA.to_owned());
        }

        for device in devices {
            match Self::open_device(device, width, height, com_initialized) {
                Ok(camera) => return Ok(camera),
                Err(()) => continue,
            }
        }
        mf_teardown(com_initialized);
        Err(WOULD_NOT_OPEN.to_owned())
    }

    /// Activates one enumerated device, builds the async source
    /// reader, and negotiates YUYV output. Any failure is a plain
    /// Err; the caller tries the next device. On failure the media
    /// source is shut down before returning.
    fn open_device(
        device: windows::Win32::Media::MediaFoundation::IMFActivate,
        want_w: u32,
        want_h: u32,
        com_initialized: bool,
    ) -> Result<Self, ()> {
        use windows::Win32::Media::MediaFoundation::*;

        // SAFETY: the activate object came from
        // MFEnumDeviceSources in open_first and is consumed here.
        let source: IMFMediaSource = unsafe { device.ActivateObject() }.map_err(|_| ())?;

        let shared = std::sync::Arc::new(Shared {
            slot: std::sync::Mutex::new(Slot::default()),
            ready: std::sync::Condvar::new(),
            reader: std::sync::Mutex::new(None),
        });
        let callback: IMFSourceReaderCallback = FrameCallback { shared: shared.clone() }.into();

        // SAFETY: attribute stores are plain COM objects; every
        // call's HRESULT is checked, and on any error the source
        // is shut down before the Err return.
        let reader = unsafe {
            let mut attrs: Option<IMFAttributes> = None;
            let built = (|| -> windows::core::Result<IMFSourceReader> {
                MFCreateAttributes(&mut attrs, 2)?;
                let attrs = attrs
                    .as_ref()
                    .ok_or(windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
                attrs.SetUnknown(&MF_SOURCE_READER_ASYNC_CALLBACK, &callback)?;
                attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
                MFCreateSourceReaderFromMediaSource(&source, attrs)
            })();
            match built {
                Ok(reader) => reader,
                Err(_) => {
                    let _ = source.Shutdown();
                    return Err(());
                }
            }
        };

        // Negotiate YUYV at the asked size; if the exact size is
        // refused, retry with the subtype alone (the V4L2 path
        // likewise accepts the driver's adjusted size, but never
        // a substituted format). If both requests fail the device
        // is rejected: proceeding would negotiate on whatever
        // default type the reader already had, which is not
        // necessarily YUYV.
        // SAFETY: media type objects are plain COM objects; the
        // subtype is always set to YUY2 by this code, so a success
        // means YUYV output by construction, whatever the camera
        // natively produces.
        let negotiated = unsafe {
            let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let make_type = |with_size: bool| -> windows::core::Result<IMFMediaType> {
                let mtype: IMFMediaType = MFCreateMediaType()?;
                mtype.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                mtype.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_YUY2)?;
                if with_size {
                    mtype.SetUINT64(
                        &MF_MT_FRAME_SIZE,
                        (u64::from(want_w) << 32) | u64::from(want_h),
                    )?;
                }
                Ok(mtype)
            };
            let exact =
                make_type(true).and_then(|mtype| reader.SetCurrentMediaType(stream, None, &mtype));
            if exact.is_err() {
                let fallback = make_type(false)
                    .and_then(|mtype| reader.SetCurrentMediaType(stream, None, &mtype));
                if fallback.is_err() {
                    // Failure exit of open_device (this block runs
                    // inside its unsafe scope): shut the source
                    // down and reject the device, as the other
                    // negotiation failures below do.
                    let _ = source.Shutdown();
                    return Err(());
                }
            }
            reader.GetCurrentMediaType(stream).and_then(|mtype| mtype.GetUINT64(&MF_MT_FRAME_SIZE))
        };
        let (width, height) = match negotiated {
            Ok(packed) => ((packed >> 32) as u32, packed as u32),
            Err(_) => {
                // SAFETY: failure exit; the reader holds the only
                // other reference to the source.
                unsafe {
                    let _ = source.Shutdown();
                }
                return Err(());
            }
        };
        if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
            // SAFETY: as above.
            unsafe {
                let _ = source.Shutdown();
            }
            return Err(());
        }

        match shared.reader.lock() {
            Ok(mut slot) => *slot = Some(ReaderSlot(reader.clone())),
            Err(_) => {
                // SAFETY: as above.
                unsafe {
                    let _ = source.Shutdown();
                }
                return Err(());
            }
        }
        // Kick off the first read; the callback re-issues it from
        // here on.
        // SAFETY: the reader is fully configured and the callback
        // is registered; this is the one ReadSample issued outside
        // the callback.
        unsafe {
            if reader
                .ReadSample(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0, None, None, None, None)
                .is_err()
            {
                // Clear the reader slot before returning: with the
                // reader still in Shared, reader -> callback ->
                // Shared -> reader is a cycle that keeps itself
                // alive after this error drops every other owner.
                if let Ok(mut slot) = shared.reader.lock() {
                    *slot = None;
                }
                let _ = source.Shutdown();
                return Err(());
            }
        }

        Ok(Self {
            width,
            height,
            win: WinState {
                shared,
                scratch: Vec::new(),
                reader: Some(reader),
                source: Some(source),
                callback: Some(callback),
                com_initialized,
                mf_started: true,
            },
        })
    }

    /// There is no capture buffer to requeue; frames are owned
    /// copies by the time they are handed out.
    fn queue(&self, _index: u32) -> Result<(), ()> {
        Ok(())
    }

    /// Waits up to `timeout` for the callback to deliver a frame.
    /// The returned frame borrows the camera; dropping it is a
    /// no-op beyond releasing the borrow.
    pub fn next_frame(&mut self, timeout: Duration) -> FrameOutcome<'_> {
        let shared = self.win.shared.clone();
        let frame = {
            let mut slot = shared.slot.lock().unwrap_or_else(|p| p.into_inner());
            let deadline = std::time::Instant::now() + timeout;
            loop {
                if slot.failed {
                    return FrameOutcome::Failed;
                }
                if let Some(frame) = slot.latest.take() {
                    break frame;
                }
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    return FrameOutcome::Timeout;
                }
                let (guard, outcome) =
                    shared.ready.wait_timeout(slot, remaining).unwrap_or_else(|p| p.into_inner());
                slot = guard;
                if outcome.timed_out() && slot.latest.is_none() && !slot.failed {
                    return FrameOutcome::Timeout;
                }
            }
        };
        self.win.scratch = frame;
        // SAFETY: the scratch buffer holds exactly one delivered
        // frame and is not touched again until the Frame is
        // dropped: the Frame carries the &mut borrow of the
        // camera, so no second next_frame (or any other access)
        // can intervene, the same argument as the V4L2 mmap slice.
        let data = unsafe {
            std::slice::from_raw_parts(self.win.scratch.as_ptr(), self.win.scratch.len())
        };
        FrameOutcome::Frame(Frame { camera: self, index: 0, data })
    }
}

#[cfg(not(target_os = "windows"))]
impl Drop for Camera {
    fn drop(&mut self) {
        let mut typ = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        // SAFETY: STREAMOFF on the owned fd, then unmap the
        // capture buffers and close. All best effort: teardown
        // must not panic.
        unsafe {
            libc::ioctl(self.fd, VIDIOC_STREAMOFF, &mut typ);
            for (map, len) in &self.buffers {
                libc::munmap(*map, *len);
            }
            libc::close(self.fd);
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for Camera {
    fn drop(&mut self) {
        use windows::Win32::Media::MediaFoundation::MFShutdown;
        // Stop the callback first, then shut the source down
        // (which ends async delivery), then MF and COM. All best
        // effort: teardown must not panic.
        if let Ok(mut slot) = self.win.shared.slot.lock() {
            slot.closed = true;
        }
        self.win.shared.ready.notify_all();
        if let Some(source) = &self.win.source {
            // SAFETY: the source is owned by this camera and is
            // not used after this call.
            unsafe {
                let _ = source.Shutdown();
            }
        }
        self.win.reader = None;
        self.win.source = None;
        self.win.callback = None;
        if self.win.mf_started {
            // SAFETY: pairs with the MFStartup in open_first,
            // which ran on this same thread (the camera never
            // leaves its capture thread).
            unsafe {
                let _ = MFShutdown();
            }
        }
        if self.win.com_initialized {
            // SAFETY: pairs with the CoInitializeEx in open_first,
            // on this same thread.
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(all(test, not(target_os = "windows")))]
mod tests {
    use super::*;

    /// The hand-written ABI structs must match the kernel's
    /// sizes exactly: an ioctl number encodes its struct size,
    /// so a drift here would fail silently at runtime instead.
    /// (Cross-checked against <linux/videodev2.h>: format 208,
    /// requestbuffers 20, buffer 88.)
    #[test]
    fn v4l2_struct_layouts_match_the_kernel_abi() {
        assert_eq!(std::mem::size_of::<V4l2Format>(), 208);
        assert_eq!(std::mem::offset_of!(V4l2Format, width), 8);
        assert_eq!(std::mem::offset_of!(V4l2Format, pixelformat), 16);
        assert_eq!(std::mem::offset_of!(V4l2Format, sizeimage), 28);
        assert_eq!(std::mem::size_of::<V4l2RequestBuffers>(), 20);
        assert_eq!(std::mem::size_of::<V4l2Buffer>(), 88);
        assert_eq!(std::mem::offset_of!(V4l2Buffer, bytesused), 8);
        assert_eq!(std::mem::offset_of!(V4l2Buffer, memory), 60);
        assert_eq!(std::mem::offset_of!(V4l2Buffer, m_offset), 64);
        assert_eq!(std::mem::offset_of!(V4l2Buffer, length), 72);
    }
}

#[cfg(all(test, target_os = "windows"))]
mod windows_tests {
    use super::*;

    /// An empty enumeration must answer with the no-camera
    /// sentence, never panic and never block. The device list is
    /// injected, so the test says the same thing on a host with
    /// a camera attached as on one without; the earlier form
    /// called the real open_first and failed on any
    /// camera-equipped CI host.
    #[test]
    fn open_with_an_empty_device_list_reports_no_camera() {
        use windows::Win32::Media::MediaFoundation::{MFStartup, MFSTARTUP_NOSOCKET, MF_VERSION};
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        // Start COM and MF exactly as open_first does, so the
        // teardown inside open_from_devices pairs with a real
        // startup on this thread.
        // SAFETY: plain COM/MF process initialization on the
        // calling (test) thread; open_from_devices undoes it.
        let com_initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        // SAFETY: as above.
        let mf_started = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }.is_ok();
        assert!(mf_started, "MFStartup must succeed for the teardown to pair");
        match Camera::open_from_devices(Vec::new(), 640, 480, com_initialized) {
            Ok(_) => panic!("an empty device list must not open a camera"),
            Err(error) => assert_eq!(error, "No camera found on this machine."),
        }
    }
}

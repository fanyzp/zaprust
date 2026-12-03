//! The macOS camera backend: direct AVFoundation through
//! the objc2 family, behind the crate's unchanged public
//! contract (see lib.rs). The output pixel format is
//! pinned to yuvs (YUYV byte order) through
//! AVCaptureVideoDataOutput's video settings, so the bytes
//! behind Frame::data() are YUYV by construction, which is
//! what the contract and the callvideo consumer require.
//! The delegate verifies the fourcc on every frame anyway:
//! a device that ignores the pin must not smuggle another
//! format into a YUYV-labeled frame.
//!
//! Permission (TCC) note: this module only reads and
//! reacts to authorization status. The prompt itself
//! belongs to the app bundle: NSCameraUsageDescription in
//! Info.plist is the macOS packaging item's deliverable.
//! Run unbundled, the status reads Denied with no prompt
//! ever shown, and open_first returns the not-allowed
//! sentence instead of hanging or panicking.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use objc2_core_video::kCVPixelFormatType_422YpCbCr8_yuvs;

// ----------------------------------------------------------------
// Shared frame slot: the delegate (AVFoundation's callback
// queue) writes, next_frame (the capture thread) reads.
// Latest frame wins: a slow consumer skips frames instead
// of building latency, and the output is configured to
// discard late frames at the source for the same reason.

struct FrameSlot {
    /// The newest complete frame's YUYV bytes, stride
    /// padding already stripped by the delegate's copy.
    bytes: Vec<u8>,
    /// Bumped on every stored frame; next_frame waits for
    /// a sequence newer than the last one it handed out.
    sequence: u64,
    /// A capture error was reported (device disconnected,
    /// session error): next_frame answers Failed.
    failed: bool,
}

struct Shared {
    slot: Mutex<FrameSlot>,
    ready: Condvar,
    /// The negotiated frame dimensions, recorded by
    /// open_first once the device format is chosen (the
    /// delegate is created before that choice, so the
    /// dimensions arrive through here). The delegate
    /// drops any delivered frame whose buffer does not
    /// match them exactly: the session preset is never
    /// set, so a device that delivers a different size
    /// than the active format reports must not have its
    /// bytes handed out under the negotiated shape.
    expected_width: std::sync::atomic::AtomicU32,
    expected_height: std::sync::atomic::AtomicU32,
}

impl Shared {
    fn new() -> Self {
        Self {
            slot: Mutex::new(FrameSlot { bytes: Vec::new(), sequence: 0, failed: false }),
            ready: Condvar::new(),
            expected_width: std::sync::atomic::AtomicU32::new(0),
            expected_height: std::sync::atomic::AtomicU32::new(0),
        }
    }

    /// Records the negotiated dimensions the delegate
    /// must see on every delivered frame, and drops any
    /// frame stored before the record (the startup window
    /// between startRunning and this call): such a frame
    /// was never checked against the negotiated shape, so
    /// it must not be handed out under it.
    fn set_expected(&self, width: u32, height: u32) {
        use std::sync::atomic::Ordering;
        self.expected_width.store(width, Ordering::Relaxed);
        self.expected_height.store(height, Ordering::Relaxed);
        let mut slot = self.slot.lock().unwrap_or_else(|poison| poison.into_inner());
        slot.bytes.clear();
        slot.sequence = 0;
    }

    /// The negotiated dimensions, or (0, 0) before
    /// open_first records them. The delegate drops every
    /// frame while the record is still (0, 0): a frame
    /// delivered in the startup window was never checked
    /// against any shape, so it must not be handed out
    /// under one.
    fn expected(&self) -> (u32, u32) {
        use std::sync::atomic::Ordering;
        (self.expected_width.load(Ordering::Relaxed), self.expected_height.load(Ordering::Relaxed))
    }

    /// Stores one frame. Called from the delegate only.
    fn store(&self, bytes: Vec<u8>) {
        let mut slot = self.slot.lock().unwrap_or_else(|poison| poison.into_inner());
        slot.bytes = bytes;
        slot.sequence += 1;
        drop(slot);
        self.ready.notify_all();
    }

    /// Records a fatal capture error, which next_frame
    /// then answers with Failed. Called by the session
    /// runtime-error observer open_first registers (see
    /// observe_session_errors): a dead capture session
    /// must surface as Failed, not as an endless wait for
    /// frames that will never come.
    fn fail(&self) {
        let mut slot = self.slot.lock().unwrap_or_else(|poison| poison.into_inner());
        slot.failed = true;
        drop(slot);
        self.ready.notify_all();
    }
}

// ----------------------------------------------------------------
// The sample buffer delegate. AVFoundation calls it on a
// serial dispatch queue we supply; it must be fast and
// must never panic: lock the pixel buffer, copy the rows
// out (honoring bytesPerRow, which may pad past
// width * 2), unlock, store. Any shape it does not
// recognize is dropped, not guessed at: bytes labeled
// YUYV in this crate are YUYV or they do not ship.

mod delegate {
    use super::Shared;
    use objc2::rc::Retained;
    use objc2::runtime::NSObjectProtocol;
    use objc2::{define_class, msg_send, AllocAnyThread, DeclaredClass};
    use objc2_av_foundation::{
        AVCaptureConnection, AVCaptureOutput, AVCaptureVideoDataOutputSampleBufferDelegate,
    };
    use objc2_core_media::CMSampleBuffer;
    use objc2_core_video::{
        kCVPixelFormatType_422YpCbCr8_yuvs, CVPixelBuffer, CVPixelBufferGetBaseAddress,
        CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType,
        CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
        CVPixelBufferUnlockBaseAddress,
    };
    use objc2_foundation::NSObject;
    use std::sync::Arc;

    pub(super) struct State {
        pub(super) shared: Arc<Shared>,
    }

    define_class!(
        // The delegate is created and used from the
        // capture setup thread and AVFoundation's queue;
        // it holds only the Arc slot.
        #[unsafe(super(NSObject))]
        #[name = "WhatsHeavenCameraDelegate"]
        #[ivars = State]
        pub(super) struct CameraDelegate;

        unsafe impl NSObjectProtocol for CameraDelegate {}

        unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for CameraDelegate {
            #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
            #[allow(non_snake_case)]
            fn captureOutput_didOutputSampleBuffer_fromConnection(
                &self,
                _output: &AVCaptureOutput,
                sample_buffer: &CMSampleBuffer,
                _connection: &AVCaptureConnection,
            ) {
                // Never panic across this boundary: any
                // failure just drops the frame.
                // SAFETY: the returned image buffer of a
                // video sample buffer is a CVPixelBuffer;
                // the cast is the CoreVideo type hierarchy
                // (a CVPixelBuffer is a CVImageBuffer), and
                // the reference lives only for this call.
                let Some(image_buf) = (unsafe { sample_buffer.image_buffer() }) else {
                    return;
                };
                let image: &CVPixelBuffer =
                    unsafe { &*std::ptr::from_ref(&*image_buf).cast::<CVPixelBuffer>() };
                // The output settings pin yuvs; verify
                // anyway, because a device that ignores
                // the pin must not smuggle another format
                // into a YUYV-labeled frame.
                if CVPixelBufferGetPixelFormatType(image) != kCVPixelFormatType_422YpCbCr8_yuvs {
                    return;
                }
                // The delivered size must be the reported
                // (negotiated) size: the bytes are handed
                // out under the Camera's width and height,
                // so a buffer of any other shape is dropped,
                // never reinterpreted at the wrong stride.
                let (want_w, want_h) = self.ivars().shared.expected();
                if want_w == 0
                    || want_h == 0
                    || CVPixelBufferGetWidth(image) != want_w as usize
                    || CVPixelBufferGetHeight(image) != want_h as usize
                {
                    return;
                }
                if let Some(bytes) = copy_yuvs_rows(image) {
                    self.ivars().shared.store(bytes);
                }
            }

            #[unsafe(method(captureOutput:didDropSampleBuffer:fromConnection:))]
            #[allow(non_snake_case)]
            fn captureOutput_didDropSampleBuffer_fromConnection(
                &self,
                _output: &AVCaptureOutput,
                _sample_buffer: &CMSampleBuffer,
                _connection: &AVCaptureConnection,
            ) {
                // A dropped frame is not an error: the
                // next one is already coming. Nothing to
                // record.
            }
        }
    );

    /// Copies one yuvs pixel buffer's rows into an owned
    /// Vec, stripping any stride padding. Returns None on
    /// any shape this backend does not recognize.
    fn copy_yuvs_rows(image: &CVPixelBuffer) -> Option<Vec<u8>> {
        let width = CVPixelBufferGetWidth(image);
        let height = CVPixelBufferGetHeight(image);
        let row_bytes = width.checked_mul(2)?;
        let expected = row_bytes.checked_mul(height)?;
        if expected == 0 {
            return None;
        }
        // SAFETY: lock/unlock bracket every read of the
        // base address; the copy completes before the
        // unlock, and no reference to the buffer's memory
        // outlives it.
        unsafe {
            if CVPixelBufferLockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly) != 0 {
                return None;
            }
            let base = CVPixelBufferGetBaseAddress(image);
            let stride = CVPixelBufferGetBytesPerRow(image);
            let copied = if base.is_null() || stride < row_bytes {
                None
            } else if stride == row_bytes {
                Some(std::slice::from_raw_parts(base.cast::<u8>(), expected).to_vec())
            } else {
                let mut out = Vec::with_capacity(expected);
                for row in 0..height {
                    let start = base.cast::<u8>().add(row * stride);
                    out.extend_from_slice(std::slice::from_raw_parts(start, row_bytes));
                }
                Some(out)
            };
            CVPixelBufferUnlockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly);
            copied
        }
    }

    impl CameraDelegate {
        pub(super) fn new(shared: Arc<Shared>) -> Retained<Self> {
            let this = Self::alloc().set_ivars(State { shared });
            // SAFETY: NSObject init on a freshly allocated
            // instance of our own class.
            unsafe { msg_send![super(this), init] }
        }
    }
}

// ----------------------------------------------------------------
// The backend: session ownership and the contract impl.

/// Everything the macOS Camera owns besides width and
/// height: the capture session, its input and output, the
/// delegate, and the frame slot shared with the delegate.
/// Field order is teardown order in spirit: Drop stops
/// the session and clears the delegate before the
/// retained objects go away.
pub(crate) struct Backend {
    session: objc2::rc::Retained<objc2_av_foundation::AVCaptureSession>,
    #[allow(dead_code)]
    input: objc2::rc::Retained<objc2_av_foundation::AVCaptureDeviceInput>,
    output: objc2::rc::Retained<objc2_av_foundation::AVCaptureVideoDataOutput>,
    #[allow(dead_code)]
    delegate: objc2::rc::Retained<delegate::CameraDelegate>,
    /// The session runtime-error observer's registration
    /// token: held for exactly the backend's lifetime,
    /// because dropping it unregisters the observer (and
    /// Drop also removes it explicitly, in case the
    /// center outlives us in a way the token would not
    /// cover).
    #[allow(dead_code)]
    error_observer: Option<
        objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>>,
    >,
    shared: Arc<Shared>,
    /// The sequence of the last frame next_frame handed
    /// out, so a frame is never delivered twice.
    handed_out: u64,
    /// The buffer next_frame currently lends out through
    /// Frame. next_frame fills it from the slot (one copy)
    /// and the returned Frame borrows it under the &mut
    /// borrow of the whole Camera, so nothing can replace
    /// it while a frame is alive; the delegate never
    /// touches it (it writes only the slot).
    current: Vec<u8>,
}

// SAFETY: same argument as the V4L2 Camera's Send impl.
// The session is configured and started/stopped only from
// the owning thread (&mut self methods and open/drop);
// the only cross-thread state is the Arc<Mutex> frame
// slot, which the delegate writes and next_frame reads.
unsafe impl Send for Backend {}

/// The existing contract sentences, reused so user-facing
/// wording stays identical across platforms, plus the one
/// new sentence TCC denial needs. See the design record.
const NO_CAMERA: &str = "No camera found on this machine.";
const WOULD_NOT_OPEN: &str = "The camera would not open, or its format is not supported.";
const NOT_ALLOWED: &str =
    "Camera access is not allowed. Allow WhatsHeaven in System Settings, under Privacy and Security, then Camera.";

/// How long open_first waits for the user to answer the
/// TCC prompt before giving up with WOULD_NOT_OPEN. The
/// wait must be bounded: a prompt nobody answers (or one
/// that can never appear, unbundled) must not hang the
/// call setup forever.
const PERMISSION_WAIT: Duration = Duration::from_secs(60);

impl crate::Camera {
    /// AVFoundation implementation: checks TCC
    /// authorization, picks the default video device,
    /// chooses the device format closest to the asked
    /// size, pins the output pixel format to yuvs (YUYV),
    /// and starts the session. Frames then arrive through
    /// the delegate into the shared slot.
    ///
    /// # Errors
    /// A user-readable sentence, per the crate contract:
    /// no device, permission denied, or the device would
    /// not open in a supported format.
    pub fn open_first(width: u32, height: u32) -> Result<Self, String> {
        use objc2_av_foundation::{
            AVCaptureDevice, AVCaptureDeviceInput, AVCaptureSession, AVCaptureVideoDataOutput,
            AVMediaTypeVideo,
        };

        ensure_authorized()?;

        // SAFETY (throughout open_first): every call is a
        // documented AVFoundation accessor on objects this
        // function retains; failures are checked and mapped
        // to the contract sentences, never unwrapped.
        let media = unsafe { AVMediaTypeVideo }.ok_or(NO_CAMERA)?;
        let device =
            unsafe { AVCaptureDevice::defaultDeviceWithMediaType(media) }.ok_or(NO_CAMERA)?;
        let input = unsafe { AVCaptureDeviceInput::deviceInputWithDevice_error(&device) }
            .map_err(|_| WOULD_NOT_OPEN.to_owned())?;
        let session = unsafe { AVCaptureSession::new() };
        let output = unsafe { AVCaptureVideoDataOutput::new() };
        unsafe {
            output.setVideoSettings(Some(&pixel_format_settings()));
            output.setAlwaysDiscardsLateVideoFrames(true);
        }

        let shared = Arc::new(Shared::new());
        let delegate_obj = delegate::CameraDelegate::new(shared.clone());
        let queue = dispatch2::DispatchQueue::new("whatsheaven.camera.capture", None);
        unsafe {
            output.setSampleBufferDelegate_queue(
                Some(objc2::runtime::ProtocolObject::from_ref(&*delegate_obj)),
                Some(&queue),
            );
        }

        // A capture session that dies (device unplugged,
        // media services reset) posts a runtime error
        // notification and then delivers nothing ever
        // again. Observe it and record the failure, so
        // next_frame answers Failed instead of timing out
        // forever on a dead session. Registered before the
        // session starts running, so a runtime error
        // during startup is not missed either; every early
        // return below removes it again.
        let error_observer = observe_session_errors(&session, &shared);

        let (negotiated_w, negotiated_h) =
            match start_session(&session, &device, &input, &output, width, height) {
                Ok(dimensions) => dimensions,
                Err(note) => {
                    remove_error_observer(&error_observer);
                    return Err(note);
                }
            };
        if negotiated_w == 0 || negotiated_h == 0 {
            unsafe {
                session.stopRunning();
            }
            remove_error_observer(&error_observer);
            return Err(WOULD_NOT_OPEN.to_owned());
        }
        // The delegate validates every delivered frame
        // against these dimensions. Recording also clears
        // the slot, so a frame delivered in the startup
        // window before this record cannot be handed out
        // under a shape it was never checked against.
        shared.set_expected(negotiated_w, negotiated_h);

        Ok(Self {
            width: negotiated_w,
            height: negotiated_h,
            backend: Backend {
                session,
                input,
                output,
                delegate: delegate_obj,
                error_observer,
                shared,
                handed_out: 0,
                current: Vec::new(),
            },
        })
    }

    /// Waits up to `timeout` for a frame newer than the
    /// last one handed out. The newest slot frame is
    /// copied into the backend's own buffer and lent out
    /// through Frame under the &mut borrow, so the
    /// consumer sees the same borrowed-bytes shape as the
    /// V4L2 path.
    pub fn next_frame(&mut self, timeout: Duration) -> crate::FrameOutcome<'_> {
        let shared = self.backend.shared.clone();
        let deadline = std::time::Instant::now() + timeout;
        let mut slot = shared.slot.lock().unwrap_or_else(|poison| poison.into_inner());
        loop {
            if slot.failed {
                return crate::FrameOutcome::Failed;
            }
            if slot.sequence > self.backend.handed_out && !slot.bytes.is_empty() {
                self.backend.handed_out = slot.sequence;
                self.backend.current.clone_from(&slot.bytes);
                drop(slot);
                // SAFETY: the slice is built from the raw
                // pointer for the same reason as the V4L2
                // path: Frame also carries the &mut borrow
                // of the camera. The buffer it points into
                // is only ever replaced by next_frame,
                // which cannot run while this Frame (and
                // its &mut borrow) is alive, and the
                // delegate writes only the slot, never this
                // buffer.
                let data: &[u8] = unsafe {
                    std::slice::from_raw_parts(
                        self.backend.current.as_ptr(),
                        self.backend.current.len(),
                    )
                };
                return crate::FrameOutcome::Frame(crate::Frame { camera: self, index: 0, data });
            }
            let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) else {
                return crate::FrameOutcome::Timeout;
            };
            let (guard, _) = shared
                .ready
                .wait_timeout(slot, remaining)
                .unwrap_or_else(|poison| poison.into_inner());
            slot = guard;
        }
    }

    /// There is no driver buffer to requeue on macOS: the
    /// delegate already copied the pixels out. Present so
    /// Frame's Drop has the same call to make on every
    /// platform.
    pub(crate) fn queue(&self, _index: u32) -> Result<(), ()> {
        Ok(())
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // Best effort, in the only safe order: stop the
        // session, remove the error observer so no late
        // notification can touch the slot, then detach the
        // delegate so no callback can arrive while the
        // rest tears down. Teardown must not panic.
        unsafe {
            if self.session.isRunning() {
                self.session.stopRunning();
            }
            remove_error_observer(&self.error_observer);
            self.output.setSampleBufferDelegate_queue(None, None);
        }
    }
}

/// Removes a session error observer registration, if
/// one exists. Used by open_first's early returns and
/// by the backend's Drop: a block observer stays
/// registered until it is removed, and a registration
/// that outlives its backend would keep firing into a
/// slot nobody reads.
fn remove_error_observer(
    observer: &Option<
        objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>>,
    >,
) {
    if let Some(observer) = observer {
        // SAFETY: the token is a live registration this
        // module created; removing it is the documented
        // counterpart of the registration call.
        unsafe {
            objc2_foundation::NSNotificationCenter::defaultCenter()
                .removeObserver(observer.as_ref());
        }
    }
}

/// Registers the session runtime-error observer: any
/// AVCaptureSessionRuntimeErrorNotification for this
/// session records the failure on the shared slot.
/// Returns the registration token the backend must hold
/// for its lifetime, or None when registration itself
/// fails (capture then degrades to the pre-observer
/// behavior: frames simply stop, and next_frame times
/// out; open must not fail over an observer).
fn observe_session_errors(
    session: &objc2_av_foundation::AVCaptureSession,
    shared: &Arc<Shared>,
) -> Option<objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>>>
{
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSNotification, NSNotificationCenter};

    let shared = shared.clone();
    let block = block2::RcBlock::new(move |_notification: std::ptr::NonNull<NSNotification>| {
        shared.fail();
    });
    // SAFETY: the notification name is AVFoundation's
    // published constant; the observed object is the
    // session this backend owns; the block captures only
    // the Arc slot, which the observer token's lifetime
    // (held by the backend) bounds in practice because
    // Drop removes the observer before the slot's owner
    // goes away.
    unsafe {
        let name = objc2_av_foundation::AVCaptureSessionRuntimeErrorNotification;
        let object: &AnyObject = session.as_ref();
        Some(NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(name),
            Some(object),
            None,
            &block,
        ))
    }
}

/// Configures the session (input, output, closest
/// format), starts it running, and returns the
/// negotiated dimensions read from the running session:
/// macOS may adjust the active format during commit or
/// startup, and the shape the Camera reports (and the
/// delegate validates against) must be the final one,
/// not the pre-commit selection.
fn start_session(
    session: &objc2_av_foundation::AVCaptureSession,
    device: &objc2_av_foundation::AVCaptureDevice,
    input: &objc2_av_foundation::AVCaptureDeviceInput,
    output: &objc2_av_foundation::AVCaptureVideoDataOutput,
    width: u32,
    height: u32,
) -> Result<(u32, u32), String> {
    // SAFETY: documented AVFoundation accessors on
    // objects the caller retains; failures are checked
    // and mapped to the contract sentences.
    unsafe {
        session.beginConfiguration();
        if !session.canAddInput(input) || !session.canAddOutput(output) {
            session.commitConfiguration();
            return Err(WOULD_NOT_OPEN.to_owned());
        }
        session.addInput(input);
        session.addOutput(output);
        // Choose the device format closest to the asked
        // size before committing, so the output dimensions
        // land near the request the way the V4L2 driver's
        // S_FMT negotiation does.
        select_closest_format(device, width, height);
        session.commitConfiguration();
        session.startRunning();
        if !session.isRunning() {
            return Err(WOULD_NOT_OPEN.to_owned());
        }
        Ok(active_format_dimensions(device))
    }
}

/// TCC authorization, mapped onto the contract sentences.
/// Authorized proceeds; Denied and Restricted fail at
/// once with NOT_ALLOWED (no prompt is possible or
/// permitted in those states); NotDetermined requests
/// access and waits, bounded by PERMISSION_WAIT, for the
/// user's answer.
fn ensure_authorized() -> Result<(), String> {
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeVideo};

    let media = unsafe { AVMediaTypeVideo }.ok_or(NO_CAMERA)?;
    let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(media) };
    match status {
        AVAuthorizationStatus::Authorized => Ok(()),
        AVAuthorizationStatus::Denied | AVAuthorizationStatus::Restricted => {
            Err(NOT_ALLOWED.to_owned())
        }
        AVAuthorizationStatus::NotDetermined => {
            let (tx, rx) = std::sync::mpsc::channel::<bool>();
            let block = block2::RcBlock::new(move |granted: objc2::runtime::Bool| {
                let _ = tx.send(granted.as_bool());
            });
            unsafe {
                AVCaptureDevice::requestAccessForMediaType_completionHandler(media, &block);
            }
            match rx.recv_timeout(PERMISSION_WAIT) {
                Ok(true) => Ok(()),
                Ok(false) => Err(NOT_ALLOWED.to_owned()),
                // No answer (including the unbundled case,
                // where no prompt can appear): fail with
                // the generic sentence rather than hang.
                Err(_) => Err(WOULD_NOT_OPEN.to_owned()),
            }
        }
        _ => Err(WOULD_NOT_OPEN.to_owned()),
    }
}

/// Builds the videoSettings dictionary pinning the yuvs
/// pixel format: { kCVPixelBufferPixelFormatTypeKey:
/// 0x79757673 }. The key is the CFString constant's string
/// value ("PixelFormatType"), toll-free bridged to
/// NSString, so an NSString key is the same dictionary
/// key AVFoundation looks up.
fn pixel_format_settings() -> objc2::rc::Retained<
    objc2_foundation::NSDictionary<objc2_foundation::NSString, objc2::runtime::AnyObject>,
> {
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSDictionary, NSNumber, NSString};

    let key = NSString::from_str("PixelFormatType");
    let value = NSNumber::new_u32(kCVPixelFormatType_422YpCbCr8_yuvs);
    let value_obj: &AnyObject = &value;
    NSDictionary::from_slices(&[&*key], &[value_obj])
}

/// Sets the device's active format to the one whose
/// dimensions are closest (by area difference, then by
/// dimension difference) to the asked size, under the
/// device's configuration lock. Failure leaves the
/// device's own default format in place, which is still a
/// supported format: not an error.
fn select_closest_format(device: &objc2_av_foundation::AVCaptureDevice, want_w: u32, want_h: u32) {
    use objc2_core_media::CMVideoFormatDescriptionGetDimensions;

    // SAFETY: documented accessors on the retained
    // device; a failed lock or an empty format list just
    // leaves the default format in place.
    unsafe {
        if device.lockForConfiguration().is_err() {
            return;
        }
        let formats = device.formats();
        let mut best: Option<objc2::rc::Retained<objc2_av_foundation::AVCaptureDeviceFormat>> =
            None;
        let mut best_score: Option<(i64, i64)> = None;
        for format in formats.iter() {
            let dims = CMVideoFormatDescriptionGetDimensions(&format.formatDescription());
            if dims.width <= 0 || dims.height <= 0 {
                continue;
            }
            let area_diff = (i64::from(dims.width) * i64::from(dims.height)
                - i64::from(want_w) * i64::from(want_h))
            .abs();
            let dim_diff = (i64::from(dims.width) - i64::from(want_w)).abs()
                + (i64::from(dims.height) - i64::from(want_h)).abs();
            let score = (area_diff, dim_diff);
            if best_score.is_none_or(|current| score < current) {
                best_score = Some(score);
                best = Some(format);
            }
        }
        if let Some(format) = best {
            device.setActiveFormat(&format);
        }
        device.unlockForConfiguration();
    }
}

/// The active format's (width, height). (0, 0) when the
/// format cannot be read; open_first maps that to
/// WOULD_NOT_OPEN.
fn active_format_dimensions(device: &objc2_av_foundation::AVCaptureDevice) -> (u32, u32) {
    use objc2_core_media::CMVideoFormatDescriptionGetDimensions;

    // SAFETY: documented accessors on the retained device.
    let dims = unsafe {
        CMVideoFormatDescriptionGetDimensions(&device.activeFormat().formatDescription())
    };
    if dims.width <= 0 || dims.height <= 0 {
        return (0, 0);
    }
    (dims.width as u32, dims.height as u32)
}

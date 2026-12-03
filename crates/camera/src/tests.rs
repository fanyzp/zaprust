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

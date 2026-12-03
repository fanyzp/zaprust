    use super::*;

    /// An empty enumeration must answer with the no-camera
    /// sentence, never panic and never block. The list is
    /// injected, so the test holds on camera-equipped hosts
    /// too, unlike the earlier real-open_first form.
    #[test]
    fn open_with_an_empty_device_list_reports_no_camera() {
        use windows::Win32::Media::MediaFoundation::{MFStartup, MFSTARTUP_NOSOCKET, MF_VERSION};
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        // Start COM and MF as open_first does, so the teardown
        // in open_from_devices pairs with a real startup.
        // SAFETY: plain COM/MF initialization on this thread;
        // open_from_devices undoes it.
        let com_initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let mf_started = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }.is_ok();
        assert!(mf_started, "MFStartup must succeed for the teardown to pair");
        match Camera::open_from_devices(Vec::new(), 640, 480, com_initialized) {
            Ok(_) => panic!("an empty device list must not open a camera"),
            Err(error) => assert_eq!(error, "No camera found on this machine."),
        }
    }

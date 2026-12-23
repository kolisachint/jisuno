//! Permission checks, prompts, and System Settings deep links (macOS).
//!
//! Jisuno needs two permissions: Microphone (record only while the hold key is
//! down) and Accessibility (see the hold key and insert text). The key tap is
//! an active tap, which Accessibility covers, so Input Monitoring is never
//! asked for. Nothing here asks by itself: the `request_*` calls run only from
//! a button that names the permission (`docs/design/app-ui.md` §6).
//!
//! Linux has no such permissions, so every check there says Granted. What
//! Linux needs instead is the key and the text tools: see
//! [`text_tools_present`] and `hyprctl::binds_send_dictation`.

/// The state of one permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionState {
    Granted,
    Denied,
    /// Never asked, or the system could not tell (treated as not granted).
    NotDetermined,
}

/// Which System Settings pane to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Microphone,
    Accessibility,
}

/// Deep-link URL for `pane` (`app-ui.md` §6). Pure: unit-tested on all OSes.
pub fn settings_url(pane: Pane) -> &'static str {
    match pane {
        Pane::Microphone => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
        }
        Pane::Accessibility => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        }
    }
}

/// Open the System Settings pane for `pane` so the user can grant it.
pub fn open_settings_pane(pane: Pane) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("open")
            .arg(settings_url(pane))
            .status()
            .map_err(|e| anyhow::anyhow!("opening System Settings failed: {e:#}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(anyhow::anyhow!("opening System Settings failed: {status}"))
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pane;
        Err(anyhow::anyhow!("System Settings panes are macOS only"))
    }
}

/// Microphone record permission (`AVCaptureDevice audio`).
pub fn microphone() -> PermissionState {
    #[cfg(target_os = "macos")]
    {
        macos::microphone_state()
    }
    #[cfg(not(target_os = "macos"))]
    {
        PermissionState::Granted
    }
}

/// Show the microphone prompt if never asked, then report the outcome.
/// Blocks until the user answers; returns the fresh state.
pub fn request_microphone() -> anyhow::Result<PermissionState> {
    #[cfg(target_os = "macos")]
    {
        macos::request_microphone()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(PermissionState::Granted)
    }
}

/// Accessibility trust (`AXIsProcessTrusted`).
pub fn accessibility() -> PermissionState {
    #[cfg(target_os = "macos")]
    {
        if macos::ax_trusted(false) {
            PermissionState::Granted
        } else {
            // macOS does not say whether it was never asked or refused.
            PermissionState::Denied
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        PermissionState::Granted
    }
}

/// Show the Accessibility prompt (System Settings) if not trusted. Returns
/// whether the process is trusted now: false until the user turns the switch
/// on, so re-check with [`accessibility`].
pub fn request_accessibility() -> anyhow::Result<bool> {
    #[cfg(target_os = "macos")]
    {
        Ok(macos::ax_trusted(true))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(true)
    }
}

/// Clear this app's own old Accessibility entry. An update without a stable
/// signature leaves an entry whose switch reads "on" and does nothing; macOS
/// adds a working one after the next [`request_accessibility`].
pub fn reset_accessibility(bundle_id: &str) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("tccutil")
            .args(["reset", "Accessibility", bundle_id])
            .stdout(std::process::Stdio::null())
            .status()
            .map_err(|e| anyhow::anyhow!("tccutil failed: {e:#}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(anyhow::anyhow!("tccutil failed: {status}"))
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = bundle_id;
        Ok(())
    }
}

/// Linux: a tool that can type into other windows (`wtype`, or `ydotool`) is
/// on `PATH`. True off Linux.
pub fn text_tools_present() -> bool {
    #[cfg(target_os = "linux")]
    {
        crate::hyprctl::on_path("wtype") || crate::hyprctl::on_path("ydotool")
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::sync::mpsc;

    use anyhow::Context;
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
        static kAXTrustedCheckOptionPrompt: *const c_void;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFBooleanTrue: *const c_void;
        // Addresses only; the structs are never read from Rust.
        static kCFTypeDictionaryKeyCallBacks: u8;
        static kCFTypeDictionaryValueCallBacks: u8;
        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *mut c_void;
        fn CFRelease(cf: *const c_void);
    }

    /// `prompt`: show the System Settings dialog when not trusted.
    pub(super) fn ax_trusted(prompt: bool) -> bool {
        if !prompt {
            // SAFETY: pure query.
            return unsafe { AXIsProcessTrusted() };
        }
        // SAFETY: one documented key/value pair under the default callbacks;
        // the dictionary is released after the call.
        unsafe {
            let keys = [kAXTrustedCheckOptionPrompt];
            let values = [kCFBooleanTrue];
            let options = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                &kCFTypeDictionaryKeyCallBacks as *const u8 as *const c_void,
                &kCFTypeDictionaryValueCallBacks as *const u8 as *const c_void,
            );
            if options.is_null() {
                return AXIsProcessTrusted();
            }
            let trusted = AXIsProcessTrustedWithOptions(options);
            CFRelease(options);
            trusted
        }
    }

    fn audio_media_type() -> anyhow::Result<&'static objc2_av_foundation::AVMediaType> {
        // SAFETY: reading a framework-provided constant.
        unsafe { AVMediaTypeAudio }.context("AVMediaTypeAudio is missing")
    }

    pub(super) fn microphone_state() -> super::PermissionState {
        use super::PermissionState;
        let Ok(media) = audio_media_type() else {
            return PermissionState::NotDetermined;
        };
        // SAFETY: media is a valid AVMediaType; the call is a pure query.
        match unsafe { AVCaptureDevice::authorizationStatusForMediaType(media) } {
            AVAuthorizationStatus::Authorized => PermissionState::Granted,
            AVAuthorizationStatus::NotDetermined => PermissionState::NotDetermined,
            _ => PermissionState::Denied, // Restricted and Denied alike.
        }
    }

    pub(super) fn request_microphone() -> anyhow::Result<super::PermissionState> {
        let media = audio_media_type()?;
        let (tx, rx) = mpsc::channel();
        let handler = block2::RcBlock::new(move |granted: objc2::runtime::Bool| {
            let _ = tx.send(granted.as_bool());
        });
        // SAFETY: AVFoundation copies the block; the completion runs on an
        // arbitrary queue and only touches the channel.
        unsafe {
            AVCaptureDevice::requestAccessForMediaType_completionHandler(media, &handler);
        }
        let granted = rx
            .recv()
            .map_err(|_| anyhow::anyhow!("microphone prompt answered after receiver was gone"))?;
        Ok(if granted {
            super::PermissionState::Granted
        } else {
            super::PermissionState::Denied
        })
    }

    use std::ffi::c_void;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_urls_match_app_ui_spec() {
        assert_eq!(
            settings_url(Pane::Microphone),
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
        );
        assert_eq!(
            settings_url(Pane::Accessibility),
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn only_macos_has_these_permissions() {
        assert_eq!(microphone(), PermissionState::Granted);
        assert_eq!(accessibility(), PermissionState::Granted);
        assert!(open_settings_pane(Pane::Accessibility).is_err());
    }
}

//! The Notifications settings page: in-app alert switches.

use super::*;

impl App {
    pub(crate) fn page_notifications(&mut self, ui: &mut egui::Ui, t: core::theme::Tokens) {
        page_header(ui, &crate::i18n::t("settings.notifications"));
        group_label(ui, t, &crate::i18n::t("notifications.alerts"));
        settings_card(ui, t, |ui| {
            let mut v = self.settings.notify_messages;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "notifications.messages",
                t,
                "Message notifications",
                "",
                &mut v,
            );
            self.settings.notify_messages = v;
            divider(ui, t);
            let mut v = self.settings.notify_groups;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "notifications.groups",
                t,
                "Group notifications",
                "Including @mentions and replies",
                &mut v,
            );
            self.settings.notify_groups = v;
        });
        ui.add_space(SP_4);
        group_label(ui, t, &crate::i18n::t("notifications.sound_preview"));
        settings_card(ui, t, |ui| {
            let mut v = self.settings.notify_sound;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "notifications.sound",
                t,
                "Sound",
                "",
                &mut v,
            );
            self.settings.notify_sound = v;
            divider(ui, t);
            let mut v = self.settings.notify_preview;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "notifications.preview",
                t,
                "Show preview",
                "Message text inside the notification (less private)",
                &mut v,
            );
            self.settings.notify_preview = v;
        });
        // The row is rendered only where a tray backend exists
        // (Linux ksni, Windows and macOS tray-icon), so the
        // toggle can never look functional while doing nothing.
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        ui.add_space(SP_4);
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        settings_card(ui, t, |ui| {
            let mut v = self.services.tray_residence;
            switch_row_hl(
                ui,
                &mut self.settings.settings_highlight,
                self.settings.motion,
                "notifications.tray",
                t,
                &crate::i18n::t("notifications.tray"),
                &crate::i18n::t("notifications.tray_caption"),
                &mut v,
            );
            if v != self.services.tray_residence {
                self.services.tray_residence = v;
                let _ = self.persist_settings();
            }
        });
        autostart_card(self, ui, t);
        // (Persistence: toggles write through in the card above
        // via persist-on-change, see the snapshot below.)
        if self.settings.notify_snapshot
            != Some((
                self.settings.notify_messages,
                self.settings.notify_groups,
                self.settings.notify_sound,
                self.settings.notify_preview,
            ))
        {
            self.settings.notify_snapshot = Some((
                self.settings.notify_messages,
                self.settings.notify_groups,
                self.settings.notify_sound,
                self.settings.notify_preview,
            ));
            let _ = self.persist_settings();
        }
    }

    /// Applies an autostart flip: writes the OS entry first and
    /// persists the setting only on success, so the stored value
    /// never claims autostart is on when the OS entry was not
    /// written. A failed save rolls the OS entry back to the
    /// previous value and leaves the switch showing it: the
    /// stored value still says the previous value, so without
    /// the rollback the next launch would recreate the entry
    /// the user just turned off. If the rollback itself fails,
    /// the switch keeps the flipped value, which is the state
    /// the OS entry is actually in, and the notice says the
    /// entry could not be restored. On failure the error
    /// surfaces as a notice.
    pub(crate) fn apply_autostart(&mut self, v: bool) {
        let previous = self.services.autostart;
        if let Err(error) = crate::autostart::sync_autostart(v) {
            self.shell.notice = Some(Notice::error(format!(
                "Could not change the start at login setting: {error}"
            )));
            return;
        }
        self.services.autostart = v;
        if let Err(error) = self.persist_settings() {
            // The save failed, so the stored value still says
            // `previous`: roll the OS entry back to match.
            match crate::autostart::sync_autostart(previous) {
                Ok(()) => {
                    self.services.autostart = previous;
                    self.shell.notice = Some(Notice::error(format!(
                        "Could not save the start at login setting: {error}"
                    )));
                }
                Err(rollback_error) => {
                    // The OS entry still holds the flipped
                    // value: the switch keeps showing it, and
                    // the notice reports both failures instead
                    // of claiming the restore landed.
                    self.shell.notice = Some(Notice::error(format!(
                        "Could not save the start at login setting: {error}; \
                         the start at login entry could not be restored: {rollback_error}"
                    )));
                }
            }
        }
    }
}

/// The start-at-login card, beside the tray card above. A flip
/// goes through [`App::apply_autostart`]: the switch keeps
/// showing the OS's actual state on failure, and the error
/// surfaces as a notice. A free function, not a method, so the
/// page function above stays inside its legacy size ceiling.
fn autostart_card(app: &mut App, ui: &mut egui::Ui, t: core::theme::Tokens) {
    ui.add_space(SP_4);
    settings_card(ui, t, |ui| {
        let mut v = app.services.autostart;
        switch_row_hl(
            ui,
            &mut app.settings.settings_highlight,
            app.settings.motion,
            "notifications.autostart",
            t,
            &crate::i18n::t("notifications.autostart"),
            &crate::i18n::t("notifications.autostart_caption"),
            &mut v,
        );
        if v != app.services.autostart {
            app.apply_autostart(v);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{App, Args};

    /// Restores an environment variable on drop, so a test that
    /// redirects a home directory cannot leak the redirection
    /// into another test on a panic.
    struct EnvGuard {
        key: &'static str,
        previous: Option<String>,
    }

    impl EnvGuard {
        fn set(key: &'static str, value: &str) -> Self {
            let previous = std::env::var(key).ok();
            std::env::set_var(key, value);
            Self { key, previous }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match &self.previous {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }

    /// Serializes the tests that redirect `XDG_CONFIG_HOME`:
    /// the variable is process-wide, so two tests pointing it
    /// at different homes (one of them also chmodding its
    /// autostart directory read-only) must not run at the same
    /// time, or one test's sync lands in the other's home.
    static AUTOSTART_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A flip whose save fails rolls the OS entry back: the
    /// switch stays off, the failure surfaces as a notice, and
    /// no autostart entry survives. The same flip with a working
    /// save turns the entry on and records it. Linux only: the
    /// entry path asserted here is the XDG `.desktop` file;
    /// macOS and Windows write their native login entry under
    /// the real home, which this test must not touch.
    #[cfg(target_os = "linux")]
    #[test]
    fn failed_save_rolls_the_autostart_flip_back() {
        let _env_lock = AUTOSTART_ENV_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        // The autostart entry lives under the XDG config home:
        // point it at a throwaway dir, never the real home.
        let config_home = std::env::temp_dir()
            .join(format!("whatsheaven-autostart-notifications-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&config_home);
        let _guard = EnvGuard::set("XDG_CONFIG_HOME", &config_home.to_string_lossy());
        // The settings save goes to the same throwaway home the
        // shell fixture uses, so every test's data-dir override
        // agrees on one path.
        let temp_home = std::env::temp_dir().join("whatsheaven-shell-test-home");
        let _ = std::fs::create_dir_all(&temp_home);
        backend::set_data_dir_override(Some(temp_home.clone()));
        let settings_path = temp_home.join("settings.json");
        let _ = std::fs::remove_file(&settings_path);
        let _ = std::fs::remove_dir_all(&settings_path);
        let mut app = App::new(Args::for_test(), &ctx);
        // Normalize the starting state: a settings document a
        // parallel test left behind could have seeded the switch
        // on, and this test owns the flip from off.
        app.services.autostart = false;
        let _ = crate::autostart::sync_autostart(false);
        let entry = config_home.join("autostart").join("whatsheaven.desktop");
        // Block the save: the flip must roll back. The data-dir
        // override is process-wide and last-wins, so a parallel
        // fixture can redirect the save into another home
        // mid-flip and the flip would land: a flip that lands
        // despite the block is undone and retried with the
        // override re-pinned, never trusted.
        std::fs::create_dir(&settings_path).expect("block settings.json with a directory");
        let mut held = false;
        for _ in 0..10 {
            backend::set_data_dir_override(Some(temp_home.clone()));
            app.apply_autostart(true);
            if !app.services.autostart {
                held = true;
                break;
            }
            let _ = crate::autostart::sync_autostart(false);
            app.services.autostart = false;
            app.shell.notice = None;
        }
        assert!(held, "the settings block held the save within ten tries");
        assert!(!app.services.autostart, "a failed save leaves the switch off");
        assert!(app.shell.notice.is_some(), "a failed save reports its error");
        assert!(!entry.exists(), "a failed save leaves no autostart entry behind");
        // Unblocked, the same flip lands on disk and in the OS.
        std::fs::remove_dir(&settings_path).expect("unblock settings.json");
        app.shell.notice = None;
        backend::set_data_dir_override(Some(temp_home.clone()));
        app.apply_autostart(true);
        assert!(app.services.autostart, "a saved flip turns the switch on");
        assert!(entry.exists(), "a saved flip writes the autostart entry");
        assert!(app.shell.notice.is_none(), "a saved flip reports no error");
        let _ = std::fs::remove_dir_all(&config_home);
        let _ = std::fs::remove_file(&settings_path);
    }

    /// A rollback that fails leaves the switch in step with the
    /// OS entry: the entry file already exists, the autostart
    /// directory is read-only, and the save is blocked. Writing
    /// the existing entry file needs no directory write, so the
    /// flip lands; removing it for the rollback does, so the
    /// rollback fails. The switch keeps the flipped value (the
    /// entry's real state), and the notice says the entry could
    /// not be restored. Linux only, for the same reason as the
    /// rollback test above.
    #[cfg(target_os = "linux")]
    #[test]
    fn failed_rollback_leaves_the_switch_with_the_os_entry() {
        use std::os::unix::fs::PermissionsExt;
        let _env_lock = AUTOSTART_ENV_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let config_home = std::env::temp_dir()
            .join(format!("whatsheaven-autostart-rollback-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&config_home);
        let _guard = EnvGuard::set("XDG_CONFIG_HOME", &config_home.to_string_lossy());
        let temp_home = std::env::temp_dir().join("whatsheaven-rollback-test-home");
        let _ = std::fs::create_dir_all(&temp_home);
        let settings_path = temp_home.join("settings.json");
        let _ = std::fs::remove_file(&settings_path);
        let _ = std::fs::remove_dir_all(&settings_path);
        let mut app = App::new(Args::for_test(), &ctx);
        let autostart_dir = config_home.join("autostart");
        let entry = autostart_dir.join("whatsheaven.desktop");
        std::fs::create_dir(&settings_path).expect("block settings.json with a directory");
        // The data-dir override is process-wide and last-wins,
        // so a try redirected by a parallel fixture is retried
        // with the override re-pinned, never trusted.
        let mut held = false;
        let mut notice_text = String::new();
        for _ in 0..10 {
            backend::set_data_dir_override(Some(temp_home.clone()));
            std::fs::create_dir_all(&autostart_dir).expect("autostart dir");
            std::fs::write(&entry, "stale entry").expect("seed a stale entry");
            std::fs::set_permissions(&autostart_dir, std::fs::Permissions::from_mode(0o555))
                .expect("make the autostart dir read-only");
            app.services.autostart = false;
            app.shell.notice = None;
            app.apply_autostart(true);
            std::fs::set_permissions(&autostart_dir, std::fs::Permissions::from_mode(0o755))
                .expect("restore the autostart dir");
            if app.services.autostart
                && entry.exists()
                && app
                    .shell
                    .notice
                    .as_ref()
                    .is_some_and(|notice| notice.text.contains("could not be restored"))
            {
                notice_text =
                    app.shell.notice.as_ref().map(|notice| notice.text.clone()).unwrap_or_default();
                held = true;
                break;
            }
        }
        assert!(held, "the rollback failure held within ten tries");
        assert!(app.services.autostart, "the switch matches the entry that is still there");
        assert!(entry.exists(), "the entry stays when the rollback fails");
        assert!(
            notice_text.contains("could not be restored"),
            "the notice reports the failed restore: {notice_text}"
        );
        let _ = std::fs::remove_dir_all(&config_home);
        let _ = std::fs::remove_dir_all(&settings_path);
        let _ = std::fs::remove_file(&settings_path);
    }

    /// A failed settings save returns its error at the shared
    /// boundary: callers that ignore the return still leave the
    /// logged diagnostic `persist_settings` emits, and the
    /// error itself is what the autostart rollback keys on.
    #[test]
    fn persist_settings_returns_the_save_error() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let temp_home = std::env::temp_dir().join("whatsheaven-persist-test-home");
        let _ = std::fs::create_dir_all(&temp_home);
        let settings_path = temp_home.join("settings.json");
        let _ = std::fs::remove_file(&settings_path);
        let _ = std::fs::remove_dir_all(&settings_path);
        let app = App::new(Args::for_test(), &ctx);
        std::fs::create_dir(&settings_path).expect("block settings.json with a directory");
        // The data-dir override is process-wide and last-wins:
        // a try whose save landed in another home is retried
        // with the override re-pinned, never trusted.
        let mut held = false;
        for _ in 0..10 {
            backend::set_data_dir_override(Some(temp_home.clone()));
            if app.persist_settings().is_err() {
                held = true;
                break;
            }
        }
        assert!(held, "the blocked save returned its error within ten tries");
        let _ = std::fs::remove_dir_all(&settings_path);
    }
}

//! Per-user autostart registration, reconciled with the stored
//! `autostart` setting (Settings > Notifications).
//!
//! One reconcile function, [`sync_autostart`], makes the OS state
//! match the setting on every platform:
//!
//! - Linux: an XDG autostart entry at
//!   `~/.config/autostart/whatsheaven.desktop`; presence is on,
//!   absence is off.
//! - Windows: the `WhatsHeaven` value under the per-user Run key,
//!   holding the quoted path of the running executable.
//! - macOS: a LaunchAgent plist at
//!   `~/Library/LaunchAgents/dev.rifan.whatsheaven.plist` with
//!   `RunAtLoad` set, labelled with the bundle id.
//!
//! The reconcile is compare-first (the `desktop_install` pattern):
//! a steady state costs one comparison, and a moved or updated
//! binary repairs its entry on the next launch because the entry
//! is keyed to `current_exe()`, never to a version. Disabling when
//! the entry is already absent is success, not an error.
//!
//! The Windows protocol self-registration lives with the deep
//! link handler itself (see `deep_link::sync_protocol_handler`).
//!
//! Failure contract: the startup reconcile is silent (desktop
//! integration must never block the app from starting, the
//! `desktop_install` rule); a settings toggle is user-initiated,
//! so there the caller surfaces an error and reverts.

/// The bundle id (packaging/macos/Info.plist). The macOS
/// LaunchAgent carries it as its `Label`, and the plist file is
/// named after it, the LaunchAgent convention.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const BUNDLE_ID: &str = "dev.rifan.whatsheaven";

/// The Windows Run value name. The installer script
/// (packaging/windows/whatsheaven.iss) removes a value with this
/// exact name on uninstall (`uninsdeletevalue`); the two must
/// never drift apart, and a test below pins the pair.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const RUN_VALUE_NAME: &str = "WhatsHeaven";

/// The Linux autostart entry text for `exec_path`, in the same
/// shape as the shipped desktop entry plus the GNOME autostart
/// flag. Pure, so tests assert on it without a home directory.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn linux_autostart_entry(exec_path: &std::path::Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=WhatsHeaven\n\
         Comment=A fast, native WhatsApp client\n\
         Exec={}\n\
         Icon=whatsheaven\n\
         Terminal=false\n\
         Categories=Network;InstantMessaging;Chat;\n\
         StartupWMClass=whatsheaven\n\
         X-GNOME-Autostart-enabled=true\n",
        desktop_entry_exec(exec_path)
    )
}

/// Encodes `exec_path` as the single argument of a desktop
/// entry `Exec` command, following the Desktop Entry
/// Specification's argument rules. A path with no reserved
/// characters passes through unchanged. A literal `%` is
/// doubled (field codes expand even inside one argument, so a
/// raw percent would be eaten or misread). A path carrying a
/// reserved character (a space above all: an unquoted space is
/// an argument separator, and the entry would launch nothing)
/// is wrapped in double quotes, with the four characters that
/// stay special inside quotes (`"`, `` ` ``, `$`, `\`)
/// backslash-escaped.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn desktop_entry_exec(exec_path: &std::path::Path) -> String {
    /// The specification's reserved characters: any of these
    /// in an argument forces quoting.
    const RESERVED: &[char] = &[
        ' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(',
        ')', '`',
    ];
    let escaped = exec_path.display().to_string().replace('%', "%%");
    if !escaped.chars().any(|c| RESERVED.contains(&c)) {
        return escaped;
    }
    let mut out = String::with_capacity(escaped.len() + 2);
    out.push('"');
    for c in escaped.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// Escapes the three characters a plist string cannot carry raw.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn plist_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The macOS LaunchAgent plist text for `exec_path`. Pure, so
/// tests assert on it without a home directory.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn macos_launch_agent_plist(exec_path: &std::path::Path) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \t<key>Label</key>\n\
         \t<string>{BUNDLE_ID}</string>\n\
         \t<key>ProgramArguments</key>\n\
         \t<array>\n\
         \t\t<string>{}</string>\n\
         \t</array>\n\
         \t<key>RunAtLoad</key>\n\
         \t<true/>\n\
         </dict>\n\
         </plist>\n",
        plist_escape(&exec_path.display().to_string())
    )
}

/// The Windows Run value for `exec_path`: the quoted absolute
/// path, no arguments. Quoting is mandatory even though the
/// install path has no spaces today; a portable copy can sit
/// under a path that does. Pure, so tests assert on it anywhere.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn windows_run_value(exec_path: &std::path::Path) -> String {
    format!("\"{}\"", exec_path.display())
}

/// Writes one file only when its content differs, so a steady
/// state costs one comparison per launch (the `desktop_install`
/// helper of the same name, kept local so this module stands
/// alone).
fn write_if_changed(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|cur| cur == bytes) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, bytes)
}

/// Removes a file, treating an already-absent file as success:
/// absence is the desired end state of disabling.
fn remove_if_present(path: &std::path::Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(target_os = "linux")]
fn linux_autostart_path() -> Option<std::path::PathBuf> {
    directories::BaseDirs::new()
        .map(|dirs| dirs.config_dir().join("autostart").join("whatsheaven.desktop"))
}

#[cfg(target_os = "macos")]
fn macos_launch_agent_path() -> Option<std::path::PathBuf> {
    directories::BaseDirs::new().map(|dirs| {
        dirs.home_dir().join("Library").join("LaunchAgents").join(format!("{BUNDLE_ID}.plist"))
    })
}

/// Makes the OS autostart state match `enabled` for the running
/// executable. Compare-first and idempotent; see the module docs
/// for the per-OS mechanisms and the failure contract.
pub(crate) fn sync_autostart(enabled: bool) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        let Some(path) = linux_autostart_path() else {
            return Ok(());
        };
        if enabled {
            let exec_path = std::env::current_exe()?;
            write_if_changed(&path, linux_autostart_entry(&exec_path).as_bytes())
        } else {
            remove_if_present(&path)
        }
    }
    #[cfg(target_os = "macos")]
    {
        let Some(path) = macos_launch_agent_path() else {
            return Ok(());
        };
        if enabled {
            let exec_path = std::env::current_exe()?;
            write_if_changed(&path, macos_launch_agent_plist(&exec_path).as_bytes())
        } else {
            remove_if_present(&path)
        }
    }
    #[cfg(windows)]
    {
        windows_sync_autostart(enabled)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = enabled;
        Ok(())
    }
}

#[cfg(windows)]
fn windows_sync_autostart(enabled: bool) -> std::io::Result<()> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let (run, _) = hkcu.create_subkey_with_flags(
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        KEY_READ | KEY_WRITE,
    )?;
    if enabled {
        let want = windows_run_value(&std::env::current_exe()?);
        let current: std::io::Result<String> = run.get_value(RUN_VALUE_NAME);
        if current.is_ok_and(|cur| cur == want) {
            return Ok(());
        }
        run.set_value(RUN_VALUE_NAME, &want)
    } else {
        match run.delete_value(RUN_VALUE_NAME) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
}

/// The stored `autostart` setting, read straight from the
/// settings document in the data dir. The startup reconcile runs
/// before the app state exists, so it reads the document itself;
/// a missing file, an unparseable document, or a missing key all
/// read as the default, off.
pub(crate) fn stored_autostart_enabled() -> bool {
    let path = backend::data_dir().join("settings.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    doc["autostart"].as_bool().unwrap_or(false)
}

/// The startup reconcile: makes the OS state match the stored
/// setting and refreshes the protocol registration. Silent on
/// every failure, by the module's failure contract.
pub(crate) fn reconcile_startup() {
    let _ = sync_autostart(stored_autostart_enabled());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn linux_entry_carries_exec_and_gnome_flag() {
        let entry = linux_autostart_entry(Path::new("/home/user/whatsheaven"));
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("Exec=/home/user/whatsheaven\n"));
        assert!(entry.contains("X-GNOME-Autostart-enabled=true\n"));
        assert!(entry.contains("StartupWMClass=whatsheaven\n"));
    }

    #[test]
    fn linux_entry_quotes_a_spaced_exec_path() {
        let entry = linux_autostart_entry(Path::new("/home/user/My Apps/whatsheaven"));
        assert!(
            entry.contains("Exec=\"/home/user/My Apps/whatsheaven\"\n"),
            "a spaced path is one quoted argument: {entry}"
        );
    }

    #[test]
    fn linux_entry_escapes_quote_and_dollar_inside_quotes() {
        let entry = linux_autostart_entry(Path::new("/home/user/a\"b$c/whatsheaven"));
        assert!(
            entry.contains("Exec=\"/home/user/a\\\"b\\$c/whatsheaven\"\n"),
            "quote and dollar are backslash-escaped inside the quotes: {entry}"
        );
    }

    #[test]
    fn linux_entry_doubles_a_literal_percent() {
        let entry = linux_autostart_entry(Path::new("/home/user/100%/whatsheaven"));
        assert!(
            entry.contains("Exec=/home/user/100%%/whatsheaven\n"),
            "a percent is doubled, never a field code: {entry}"
        );
    }

    #[test]
    fn macos_plist_carries_label_program_and_run_at_load() {
        let plist = macos_launch_agent_plist(Path::new(
            "/Applications/WhatsHeaven.app/Contents/MacOS/whatsheaven",
        ));
        assert!(plist.contains("<string>dev.rifan.whatsheaven</string>"));
        assert!(plist
            .contains("<string>/Applications/WhatsHeaven.app/Contents/MacOS/whatsheaven</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>\n\t<true/>"));
    }

    #[test]
    fn macos_plist_escapes_the_executable_path() {
        let plist = macos_launch_agent_plist(Path::new("/tmp/a&b/whatsheaven"));
        assert!(plist.contains("<string>/tmp/a&amp;b/whatsheaven</string>"));
    }

    #[test]
    fn windows_run_value_is_the_quoted_path() {
        assert_eq!(
            windows_run_value(Path::new(r"C:\Users\a b\WhatsHeaven\whatsheaven.exe")),
            "\"C:\\Users\\a b\\WhatsHeaven\\whatsheaven.exe\""
        );
    }

    /// The installer's uninstall cleanup names the Run value it
    /// deletes; if the app's constant and the .iss text ever
    /// drift apart, cleanup silently stops working.
    #[test]
    fn installer_removes_the_same_run_value_name() {
        let iss = include_str!("../../../packaging/windows/whatsheaven.iss");
        assert!(iss.contains(&format!("ValueName: \"{RUN_VALUE_NAME}\"")));
        assert!(iss.contains("uninsdeletevalue"));
    }

    /// The installer's scheme-key cleanup calls the documented
    /// Inno Setup 6 function: `RegDeleteKeyIncludingSubkeys` is
    /// the only key-deleting function the Pascal script support
    /// library provides, and ISCC rejects any other spelling as
    /// an unknown identifier, which breaks the installer build.
    #[test]
    fn installer_uses_the_documented_key_delete_function() {
        let iss = include_str!("../../../packaging/windows/whatsheaven.iss");
        assert!(iss.contains("RegDeleteKeyIncludingSubkeys(HKCU,"));
        assert!(!iss.contains("RegDeleteKeyIncluding(HKCU,"));
    }

    /// The installer's Run entry is cleanup-only: installation
    /// must not create or replace the value (autostart is
    /// default-off and only the app's own setting writes it),
    /// so the entry carries `ValueType: none`, no `ValueData`,
    /// and keeps `uninsdeletevalue` for uninstall cleanup.
    #[test]
    fn installer_run_entry_is_cleanup_only() {
        let iss = include_str!("../../../packaging/windows/whatsheaven.iss");
        let entry = iss
            .lines()
            .find(|line| line.contains("CurrentVersion\\Run") && line.contains("ValueName:"))
            .expect("the installer carries the Run entry");
        assert!(entry.contains("ValueType: none"), "cleanup-only entry: {entry}");
        assert!(!entry.contains("ValueData"), "no value is written: {entry}");
        assert!(entry.contains("uninsdeletevalue"), "uninstall still cleans up: {entry}");
    }

    #[test]
    fn write_if_changed_and_remove_if_present_round_trip() {
        let dir =
            std::env::temp_dir().join(format!("whatsheaven-autostart-test-{}", std::process::id()));
        let path = dir.join("nested/entry.desktop");
        write_if_changed(&path, b"one").expect("first write");
        write_if_changed(&path, b"one").expect("steady write is a no-op success");
        write_if_changed(&path, b"two").expect("changed write");
        assert_eq!(std::fs::read(&path).expect("read back"), b"two");
        remove_if_present(&path).expect("remove");
        remove_if_present(&path).expect("removing an absent file is success");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

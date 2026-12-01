use std::env;
use winreg::enums::*;
use winreg::RegKey;

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "Umbra";

pub fn is_autostart_enabled() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    match hkcu.open_subkey_with_flags(RUN_SUBKEY, KEY_READ) {
        Ok(key) => key.get_value::<String, _>(VALUE_NAME).is_ok(),
        Err(_) => false,
    }
}

pub fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(RUN_SUBKEY)
        .map_err(|e| format!("Failed to open startup registry key: {e}"))?;

    if enabled {
        let exe_path = env::current_exe()
            .map_err(|e| format!("Failed to locate current executable: {e}"))?;
        let command = format!("\"{}\" --minimized", exe_path.display());
        key.set_value(VALUE_NAME, &command)
            .map_err(|e| format!("Failed to register startup entry: {e}"))?;
    } else {
        match key.delete_value(VALUE_NAME) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Failed to remove startup entry: {e}")),
        }
    }
    Ok(())
}

//! Keeps a second copy of the app from opening the same mailbox. Two of them
//! would both send changes, and could upload the same draft twice.

use sha2::{Digest, Sha256};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
};

/// Whether this is the first copy using this data. A separate data folder, as
/// the tests use, counts separately.
pub fn is_first(id: &str, data_dir: &str) -> bool {
    let folder: String = Sha256::digest(data_dir.to_lowercase().as_bytes())
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let name = HSTRING::from(format!("Local\\{id}.{folder}"));
    unsafe {
        // Windows frees the name when this process ends, however it ends.
        match CreateMutexW(None, false, &name) {
            Ok(_held_until_exit) => GetLastError() != ERROR_ALREADY_EXISTS,
            // Better to open twice than not at all.
            Err(_) => true,
        }
    }
}

/// Bring the copy that is already open to the front.
pub fn show_open_window() {
    unsafe {
        if let Ok(window) = FindWindowW(None, w!("Windhover")) {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_first;

    #[test]
    fn only_the_first_copy_per_data_folder_opens() {
        let id = format!("test-{}", uuid::Uuid::new_v4().simple());
        assert!(is_first(&id, "C:\\one"));
        assert!(!is_first(&id, "c:\\ONE"));
        assert!(is_first(&id, "C:\\two"));
    }
}

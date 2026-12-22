//! Windows notifications for new mail.

use tauri::{AppHandle, Emitter, Manager};
use windows::core::HSTRING;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

const APP_ID: &str = "desktop.windhover.mail";

/// Windows shows notifications only for apps it knows, so Windhover registers
/// itself, for this user only. A copy with its own data folder (`portable`)
/// leaves an existing entry alone, or it would point it at a temporary folder.
pub fn register(app: &AppHandle, portable: bool) {
    let key = format!("Software\\Classes\\AppUserModelId\\{APP_ID}");
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    if portable && user.open_subkey(&key).is_ok() {
        return;
    }
    let Ok(folder) = app.path().app_data_dir() else {
        return;
    };
    let icon = folder.join("notification.png");
    let _ = std::fs::write(&icon, include_bytes!("../icons/128x128.png"));
    if let Ok((key, _)) = user.create_subkey(key) {
        let _ = key.set_value("DisplayName", &"Windhover");
        let _ = key.set_value("IconUri", &icon.as_os_str());
    }
}

fn escape(text: &str) -> String {
    let visible: String = text
        .chars()
        .filter(|ch| !ch.is_control())
        .take(200)
        .collect();
    html_escape::encode_safe(&visible).into_owned()
}

/// Without a window there is nowhere else to say why the app did not start.
pub fn startup_error(problem: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let text = HSTRING::from(format!(
        "Windhover could not open its mail database, so it has to close. Your mail was not changed.\n\n{problem}"
    ));
    unsafe {
        MessageBoxW(
            None,
            &text,
            &HSTRING::from("Windhover"),
            MB_OK | MB_ICONERROR,
        )
    };
}

/// Show a notification. Clicking it brings Windhover forward and tells the page
/// which message to open.
pub fn show(
    app: &AppHandle,
    title: &str,
    body: &str,
    account_id: String,
    message_id: String,
) -> windows::core::Result<()> {
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        escape(title),
        escape(body)
    )))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    let app = app.clone();
    toast.Activated(&TypedEventHandler::<
        ToastNotification,
        windows::core::IInspectable,
    >::new(move |_, _| {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
        let _ = app.emit("open-message", (&account_id, &message_id));
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)?;
    // Windows calls the handler above, so the object has to outlive this call.
    std::mem::forget(toast);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn text_from_mail_cannot_add_markup() {
        assert_eq!(
            super::escape("<b>\"A\" & B</b>\n"),
            "&lt;b&gt;&quot;A&quot; &amp; B&lt;&#x2F;b&gt;"
        );
    }
}

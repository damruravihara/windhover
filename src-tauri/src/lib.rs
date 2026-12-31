pub mod db;
pub mod error;
pub mod files;
mod kept;
mod legacy;
pub mod mail;
pub mod microsoft;
pub mod models;
#[cfg(windows)]
mod notify;
pub mod secrets;
#[cfg(windows)]
mod single;
pub mod sync;
pub mod text;
#[cfg(windows)]
mod webview;

mod commands;

use db::Database;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::Manager;
use tokio::sync::oneshot;

pub struct AppState {
    pub db: Mutex<Database>,
    /// Cancels the Microsoft sign-in that is waiting for the browser.
    pub sign_in_cancel: Mutex<Option<oneshot::Sender<()>>>,
    /// Microsoft access tokens still valid. The async lock also makes sure
    /// only one refresh runs at a time.
    pub tokens: tokio::sync::Mutex<HashMap<String, (String, Instant)>>,
    /// One lock per account, so a sync and a push never overlap.
    pub account_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Accounts with a push already waiting to run.
    pub queued_pushes: Mutex<HashSet<String>>,
    /// Connections that may soon send another change.
    kept: kept::Kept<mail::ImapStream>,
    /// Complete or individually downloaded files of the most recent message.
    pub last_files: tokio::sync::Mutex<Option<(String, commands::CachedFiles)>>,
}

pub fn run() {
    let mut context = tauri::generate_context!();

    // Optional portable/test mode. Without it, Windhover uses the standard
    // per-user AppData directories. With it, the SQLite index and WebView2
    // profile live under one folder; this is also how the desktop smoke test
    // isolates its first-run state from a real mailbox.
    let mut portable = false;
    #[cfg(windows)]
    let mut mailbox = String::new();
    if let Ok(data_dir) = std::env::var("WINDHOVER_DATA_DIR") {
        let trimmed = data_dir.trim();
        if !trimmed.is_empty() {
            portable = true;
            #[cfg(windows)]
            mailbox.push_str(trimmed);
            context.config_mut().app.app_directories_override = Some(
                tauri::utils::config::AppDirectoriesOverride::Root(trimmed.into()),
            );
        }
    }

    #[cfg(windows)]
    if !single::is_first(&context.config().identifier, &mailbox) {
        single::show_open_window();
        return;
    }

    let builder = tauri::Builder::default();
    #[cfg(windows)]
    let builder = webview::manage_memory(builder);

    builder
        .setup(move |app| {
            let app_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&app_dir)?;
            let path = app_dir.join("windhover.db");
            let imported = if portable {
                Ok(())
            } else {
                let old = app_dir.with_file_name(legacy::OLD_ID);
                legacy::import_database(&old.join(legacy::OLD_DATABASE), &path)
            };
            let database = match imported.and_then(|()| Database::open(&path)) {
                Ok(database) => database,
                Err(error) => {
                    #[cfg(windows)]
                    notify::startup_error(&error.to_string());
                    return Err(error.into());
                }
            };
            // Copies made to open an attachment last until the next start.
            if let Ok(folder) = commands::opened_files_dir(app.handle()) {
                let _ = std::fs::remove_dir_all(folder);
            }
            #[cfg(windows)]
            notify::register(app.handle(), portable);
            app.manage(AppState {
                db: Mutex::new(database),
                sign_in_cancel: Mutex::new(None),
                tokens: Default::default(),
                account_locks: Default::default(),
                queued_pushes: Default::default(),
                kept: Default::default(),
                last_files: Default::default(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::set_mailbox_idle,
            commands::list_accounts,
            commands::list_messages,
            commands::search_messages,
            commands::get_message,
            commands::set_message_state,
            commands::mark_view_read,
            commands::get_counts,
            commands::list_folders,
            commands::add_account,
            commands::microsoft_config,
            commands::sign_in_microsoft,
            commands::cancel_sign_in,
            commands::remove_account,
            commands::sync_account,
            commands::load_older,
            commands::send_message,
            commands::save_draft,
            commands::load_draft,
            commands::close_drafts,
            commands::discard_draft,
            commands::load_attachments,
            commands::load_inline_images,
            commands::save_attachment,
            commands::open_attachment,
            commands::notify_new_mail,
            commands::open_external,
        ])
        .run(context)
        .expect("error while running Windhover");
}
